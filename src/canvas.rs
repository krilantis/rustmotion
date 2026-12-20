//! 2D render surface: shapes, gradients, transforms, offscreen layers and
//! blend-mode compositing on top of `tiny-skia`.
//!
//! Everything in here is deterministic: no randomness, no time, no threading
//! inside the rasterizer. Two identical draw calls produce identical bytes.

use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient,
    Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, PixmapRef, Point, RadialGradient, Rect,
    Shader, SpreadMode, Stroke, StrokeDash, Transform,
};

/// A colour with 8-bit RGBA channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    /// Opaque colour from RGB.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Rgba { r, g, b, a: 255 }
    }

    /// Colour from RGBA.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Rgba { r, g, b, a }
    }

    /// The same colour with a different alpha (0..=255).
    pub const fn with_alpha(self, a: u8) -> Self {
        Rgba { a, ..self }
    }

    /// The same colour with its alpha multiplied by `opacity` (clamped 0..=1).
    pub fn fade(self, opacity: f32) -> Self {
        let o = opacity.clamp(0.0, 1.0);
        Rgba {
            a: (self.a as f32 * o).round().clamp(0.0, 255.0) as u8,
            ..self
        }
    }

    /// Converts to a premultiplied-friendly `tiny_skia::Color`.
    pub fn to_color(self) -> Color {
        Color::from_rgba8(self.r, self.g, self.b, self.a)
    }

    /// Linear blend between two colours, `t` clamped to `0..=1`.
    pub fn lerp(self, other: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
        };
        Rgba {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
            a: mix(self.a, other.a),
        }
    }
}

impl Default for Rgba {
    fn default() -> Self {
        Rgba::rgb(0, 0, 0)
    }
}

/// Compositing modes available when drawing shapes, gradients and layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Add,
}

impl Blend {
    /// Maps onto the corresponding `tiny-skia` blend mode.
    pub fn to_skia(self) -> BlendMode {
        match self {
            Blend::Normal => BlendMode::SourceOver,
            Blend::Multiply => BlendMode::Multiply,
            Blend::Screen => BlendMode::Screen,
            Blend::Overlay => BlendMode::Overlay,
            Blend::Darken => BlendMode::Darken,
            Blend::Lighten => BlendMode::Lighten,
            Blend::ColorDodge => BlendMode::ColorDodge,
            Blend::ColorBurn => BlendMode::ColorBurn,
            Blend::HardLight => BlendMode::HardLight,
            Blend::SoftLight => BlendMode::SoftLight,
            Blend::Difference => BlendMode::Difference,
            Blend::Exclusion => BlendMode::Exclusion,
            Blend::Add => BlendMode::Plus,
        }
    }
}

impl Default for Blend {
    fn default() -> Self {
        Blend::Normal
    }
}

/// Horizontal text alignment relative to an anchor point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Default for Align {
    fn default() -> Self {
        Align::Left
    }
}

/// An affine 2D transform, applied around a local origin.
///
/// The order of operations for a draw call is: scale, then rotate, then
/// translate — i.e. the transform maps local shape coordinates into canvas
/// coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform2D {
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    /// Rotation in degrees, clockwise.
    pub rotate: f32,
}

impl Default for Transform2D {
    fn default() -> Self {
        Transform2D {
            translate_x: 0.0,
            translate_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotate: 0.0,
        }
    }
}

impl Transform2D {
    pub fn identity() -> Self {
        Transform2D::default()
    }

    pub fn translate(x: f32, y: f32) -> Self {
        Transform2D {
            translate_x: x,
            translate_y: y,
            ..Default::default()
        }
    }

    pub fn scale(sx: f32, sy: f32) -> Self {
        Transform2D {
            scale_x: sx,
            scale_y: sy,
            ..Default::default()
        }
    }

    pub fn rotate(degrees: f32) -> Self {
        Transform2D {
            rotate: degrees,
            ..Default::default()
        }
    }

    /// Builds the `tiny-skia` matrix: `translate * rotate * scale`.
    pub fn to_skia(&self) -> Transform {
        let mut ts = Transform::from_scale(self.scale_x, self.scale_y);
        if self.rotate != 0.0 {
            ts = ts.post_rotate(self.rotate);
        }
        if self.translate_x != 0.0 || self.translate_y != 0.0 {
            ts = ts.post_translate(self.translate_x, self.translate_y);
        }
        ts
    }
}

/// Stroke styling for outlined shapes and paths.
#[derive(Clone, Copy, Debug)]
pub struct StrokeStyle {
    pub width: f32,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub miter_limit: f32,
    pub dash: Option<(f32, f32)>,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        StrokeStyle {
            width: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 4.0,
            dash: None,
        }
    }
}

impl StrokeStyle {
    pub fn new(width: f32) -> Self {
        StrokeStyle {
            width,
            ..Default::default()
        }
    }

    pub fn round(width: f32) -> Self {
        StrokeStyle {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }
    }

    pub fn dashed(width: f32, dash: f32, gap: f32) -> Self {
        StrokeStyle {
            width,
            dash: Some((dash, gap)),
            line_cap: LineCap::Butt,
            ..Default::default()
        }
    }

    pub fn with_cap(mut self, cap: LineCap) -> Self {
        self.line_cap = cap;
        self
    }

    pub fn with_join(mut self, join: LineJoin) -> Self {
        self.line_join = join;
        self
    }

    fn to_skia(&self) -> Stroke {
        Stroke {
            width: self.width.max(0.0),
            miter_limit: self.miter_limit,
            line_cap: self.line_cap,
            line_join: self.line_join,
            dash: self
                .dash
                .and_then(|(d, g)| StrokeDash::new(vec![d.max(0.01), g.max(0.01)], 0.0)),
        }
    }
}

/// A gradient stop: position in `0..=1` plus colour.
#[derive(Clone, Copy, Debug)]
pub struct Stop {
    pub position: f32,
    pub color: Rgba,
}

impl Stop {
    pub fn new(position: f32, color: Rgba) -> Self {
        Stop { position, color }
    }
}

/// A paint source for a draw call.
#[derive(Clone, Debug)]
pub enum Fill {
    Solid(Rgba),
    LinearGradient {
        start: (f32, f32),
        end: (f32, f32),
        stops: Vec<Stop>,
    },
    RadialGradient {
        center: (f32, f32),
        radius: f32,
        stops: Vec<Stop>,
    },
}

impl Fill {
    pub fn solid(color: Rgba) -> Self {
        Fill::Solid(color)
    }

    /// A vertical linear gradient between two colours.
    pub fn vertical(top: Rgba, bottom: Rgba, y0: f32, y1: f32) -> Self {
        Fill::LinearGradient {
            start: (0.0, y0),
            end: (0.0, y1),
            stops: vec![Stop::new(0.0, top), Stop::new(1.0, bottom)],
        }
    }

    /// A horizontal linear gradient between two colours.
    pub fn horizontal(left: Rgba, right: Rgba, x0: f32, x1: f32) -> Self {
        Fill::LinearGradient {
            start: (x0, 0.0),
            end: (x1, 0.0),
            stops: vec![Stop::new(0.0, left), Stop::new(1.0, right)],
        }
    }

    /// A radial gradient fading from `inner` to `outer`.
    pub fn radial(center: (f32, f32), radius: f32, inner: Rgba, outer: Rgba) -> Self {
        Fill::RadialGradient {
            center,
            radius,
            stops: vec![Stop::new(0.0, inner), Stop::new(1.0, outer)],
        }
    }

    /// Multi-stop radial gradient.
    pub fn radial_stops(center: (f32, f32), radius: f32, stops: Vec<Stop>) -> Self {
        Fill::RadialGradient {
            center,
            radius,
            stops,
        }
    }

    /// Multi-stop linear gradient.
    pub fn linear_stops(start: (f32, f32), end: (f32, f32), stops: Vec<Stop>) -> Self {
        Fill::LinearGradient { start, end, stops }
    }

    /// A multi-stop vertical linear gradient spanning `y0..y1`.
    pub fn vertical_stops(top: Rgba, bottom: Rgba, y0: f32, y1: f32) -> Self {
        Fill::LinearGradient {
            start: (0.0, y0),
            end: (0.0, y1),
            stops: vec![Stop::new(0.0, top), Stop::new(1.0, bottom)],
        }
    }

    fn to_shader(&self) -> Shader<'static> {
        match self {
            Fill::Solid(c) => Shader::SolidColor(c.to_color()),
            Fill::LinearGradient { start, end, stops } => {
                let grad = LinearGradient::new(
                    Point::from_xy(start.0, start.1),
                    Point::from_xy(end.0, end.1),
                    stops.iter().map(|s| GradientStop::new(s.position, s.color.to_color())).collect(),
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                grad.unwrap_or(Shader::SolidColor(
                    stops.first().map(|s| s.color.to_color()).unwrap_or(Color::TRANSPARENT),
                ))
            }
            Fill::RadialGradient {
                center,
                radius,
                stops,
            } => {
                let grad = RadialGradient::new(
                    Point::from_xy(center.0, center.1),
                    Point::from_xy(center.0, center.1),
                    *radius,
                    stops.iter().map(|s| GradientStop::new(s.position, s.color.to_color())).collect(),
                    SpreadMode::Pad,
                    Transform::identity(),
                );
                grad.unwrap_or(Shader::SolidColor(
                    stops.first().map(|s| s.color.to_color()).unwrap_or(Color::TRANSPARENT),
                ))
            }
        }
    }
}

/// A process-wide pool-free canvas wrapping a premultiplied RGBA pixmap.
///
/// Drawing calls take `&mut self`, so a single canvas is never shared across
/// threads; parallel rendering gives each worker its own `Canvas`.
pub struct Canvas {
    pixmap: Pixmap,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Canvas")
            .field("width", &self.pixmap.width())
            .field("height", &self.pixmap.height())
            .finish()
    }
}

impl Canvas {
    /// Creates a fully transparent canvas of `width x height`.
    ///
    /// Returns `None` for zero-sized dimensions.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Pixmap::new(width, height).map(|pixmap| Canvas { pixmap })
    }

    /// Creates a canvas cleared to `color` (use `Rgba::rgba(0,0,0,0)` for a
    /// transparent plate).
    pub fn filled(width: u32, height: u32, color: Rgba) -> Option<Self> {
        let mut canvas = Canvas::new(width, height)?;
        canvas.clear(color);
        Some(canvas)
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Clears the whole surface to `color`, replacing previous pixels.
    pub fn clear(&mut self, color: Rgba) {
        if color.a == 255 {
            self.pixmap.fill(color.to_color());
            return;
        }
        let c = color.to_color().premultiply().to_color_u8();
        for p in self.pixmap.pixels_mut() {
            *p = c;
        }
    }

    /// Makes the whole surface transparent (alpha plate export).
    pub fn clear_transparent(&mut self) {
        self.clear(Rgba::rgba(0, 0, 0, 0));
    }

    /// Fills the whole canvas with a solid colour.
    pub fn fill_background(&mut self, color: Rgba) {
        self.clear(color);
    }

    /// Fills the whole canvas with an arbitrary `Fill` (gradients included).
    pub fn fill_background_with(&mut self, fill: &Fill) {
        let rect = Rect::from_xywh(0.0, 0.0, self.width() as f32, self.height() as f32);
        if let Some(rect) = rect {
            let paint = Paint {
                shader: fill.to_shader(),
                blend_mode: BlendMode::Source,
                anti_alias: false,
                force_hq_pipeline: false,
            };
            self.pixmap
                .fill_rect(rect, &paint, Transform::identity(), None);
        }
    }

    /// Direct access to the mutable RGBA buffer (premultiplied, sRGB).
    pub fn data_mut(&mut self) -> &mut [u8] {
        self.pixmap.data_mut()
    }

    /// Direct access to the immutable RGBA buffer (premultiplied, sRGB).
    pub fn data(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// Borrows the underlying pixmap (used by the encoder).
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    /// Mutable access to the underlying pixmap (advanced use).
    pub fn pixmap_mut(&mut self) -> &mut Pixmap {
        &mut self.pixmap
    }

    /// Creates an offscreen layer with the same dimensions as this canvas.
    pub fn new_layer(&self) -> Option<Layer> {
        Layer::new(self.width(), self.height())
    }

    fn paint(fill: &Fill, opacity: f32, blend: Blend) -> Paint<'static> {
        let mut shader = fill.to_shader();
        if opacity < 1.0 {
            shader.apply_opacity(opacity.clamp(0.0, 1.0));
        }
        Paint {
            shader,
            blend_mode: blend.to_skia(),
            anti_alias: true,
            force_hq_pipeline: false,
        }
    }

    /// Fills an axis-aligned rectangle.
    pub fn fill_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let paint = Self::paint(fill, opacity, blend);
        // tiny-skia applies the shader transform itself when a transform is
        // supplied, so gradients travel with the shape automatically.
        self.pixmap
            .fill_rect(rect, &paint, transform.to_skia(), None);
    }

    /// Strokes an axis-aligned rectangle.
    pub fn stroke_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let path = PathBuilder::from_rect(rect);
        self.stroke_path_inner(&path, fill, stroke, opacity, transform, blend);
    }

    /// Fills a rounded rectangle.
    pub fn fill_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = rounded_rect_path(x, y, w, h, radius);
        self.fill_path_inner(&path, fill, opacity, transform, blend);
    }

    /// Strokes a rounded rectangle.
    pub fn stroke_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let path = rounded_rect_path(x, y, w, h, radius);
        self.stroke_path_inner(&path, fill, stroke, opacity, transform, blend);
    }

    /// Fills an axis-aligned ellipse inscribed in the given box.
    pub fn fill_ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let Some(path) = ellipse_path(cx, cy, rx, ry) else {
            return;
        };
        self.fill_path_inner(&path, fill, opacity, transform, blend);
    }

    /// Strokes an ellipse.
    pub fn stroke_ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let Some(path) = ellipse_path(cx, cy, rx, ry) else {
            return;
        };
        self.stroke_path_inner(&path, fill, stroke, opacity, transform, blend);
    }

    /// Fills a circle.
    pub fn fill_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        self.fill_ellipse(cx, cy, r, r, fill, opacity, transform, blend);
    }

    /// Strokes a circle.
    pub fn stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        self.stroke_ellipse(cx, cy, r, r, fill, stroke, opacity, transform, blend);
    }

    /// Draws a straight line segment.
    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            self.stroke_path_inner(&path, fill, stroke, opacity, transform, blend);
        }
    }

    /// Fills a closed polygon from a list of points.
    pub fn fill_polygon(
        &mut self,
        points: &[(f32, f32)],
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        let Some(path) = polygon_path(points, true) else {
            return;
        };
        self.fill_path_inner(&path, fill, opacity, transform, blend);
    }

    /// Strokes a polyline or closed polygon outline.
    pub fn stroke_polygon(
        &mut self,
        points: &[(f32, f32)],
        closed: bool,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        let Some(path) = polygon_path(points, closed) else {
            return;
        };
        self.stroke_path_inner(&path, fill, stroke, opacity, transform, blend);
    }

    /// Draws an arbitrary path built with `PathBuilder`-style commands.
    pub fn fill_path(&mut self, path: &Path, fill: &Fill, opacity: f32, transform: Transform2D, blend: Blend) {
        self.fill_path_inner(path, fill, opacity, transform, blend);
    }

    /// Strokes an arbitrary path.
    pub fn stroke_path(
        &mut self,
        path: &Path,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        self.stroke_path_inner(path, fill, stroke, opacity, transform, blend);
    }

    fn fill_path_inner(
        &mut self,
        path: &Path,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let paint = Self::paint(fill, opacity, blend);
        self.pixmap.fill_path(
            path,
            &paint,
            FillRule::Winding,
            transform.to_skia(),
            None,
        );
    }

    fn stroke_path_inner(
        &mut self,
        path: &Path,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 || stroke.width <= 0.0 {
            return;
        }
        let paint = Self::paint(fill, opacity, blend);
        self.pixmap.stroke_path(
            path,
            &paint,
            &stroke.to_skia(),
            transform.to_skia(),
            None,
        );
    }

    /// Composites an offscreen `Layer` onto this canvas.
    ///
    /// `opacity` scales the layer's alpha, `transform` positions/rotates/scales
    /// the layer, and `blend` selects the compositing mode.
    pub fn composite_layer(
        &mut self,
        layer: &Layer,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: blend.to_skia(),
            quality: FilterQuality::Bilinear,
        };
        self.pixmap.draw_pixmap(
            0,
            0,
            layer.pixmap().as_ref(),
            &paint,
            transform.to_skia(),
            None,
        );
    }

    /// Composites a layer centered on its own middle, which is convenient when
    /// rotating or scaling an element in place.
    pub fn composite_layer_centered(
        &mut self,
        layer: &Layer,
        center: (f32, f32),
        opacity: f32,
        scale: f32,
        rotate: f32,
        blend: Blend,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let w = layer.width() as f32;
        let h = layer.height() as f32;
        let ts = Transform::from_translate(center.0 - w * 0.5, center.1 - h * 0.5)
            .pre_concat(Transform::from_rotate_at(rotate, w * 0.5, h * 0.5))
            .pre_concat(Transform::from_scale(scale, scale));
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: blend.to_skia(),
            quality: FilterQuality::Bilinear,
        };
        self.pixmap
            .draw_pixmap(0, 0, layer.pixmap().as_ref(), &paint, ts, None);
    }

    /// Paints a `Fill` through an 8-bit coverage mask sized to the whole canvas.
    ///
    /// The mask must be `width * height` bytes of `0..=255` coverage.
    pub fn composite_mask(&mut self, mask: &[u8], fill: &Fill, opacity: f32, blend: Blend) {
        let (w, h) = (self.width(), self.height());
        self.composite_coverage_region(0, 0, w, h, mask, fill, opacity, blend);
    }

    /// Paints a `Fill` through an 8-bit coverage mask covering a sub-region of
    /// the canvas.
    ///
    /// `mask` is row-major `w * h` bytes starting at canvas pixel `(x, y)`.
    /// Out-of-canvas parts of the region are clipped. This is the workhorse
    /// behind glyph rasterization and blurred drop shadows.
    pub fn composite_coverage_region(
        &mut self,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        mask: &[u8],
        fill: &Fill,
        opacity: f32,
        blend: Blend,
    ) {
        if opacity <= 0.0 || w == 0 || h == 0 {
            return;
        }
        if mask.len() != (w as usize) * (h as usize) {
            return;
        }
        // A region can hang off the canvas; clip it so the mask and pixmap stay
        // the same size (tiny-skia requires a mask matching its target).
        let cw = self.width() as i64;
        let ch = self.height() as i64;
        let rx0 = (x as i64).max(0);
        let ry0 = (y as i64).max(0);
        let rx1 = (x as i64 + w as i64).min(cw);
        let ry1 = (y as i64 + h as i64).min(ch);
        if rx1 <= rx0 || ry1 <= ry0 {
            return;
        }
        let (rw, rh) = ((rx1 - rx0) as u32, (ry1 - ry0) as u32);

        // Re-pack the clipped slice of the mask. Offsets are computed in i64
        // before narrowing, so regions that hang off the top/left of the canvas
        // (negative `x` / `y`) can never underflow.
        let src_x0 = (rx0 - x as i64) as u32;
        let src_y0 = (ry0 - y as i64) as u32;
        let mut clipped = Vec::with_capacity((rw * rh) as usize);
        for row in src_y0..src_y0 + rh {
            let start = (row as usize) * (w as usize) + src_x0 as usize;
            let end = start + rw as usize;
            clipped.extend_from_slice(&mask[start..end]);
        }
        let Some(sk_mask) = Mask::from_vec(clipped, tiny_skia::IntSize::from_wh(rw, rh).unwrap())
        else {
            return;
        };
        let Some(mut region) = Pixmap::new(rw, rh) else {
            return;
        };
        // The fill is painted normally into a private region pixmap; the blend
        // mode is applied when that region is composited onto the canvas, which
        // keeps Screen/Multiply/etc. correct through an alpha mask.
        let mut paint = Self::paint(fill, opacity, Blend::Normal);
        // Gradients in `fill` are expressed in canvas coordinates, so shift
        // them into the region's local space.
        paint
            .shader
            .transform(Transform::from_translate(-rx0 as f32, -ry0 as f32));
        let rect = Rect::from_xywh(0.0, 0.0, rw as f32, rh as f32).unwrap();
        region.fill_rect(rect, &paint, Transform::identity(), Some(&sk_mask));
        let blit = PixmapPaint {
            opacity: 1.0,
            blend_mode: blend.to_skia(),
            quality: FilterQuality::Nearest,
        };
        self.pixmap.draw_pixmap(
            rx0 as i32,
            ry0 as i32,
            region.as_ref(),
            &blit,
            Transform::identity(),
            None,
        );
    }

    /// Composite an offscreen `Layer` through an 8-bit coverage mask.
    ///
    /// Used for rounded-rectangle clipping and any other soft-edged reveal.
    pub fn composite_layer_masked(
        &mut self,
        layer: &Layer,
        mask: &[u8],
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let (w, h) = (self.width(), self.height());
        if mask.len() != (w as usize) * (h as usize) {
            return;
        }
        let Some(sk_mask) = Mask::from_vec(mask.to_vec(), tiny_skia::IntSize::from_wh(w, h).unwrap())
        else {
            return;
        };
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
            blend_mode: blend.to_skia(),
            quality: FilterQuality::Bilinear,
        };
        self.pixmap.draw_pixmap(
            0,
            0,
            layer.pixmap().as_ref(),
            &paint,
            transform.to_skia(),
            Some(&sk_mask),
        );
    }

    /// Encodes the canvas as a lossless RGBA PNG.
    ///
    /// The PNG is written with straight (demultiplied) alpha, so a transparent
    /// plate round-trips through any compositor unchanged.
    pub fn encode_png(&self) -> Result<Vec<u8>, PngEncodeError> {
        self.pixmap
            .encode_png()
            .map_err(|e| PngEncodeError { message: e.to_string() })
    }
}

/// Failure while PNG-encoding a canvas.
#[derive(Clone, Debug)]
pub struct PngEncodeError {
    message: String,
}

impl std::fmt::Display for PngEncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "png encode failed: {}", self.message)
    }
}

impl std::error::Error for PngEncodeError {}

/// An offscreen drawing surface that can be composited onto a parent canvas.
pub struct Layer {
    pixmap: Pixmap,
}

impl std::fmt::Debug for Layer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Layer")
            .field("width", &self.pixmap.width())
            .field("height", &self.pixmap.height())
            .finish()
    }
}

impl Layer {
    /// Creates a transparent offscreen layer of `width x height`.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        Pixmap::new(width, height).map(|pixmap| Layer { pixmap })
    }

    /// Wraps an existing canvas as a layer.
    pub fn from_canvas(canvas: Canvas) -> Self {
        Layer {
            pixmap: canvas.pixmap,
        }
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Clears the layer to transparent.
    pub fn clear(&mut self) {
        self.pixmap.fill(Color::TRANSPARENT);
    }

    /// Borrows the underlying pixmap.
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    /// Returns a `Canvas` view over the same pixels, for drawing into the layer.
    pub fn canvas(&mut self) -> CanvasRef<'_> {
        CanvasRef {
            pixmap: &mut self.pixmap,
        }
    }
}

/// A borrowed canvas view used for drawing into a `Layer`.
pub struct CanvasRef<'a> {
    pixmap: &'a mut Pixmap,
}

impl std::fmt::Debug for CanvasRef<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanvasRef")
            .field("width", &self.pixmap.width())
            .field("height", &self.pixmap.height())
            .finish()
    }
}

impl<'a> CanvasRef<'a> {
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    pub fn clear(&mut self, color: Rgba) {
        self.pixmap.fill(color.to_color());
    }

    pub fn fill_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let Some(rect) = Rect::from_xywh(x, y, w, h) else {
            return;
        };
        let paint = Canvas::paint(fill, opacity, blend);
        self.pixmap.fill_rect(rect, &paint, transform.to_skia(), None);
    }

    pub fn fill_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if r <= 0.0 {
            return;
        }
        if let Some(path) = ellipse_path(cx, cy, r, r) {
            self.fill_path(&path, fill, opacity, transform, blend);
        }
    }

    pub fn stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if r <= 0.0 || opacity <= 0.0 || stroke.width <= 0.0 {
            return;
        }
        if let Some(path) = ellipse_path(cx, cy, r, r) {
            let paint = Canvas::paint(fill, opacity, blend);
            self.pixmap
                .stroke_path(&path, &paint, &stroke.to_skia(), transform.to_skia(), None);
        }
    }

    pub fn fill_path(
        &mut self,
        path: &Path,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 {
            return;
        }
        let paint = Canvas::paint(fill, opacity, blend);
        self.pixmap
            .fill_path(path, &paint, FillRule::Winding, transform.to_skia(), None);
    }

    pub fn stroke_path(
        &mut self,
        path: &Path,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if opacity <= 0.0 || stroke.width <= 0.0 {
            return;
        }
        let paint = Canvas::paint(fill, opacity, blend);
        self.pixmap
            .stroke_path(path, &paint, &stroke.to_skia(), transform.to_skia(), None);
    }

    pub fn stroke_line(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            self.stroke_path(&path, fill, stroke, opacity, transform, blend);
        }
    }

    pub fn fill_polygon(
        &mut self,
        points: &[(f32, f32)],
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if let Some(path) = polygon_path(points, true) {
            self.fill_path(&path, fill, opacity, transform, blend);
        }
    }

    pub fn stroke_polygon(
        &mut self,
        points: &[(f32, f32)],
        closed: bool,
        fill: &Fill,
        stroke: StrokeStyle,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if let Some(path) = polygon_path(points, closed) {
            self.stroke_path(&path, fill, stroke, opacity, transform, blend);
        }
    }

    pub fn fill_ellipse(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        fill: &Fill,
        opacity: f32,
        transform: Transform2D,
        blend: Blend,
    ) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        if let Some(path) = ellipse_path(cx, cy, rx, ry) {
            self.fill_path(&path, fill, opacity, transform, blend);
        }
    }
}

/// Builds a rounded rectangle path.
pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Path {
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
    let mut pb = PathBuilder::new();
    if r <= 0.0 {
        pb.push_rect(Rect::from_xywh(x, y, w, h).unwrap());
    } else {
        pb.move_to(x + r, y);
        pb.line_to(x + w - r, y);
        pb.quad_to(x + w, y, x + w, y + r);
        pb.line_to(x + w, y + h - r);
        pb.quad_to(x + w, y + h, x + w - r, y + h);
        pb.line_to(x + r, y + h);
        pb.quad_to(x, y + h, x, y + h - r);
        pb.line_to(x, y + r);
        pb.quad_to(x, y, x + r, y);
        pb.close();
    }
    pb.finish().unwrap_or_else(|| PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap()))
}

/// Builds an ellipse path via four cubic Bézier quadrants.
pub fn ellipse_path(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<Path> {
    const K: f32 = 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(cx + rx, cy);
    pb.cubic_to(cx + rx, cy + ry * K, cx + rx * K, cy + ry, cx, cy + ry);
    pb.cubic_to(cx - rx * K, cy + ry, cx - rx, cy + ry * K, cx - rx, cy);
    pb.cubic_to(cx - rx, cy - ry * K, cx - rx * K, cy - ry, cx, cy - ry);
    pb.cubic_to(cx + rx * K, cy - ry, cx + rx, cy - ry * K, cx + rx, cy);
    pb.close();
    pb.finish()
}

/// Builds a polygon/polyline path from points.
pub fn polygon_path(points: &[(f32, f32)], closed: bool) -> Option<Path> {
    if points.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        pb.line_to(x, y);
    }
    if closed {
        pb.close();
    }
    pb.finish()
}

/// Computes the regular polygon vertices for `sides` corners, rotated by
/// `rotation_deg` degrees, centered on `(cx, cy)`.
pub fn regular_polygon(cx: f32, cy: f32, radius: f32, sides: usize, rotation_deg: f32) -> Vec<(f32, f32)> {
    let sides = sides.max(3);
    let step = std::f32::consts::TAU / sides as f32;
    let rot = rotation_deg.to_radians();
    (0..sides)
        .map(|i| {
            let a = rot + step * i as f32 - std::f32::consts::FRAC_PI_2;
            (cx + radius * a.cos(), cy + radius * a.sin())
        })
        .collect()
}

/// Draws into an offscreen layer and composites it back clipped to a rounded
/// rectangle.
///
/// The clip is computed analytically (coverage antialiased over one pixel), so
/// the result is identical on every run.
pub fn with_rounded_clip(
    canvas: &mut Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    opacity: f32,
    blend: Blend,
    draw: impl FnOnce(&mut Layer),
) {
    let Some(mut layer) = Layer::new(canvas.width(), canvas.height()) else {
        return;
    };
    draw(&mut layer);

    let (cw, ch) = (canvas.width(), canvas.height());
    let mut mask = vec![0u8; (cw * ch) as usize];
    let r = radius.max(0.0).min(w * 0.5).min(h * 0.5);
    let x0 = x.floor().max(0.0) as i64;
    let y0 = y.floor().max(0.0) as i64;
    let x1 = (x + w).ceil().min(cw as f32) as i64;
    let y1 = (y + h).ceil().min(ch as f32) as i64;

    let pixels = layer.pixmap().pixels();
    for py in y0..y1 {
        for px in x0..x1 {
            let cov = rounded_rect_coverage(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, r);
            if cov <= 0.0 {
                continue;
            }
            let i = (py as u32 * cw + px as u32) as usize;
            let layer_alpha = pixels[i].alpha() as f32;
            mask[i] = (layer_alpha * cov).round().clamp(0.0, 255.0) as u8;
        }
    }
    // Draw the layer through the combined coverage.
    canvas.composite_layer_masked(&layer, &mask, opacity, Transform2D::identity(), blend);
}

fn rounded_rect_coverage(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    if px < x || px > x + w || py < y || py > y + h {
        return 0.0;
    }
    let cx = px.clamp(x + r, x + w - r);
    let cy = py.clamp(y + r, y + h - r);
    let dx = px - cx;
    let dy = py - cy;
    let d = (dx * dx + dy * dy).sqrt();
    if d <= r {
        1.0
    } else if d <= r + 1.0 {
        (r + 1.0 - d).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Converts a `PixmapRef` into a layer-compatible coverage accessor.
pub fn pixmap_alpha(pixmap: PixmapRef<'_>) -> Vec<u8> {
    pixmap.pixels().iter().map(|p| p.alpha()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn non_transparent(data: &[u8]) -> usize {
        data.chunks_exact(4).filter(|p| p[3] > 0).count()
    }

    fn non_black(data: &[u8]) -> usize {
        data.chunks_exact(4)
            .filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8)
            .count()
    }

    fn canvas_black(w: u32, h: u32) -> Canvas {
        Canvas::filled(w, h, Rgba::rgb(0, 0, 0)).unwrap()
    }

    #[test]
    fn new_canvas_is_transparent() {
        let canvas = Canvas::new(32, 16).unwrap();
        assert_eq!(canvas.width(), 32);
        assert_eq!(canvas.height(), 16);
        assert_eq!(non_transparent(canvas.data()), 0);
        assert!(Canvas::new(0, 0).is_none());
    }

    #[test]
    fn solid_fill_covers_every_pixel() {
        let canvas = Canvas::filled(16, 16, Rgba::rgb(10, 20, 30)).unwrap();
        assert_eq!(canvas.data().len(), 16 * 16 * 4);
        assert_eq!(non_transparent(canvas.data()), 256);
        // Premultiplied opaque colour passes straight through.
        assert_eq!(&canvas.data()[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn fill_rect_draws_non_empty_pixels() {
        let mut canvas = canvas_black(64, 64);
        canvas.fill_rect(
            16.0,
            16.0,
            32.0,
            32.0,
            &Fill::solid(Rgba::rgb(255, 255, 255)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        let lit = non_black(canvas.data());
        assert!(lit >= 32 * 32, "expected >= 1024 lit pixels, got {lit}");
        assert!(lit <= 34 * 34, "rect leaked outside its bounds: {lit}");
    }

    #[test]
    fn rounded_rect_circle_line_polygon_all_draw() {
        let mut canvas = canvas_black(128, 128);
        canvas.fill_rounded_rect(
            8.0,
            8.0,
            40.0,
            24.0,
            8.0,
            &Fill::solid(Rgba::rgb(255, 0, 0)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        canvas.fill_circle(
            90.0,
            30.0,
            16.0,
            &Fill::solid(Rgba::rgb(0, 255, 0)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        canvas.stroke_line(
            4.0,
            100.0,
            120.0,
            100.0,
            &Fill::solid(Rgba::rgb(0, 0, 255)),
            StrokeStyle::new(3.0),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        let hex = regular_polygon(64.0, 64.0, 20.0, 6, 0.0);
        canvas.fill_polygon(
            &hex,
            &Fill::solid(Rgba::rgb(255, 255, 0)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        let lit = non_black(canvas.data());
        assert!(lit > 1500, "expected a rich frame, got {lit} lit pixels");
    }

    #[test]
    fn strokes_and_transforms_draw_pixels() {
        let mut canvas = canvas_black(96, 96);
        canvas.stroke_rect(
            10.0,
            10.0,
            60.0,
            60.0,
            &Fill::solid(Rgba::rgb(255, 255, 255)),
            StrokeStyle::new(4.0),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        let after_rect = non_black(canvas.data());
        assert!(after_rect > 300, "stroked rect too thin: {after_rect}");

        let mut canvas = canvas_black(96, 96);
        canvas.fill_rect(
            -10.0,
            -10.0,
            20.0,
            20.0,
            &Fill::solid(Rgba::rgb(255, 255, 255)),
            1.0,
            Transform2D {
                translate_x: 48.0,
                translate_y: 48.0,
                scale_x: 2.0,
                scale_y: 2.0,
                rotate: 45.0,
            },
            Blend::Normal,
        );
        assert!(non_black(canvas.data()) > 800);

        // Alpha 0 draws nothing, alpha 1 draws.
        let mut faint = canvas_black(64, 64);
        faint.fill_rect(
            0.0,
            0.0,
            64.0,
            64.0,
            &Fill::solid(Rgba::rgb(255, 255, 255)),
            0.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        assert_eq!(non_black(faint.data()), 0);
    }

    #[test]
    fn gradients_produce_varied_pixels() {
        let mut canvas = canvas_black(64, 64);
        canvas.fill_background_with(&Fill::vertical(
            Rgba::rgb(255, 0, 0),
            Rgba::rgb(0, 0, 255),
            0.0,
            64.0,
        ));
        let top = canvas.data()[0];
        let bottom = canvas.data()[((63 * 64) * 4) as usize];
        assert!(top > 200, "top of gradient should be red: {top}");
        assert!(bottom < 20, "bottom of gradient should not be red: {bottom}");

        let mut canvas = canvas_black(64, 64);
        canvas.fill_background_with(&Fill::radial(
            (32.0, 32.0),
            40.0,
            Rgba::rgb(255, 255, 255),
            Rgba::rgba(0, 0, 0, 255),
        ));
        let center = canvas.data()[((32 * 64 + 32) * 4) as usize];
        let corner = canvas.data()[0];
        assert!(center > 200, "radial centre should be bright: {center}");
        assert!(corner < 40, "radial corner should be dark: {corner}");
    }

    #[test]
    fn layers_composite_with_opacity_and_blend_modes() {
        let mut parent = canvas_black(48, 48);
        let mut layer = Layer::new(48, 48).unwrap();
        layer.canvas().fill_rect(
            0.0,
            0.0,
            48.0,
            24.0,
            &Fill::solid(Rgba::rgb(255, 255, 255)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        parent.composite_layer(&layer, 0.5, Transform2D::identity(), Blend::Normal);
        let half = parent.data()[0];
        assert!((100..=160).contains(&half), "50% white over black = {half}");

        // Fully transparent layer changes nothing.
        let mut parent = canvas_black(48, 48);
        let empty = Layer::new(48, 48).unwrap();
        parent.composite_layer(&empty, 1.0, Transform2D::identity(), Blend::Normal);
        assert_eq!(non_black(parent.data()), 0);

        // Screen blend stays bright, multiply darkens.
        let mut parent = Canvas::filled(16, 16, Rgba::rgb(128, 128, 128)).unwrap();
        let mut layer = Layer::new(16, 16).unwrap();
        layer.canvas().clear(Rgba::rgb(128, 128, 128));
        parent.composite_layer(&layer, 1.0, Transform2D::identity(), Blend::Screen);
        let screened = parent.data()[0];
        // screen(0.502, 0.502) = 1 - (1-a)^2 = 0.752 -> 192/255
        assert!(
            (185..=200).contains(&screened),
            "screen of 0.5 over 0.5 should be ~0.75: {screened}"
        );

        let mut parent = Canvas::filled(16, 16, Rgba::rgb(128, 128, 128)).unwrap();
        parent.composite_layer(&layer, 1.0, Transform2D::identity(), Blend::Multiply);
        let multiplied = parent.data()[0];
        assert!(multiplied < 80, "multiply of 0.5 over 0.5 should be ~0.25: {multiplied}");
    }

    #[test]
    fn alpha_plate_keeps_untouched_pixels_transparent() {
        let mut canvas = Canvas::filled(64, 64, Rgba::rgba(0, 0, 0, 0)).unwrap();
        canvas.fill_circle(
            32.0,
            32.0,
            12.0,
            &Fill::solid(Rgba::rgb(0, 200, 255)),
            1.0,
            Transform2D::identity(),
            Blend::Normal,
        );
        let opaque = non_transparent(canvas.data());
        assert!(opaque > 300, "emblem should be visible: {opaque}");
        assert!(opaque < 64 * 64, "plate background must stay transparent");
        // Corner pixel untouched.
        assert_eq!(canvas.data()[3], 0);
    }

    #[test]
    fn rgba_lerp_and_fade() {
        let mid = Rgba::rgb(0, 0, 0).lerp(Rgba::rgb(255, 255, 255), 0.5);
        assert_eq!(mid, Rgba::rgb(128, 128, 128));
        assert_eq!(Rgba::rgb(200, 100, 50).fade(0.5).a, 128);
        assert_eq!(Rgba::rgb(200, 100, 50).with_alpha(7).a, 7);
        assert_eq!(Rgba::rgb(1, 2, 3).lerp(Rgba::rgb(9, 9, 9), -4.0), Rgba::rgb(1, 2, 3));
    }

    #[test]
    fn transform2d_order_is_scale_rotate_translate() {
        // A unit square scaled 2x and translated by (100, 50) lands at 102..104.
        let ts = Transform2D {
            translate_x: 100.0,
            translate_y: 50.0,
            scale_x: 2.0,
            scale_y: 2.0,
            rotate: 0.0,
        };
        let mut p = tiny_skia::Point::from_xy(1.0, 1.0);
        ts.to_skia().map_point(&mut p);
        assert!((p.x - 102.0).abs() < 1e-4);
        assert!((p.y - 52.0).abs() < 1e-4);

        // Rotation of 90 degrees maps (1, 0) onto (0, 1).
        let mut q = tiny_skia::Point::from_xy(1.0, 0.0);
        Transform2D::rotate(90.0).to_skia().map_point(&mut q);
        assert!(q.x.abs() < 1e-4);
        assert!((q.y - 1.0).abs() < 1e-4);
    }
}
