//! Text layout and rendering on top of `ab_glyph`.
//!
//! Glyphs are rasterized into an 8-bit coverage mask sized to the text run,
//! optionally blurred for a drop shadow, then composited onto the canvas with
//! the requested fill and opacity. No hinting state or caches are shared, so
//! the same call always produces the same pixels.

use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};

use crate::canvas::{Align, Canvas, Fill, Rgba};

/// Errors that can come out of font loading or text layout.
#[derive(Debug)]
pub enum TextError {
    /// No usable font file was found on this system.
    FontNotFound(String),
    /// The file exists but `ab_glyph` could not parse it.
    InvalidFont { path: PathBuf, message: String },
    /// The supplied string was empty.
    EmptyText,
}

impl std::fmt::Display for TextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TextError::FontNotFound(detail) => {
                write!(f, "no usable font found (searched: {detail})")
            }
            TextError::InvalidFont { path, message } => {
                write!(f, "invalid font {}: {message}", path.display())
            }
            TextError::EmptyText => write!(f, "cannot measure or draw empty text"),
        }
    }
}

impl std::error::Error for TextError {}

/// Candidate directories searched for system fonts, in priority order.
const FONT_DIRS: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu",
    "/usr/share/fonts/truetype/liberation",
    "/usr/share/fonts/truetype",
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/Library/Fonts",
    "/System/Library/Fonts",
];

/// Candidate bold sans faces, tried in order.
const BOLD_CANDIDATES: &[&str] = &[
    "DejaVuSans-Bold.ttf",
    "LiberationSans-Bold.ttf",
    "DejaVuSansCondensed-Bold.ttf",
    "DejaVuSans.ttf",
    "LiberationSans-Regular.ttf",
];

/// Candidate regular sans faces, tried in order.
const REGULAR_CANDIDATES: &[&str] = &[
    "DejaVuSans.ttf",
    "LiberationSans-Regular.ttf",
    "DejaVuSansCondensed.ttf",
    "DejaVuSans-Bold.ttf",
    "LiberationSans-Bold.ttf",
];

/// Loads a font from an explicit path.
pub fn load_font(path: &Path) -> Result<FontArc, TextError> {
    let data = std::fs::read(path).map_err(|e| TextError::InvalidFont {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    FontArc::try_from_vec(data).map_err(|e| TextError::InvalidFont {
        path: path.to_path_buf(),
        message: e.to_string(),
    })
}

/// Searches the well-known system font directories for the first name in
/// `candidates` that exists and parses.
pub fn find_system_font(candidates: &[&str]) -> Result<PathBuf, TextError> {
    let mut searched = Vec::new();
    for dir in FONT_DIRS {
        for name in candidates {
            let path = Path::new(dir).join(name);
            searched.push(path.display().to_string());
            if path.is_file() && load_font(&path).is_ok() {
                return Ok(path);
            }
        }
    }
    Err(TextError::FontNotFound(searched.join(", ")))
}

/// A bold + regular font pair used by a composition.
#[derive(Clone)]
pub struct FontSet {
    pub bold: FontArc,
    pub regular: FontArc,
    pub bold_path: PathBuf,
    pub regular_path: PathBuf,
}

impl FontSet {
    /// Loads the default system sans pair (DejaVu first, then Liberation).
    pub fn system_default() -> Result<Self, TextError> {
        let bold_path = find_system_font(BOLD_CANDIDATES)?;
        let regular_path = find_system_font(REGULAR_CANDIDATES)?;
        Ok(FontSet {
            bold: load_font(&bold_path)?,
            regular: load_font(&regular_path)?,
            bold_path,
            regular_path,
        })
    }

    /// Loads a single font file and uses it for both weights.
    pub fn from_single(path: &Path) -> Result<Self, TextError> {
        let font = load_font(path)?;
        Ok(FontSet {
            bold: font.clone(),
            regular: font,
            bold_path: path.to_path_buf(),
            regular_path: path.to_path_buf(),
        })
    }

    /// Uses `path` for the bold weight and falls back to the system regular
    /// (or the same file) for the regular weight.
    pub fn with_bold_override(path: &Path) -> Result<Self, TextError> {
        let bold = load_font(path)?;
        let (regular, regular_path) = match find_system_font(REGULAR_CANDIDATES) {
            Ok(p) => (load_font(&p)?, p),
            Err(_) => (bold.clone(), path.to_path_buf()),
        };
        Ok(FontSet {
            bold,
            regular,
            bold_path: path.to_path_buf(),
            regular_path,
        })
    }

    /// Resolves the CLI `--font` flag into a font set.
    pub fn from_cli(font: Option<&Path>) -> Result<Self, TextError> {
        match font {
            Some(path) => {
                // A single supplied face is used for display text; the regular
                // face still comes from the system when available.
                Self::with_bold_override(path)
            }
            None => Self::system_default(),
        }
    }

    pub fn bold(&self) -> &FontArc {
        &self.bold
    }

    pub fn regular(&self) -> &FontArc {
        &self.regular
    }
}

impl std::fmt::Debug for FontSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontSet")
            .field("bold_path", &self.bold_path)
            .field("regular_path", &self.regular_path)
            .finish()
    }
}

/// A soft drop shadow behind a text run.
#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub offset_x: f32,
    pub offset_y: f32,
    /// Approximate Gaussian sigma in pixels (0 disables blurring).
    pub blur: f32,
    pub color: Rgba,
    /// Extra opacity multiplier for the shadow (0..=1).
    pub opacity: f32,
}

impl Shadow {
    pub fn new(offset_x: f32, offset_y: f32, blur: f32, color: Rgba) -> Self {
        Shadow {
            offset_x,
            offset_y,
            blur,
            color,
            opacity: 1.0,
        }
    }

    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

/// Full styling for a text run.
#[derive(Clone, Debug)]
pub struct TextStyle {
    /// Em size in pixels (this is the font's line height, not cap height).
    pub size: f32,
    /// Extra spacing between glyphs, in pixels. Negative tightens.
    pub tracking: f32,
    /// Fill for the glyphs (solid colour or gradient).
    pub fill: Fill,
    /// Overall opacity multiplier (0..=1).
    pub opacity: f32,
    /// Horizontal alignment relative to the anchor x.
    pub align: Align,
    /// Optional drop shadow.
    pub shadow: Option<Shadow>,
    /// Whether to apply the font's kern table.
    pub kerning: bool,
}

impl TextStyle {
    pub fn new(size: f32) -> Self {
        TextStyle {
            size,
            tracking: 0.0,
            fill: Fill::solid(Rgba::rgb(255, 255, 255)),
            opacity: 1.0,
            align: Align::Left,
            shadow: None,
            kerning: true,
        }
    }

    pub fn color(mut self, color: Rgba) -> Self {
        self.fill = Fill::solid(color);
        self
    }

    pub fn fill(mut self, fill: Fill) -> Self {
        self.fill = fill;
        self
    }

    pub fn tracking(mut self, tracking: f32) -> Self {
        self.tracking = tracking;
        self
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = Some(shadow);
        self
    }
}

/// The result of laying out a text run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetrics {
    /// Total advance width including tracking and kerning.
    pub width: f32,
    /// Font ascent in pixels at this size (baseline to top of line box).
    pub ascent: f32,
    /// Font descent in pixels at this size (positive; baseline to line bottom).
    pub descent: f32,
    /// Line height (`ascent + descent`).
    pub height: f32,
    /// Number of characters laid out.
    pub glyph_count: usize,
}

/// Measures the advance width of `text` at the given pixel size and tracking.
pub fn measure_text(font: &FontArc, text: &str, size: f32, tracking: f32) -> f32 {
    measure_text_with_kerning(font, text, size, tracking, true) / 1.0
}

/// Measures a text run, optionally ignoring the font's kerning table.
///
/// Tracking is applied *between* glyphs, so a single-character run measures
/// exactly its advance width.
pub fn measure_text_with_kerning(
    font: &FontArc,
    text: &str,
    size: f32,
    tracking: f32,
    kerning: bool,
) -> f32 {
    let scaled = font.as_scaled(PxScale::from(size));
    let h_scale = scaled.h_scale_factor();
    let mut width = 0.0_f32;
    let mut prev = None;
    let mut count = 0usize;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let (Some(p), true) = (prev, kerning) {
            width += font.kern_unscaled(p, id) * h_scale;
        }
        if count > 0 {
            width += tracking;
        }
        width += scaled.h_advance(id);
        prev = Some(id);
        count += 1;
    }
    width
}

/// Returns the vertical metrics of a font at a given em size.
pub fn font_metrics(font: &FontArc, size: f32) -> (f32, f32) {
    let scaled = font.as_scaled(PxScale::from(size));
    (scaled.ascent(), scaled.descent())
}

/// Measures a text run and its vertical extents.
pub fn measure(font: &FontArc, text: &str, style: &TextStyle) -> TextMetrics {
    let scaled = font.as_scaled(PxScale::from(style.size));
    TextMetrics {
        width: measure_text_with_kerning(font, text, style.size, style.tracking, style.kerning),
        ascent: scaled.ascent(),
        descent: scaled.descent(),
        height: scaled.ascent() - scaled.descent(),
        glyph_count: text.chars().count(),
    }
}

/// Computes the on-canvas pixel rectangle a text run would cover.
///
/// `(x, y)` is the baseline anchor, interpreted with `style.align`. Returns
/// `None` for empty text.
pub fn text_bounds(font: &FontArc, text: &str, x: f32, y: f32, style: &TextStyle) -> Option<(f32, f32, f32, f32)> {
    let glyphs = layout_run(font, text, x, y, style)?;
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for g in &glyphs.glyphs {
        if let Some(outline) = font.outline_glyph(g.clone()) {
            let b = outline.px_bounds();
            min_x = min_x.min(b.min.x);
            min_y = min_y.min(b.min.y);
            max_x = max_x.max(b.max.x);
            max_y = max_y.max(b.max.y);
        }
    }
    if min_x > max_x {
        return None;
    }
    Some((min_x, min_y, max_x - min_x, max_y - min_y))
}

struct Layout {
    glyphs: Vec<ab_glyph::Glyph>,
    width: f32,
}

fn layout_run(font: &FontArc, text: &str, x: f32, y: f32, style: &TextStyle) -> Option<Layout> {
    if text.is_empty() {
        return None;
    }
    let size = style.size.max(0.5);
    let scaled = font.as_scaled(PxScale::from(size));
    let h_scale = scaled.h_scale_factor();
    let width = measure_text_with_kerning(font, text, size, style.tracking, style.kerning);

    let anchor_shift = match style.align {
        Align::Left => 0.0,
        Align::Center => -width * 0.5,
        Align::Right => -width,
    };

    let mut pen_x = x + anchor_shift;
    let mut prev = None;
    let mut glyphs = Vec::with_capacity(text.chars().count());
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        if let (Some(p), true) = (prev, style.kerning) {
            pen_x += font.kern_unscaled(p, id) * h_scale;
        }
        if ch != ' ' && ch != '\u{00a0}' {
            glyphs.push(id.with_scale_and_position(size, ab_glyph::point(pen_x, y)));
        }
        pen_x += scaled.h_advance(id) + style.tracking;
        prev = Some(id);
    }
    Some(Layout { glyphs, width })
}

/// Draws a text run onto the canvas with the given baseline anchor.
///
/// Returns the measured width of the run. `x` is interpreted according to
/// `style.align` (left edge, centre, or right edge) and `y` is the baseline.
pub fn draw_text(
    canvas: &mut Canvas,
    font: &FontArc,
    text: &str,
    x: f32,
    y: f32,
    style: &TextStyle,
) -> f32 {
    let Some(layout) = layout_run(font, text, x, y, style) else {
        return 0.0;
    };
    if style.opacity <= 0.0 {
        return layout.width;
    }

    // Rasterize glyph coverage into a tight local buffer.
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut glyph_outlines = Vec::with_capacity(layout.glyphs.len());
    for g in &layout.glyphs {
        if let Some(outline) = font.outline_glyph(g.clone()) {
            let b = outline.px_bounds();
            if !b.width().is_finite() || !b.height().is_finite() {
                continue;
            }
            if b.width() <= 0.0 || b.height() <= 0.0 {
                continue;
            }
            min_x = min_x.min(b.min.x.floor() as i32);
            min_y = min_y.min(b.min.y.floor() as i32);
            max_x = max_x.max(b.max.x.ceil() as i32);
            max_y = max_y.max(b.max.y.ceil() as i32);
            glyph_outlines.push(outline);
        }
    }
    if glyph_outlines.is_empty() || min_x >= max_x || min_y >= max_y {
        return layout.width;
    }

    let pad = style
        .shadow
        .map(|s| s.blur.ceil() as i32 * 2 + s.offset_x.abs().ceil() as i32 + s.offset_y.abs().ceil() as i32)
        .unwrap_or(0)
        .max(2);

    let bx0 = min_x - pad;
    let by0 = min_y - pad;
    let bw = (max_x - min_x + pad * 2) as u32;
    let bh = (max_y - min_y + pad * 2) as u32;
    let mut coverage = vec![0u8; (bw as usize) * (bh as usize)];

    for outline in &glyph_outlines {
        // `OutlinedGlyph::draw` reports coordinates local to the glyph's own
        // pixel bounds, starting at (0, 0), so add the bounds origin to get
        // canvas pixels.
        let origin_x = outline.px_bounds().min.x.floor() as i32;
        let origin_y = outline.px_bounds().min.y.floor() as i32;
        outline.draw(|gx, gy, cov| {
            let lx = origin_x + gx as i32 - bx0;
            let ly = origin_y + gy as i32 - by0;
            if lx < 0 || ly < 0 || lx >= bw as i32 || ly >= bh as i32 {
                return;
            }
            let idx = (ly as usize) * (bw as usize) + lx as usize;
            let v = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            if v > coverage[idx] {
                coverage[idx] = v;
            }
        });
    }

    if let Some(shadow) = style.shadow {
        let mut shadow_bytes = coverage.clone();
        if shadow.blur > 0.0 {
            blur_coverage(&mut shadow_bytes, bw, bh, shadow.blur);
        }
        let ox = shadow.offset_x.round() as i32;
        let oy = shadow.offset_y.round() as i32;
        canvas.composite_coverage_region(
            bx0 + ox,
            by0 + oy,
            bw,
            bh,
            &shadow_bytes,
            &Fill::solid(shadow.color),
            (style.opacity * shadow.opacity).clamp(0.0, 1.0),
            crate::canvas::Blend::Normal,
        );
    }

    canvas.composite_coverage_region(
        bx0,
        by0,
        bw,
        bh,
        &coverage,
        &style.fill,
        style.opacity.clamp(0.0, 1.0),
        crate::canvas::Blend::Normal,
    );

    layout.width
}

/// Draws a text run horizontally centred inside a box, using the baseline that
/// vertically centres the font's line box on `center_y`.
pub fn draw_text_centered_in(
    canvas: &mut Canvas,
    font: &FontArc,
    text: &str,
    center_x: f32,
    center_y: f32,
    style: &TextStyle,
) -> f32 {
    let scaled = font.as_scaled(PxScale::from(style.size));
    let ascent = scaled.ascent();
    let descent = scaled.descent();
    // Baseline that puts the line box's middle on center_y.
    let baseline = center_y + (ascent + descent) * 0.5;
    let mut centered = style.clone();
    centered.align = Align::Center;
    draw_text(canvas, font, text, center_x, baseline, &centered)
}

/// Deterministic separable box blur used for drop shadows.
///
/// Three box passes approximate a Gaussian of the requested sigma closely
/// enough for UI shadows while staying exactly reproducible.
fn blur_coverage(data: &mut [u8], width: u32, height: u32, sigma: f32) {
    if sigma <= 0.01 || width == 0 || height == 0 {
        return;
    }
    let radius = ((sigma * 0.6).round() as i32).max(1);
    for _ in 0..3 {
        box_blur_h(data, width, height, radius);
        box_blur_v(data, width, height, radius);
    }
}

/// One horizontal box-blur pass with clamped edges.
fn box_blur_h(data: &mut [u8], width: u32, height: u32, radius: i32) {
    let w = width as usize;
    let h = height as usize;
    let r = radius as usize;
    if w == 0 || h == 0 {
        return;
    }
    let window = (2 * r + 1) as u32;
    let mut out = vec![0u8; w];
    for y in 0..h {
        let row = &mut data[y * w..(y + 1) * w];
        // Prime the sliding window centred on x = 0 (edges clamp).
        let mut acc: u32 = 0;
        for i in 0..=r {
            acc += row[i.min(w - 1)] as u32;
        }
        acc += row[0] as u32 * r as u32;
        for x in 0..w {
            out[x] = (acc / window) as u8;
            let add = (x + r + 1).min(w - 1);
            let sub = x.saturating_sub(r);
            acc += row[add] as u32;
            acc -= row[sub] as u32;
        }
        row.copy_from_slice(&out);
    }
}

/// One vertical box-blur pass with clamped edges.
fn box_blur_v(data: &mut [u8], width: u32, height: u32, radius: i32) {
    let w = width as usize;
    let h = height as usize;
    let r = radius as usize;
    if w == 0 || h == 0 {
        return;
    }
    let window = (2 * r + 1) as u32;
    let mut column = vec![0u8; h];
    let mut out = vec![0u8; h];
    for x in 0..w {
        for y in 0..h {
            column[y] = data[y * w + x];
        }
        let mut acc: u32 = 0;
        for i in 0..=r {
            acc += column[i.min(h - 1)] as u32;
        }
        acc += column[0] as u32 * r as u32;
        for y in 0..h {
            out[y] = (acc / window) as u8;
            let add = (y + r + 1).min(h - 1);
            let sub = y.saturating_sub(r);
            acc += column[add] as u32;
            acc -= column[sub] as u32;
        }
        for y in 0..h {
            data[y * w + x] = out[y];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Blend, Transform2D};

    fn test_font() -> FontSet {
        FontSet::system_default().expect("system fonts available")
    }

    #[test]
    fn font_set_loads_and_measures() {
        let fonts = test_font();
        assert!(fonts.bold_path.is_file());
        assert!(fonts.regular_path.is_file());
        let w = measure_text(fonts.bold(), "AI CONGLOMERATE", 64.0, 0.0);
        assert!(w > 200.0, "unexpectedly narrow title: {w}");
        let tracked = measure_text(fonts.bold(), "AI CONGLOMERATE", 64.0, 4.0);
        assert!(tracked > w, "positive tracking must widen the run");
    }

    #[test]
    fn measure_scales_with_font_size() {
        let fonts = test_font();
        let small = measure_text(fonts.bold(), "Rustmotion", 24.0, 0.0);
        let large = measure_text(fonts.bold(), "Rustmotion", 48.0, 0.0);
        assert!((large / small - 2.0).abs() < 0.05, "small={small} large={large}");
        assert_eq!(measure_text(fonts.bold(), "", 24.0, 0.0), 0.0);
    }

    #[test]
    fn draw_text_produces_ink_and_respects_alpha() {
        let fonts = test_font();
        let mut canvas = Canvas::filled(400, 120, Rgba::rgb(0, 0, 0)).unwrap();
        let style = TextStyle::new(48.0).color(Rgba::rgb(255, 255, 255));
        let w = draw_text(&mut canvas, fonts.bold(), "RUSTMOTION", 20.0, 80.0, &style);
        assert!(w > 100.0);
        let lit = canvas
            .data()
            .chunks_exact(4)
            .filter(|p| p[0] > 64)
            .count();
        assert!(lit > 500, "expected visible glyphs, got {lit} lit pixels");

        // Zero opacity leaves the frame untouched.
        let mut blank = Canvas::filled(400, 120, Rgba::rgb(0, 0, 0)).unwrap();
        draw_text(
            &mut blank,
            fonts.bold(),
            "RUSTMOTION",
            20.0,
            80.0,
            &style.clone().opacity(0.0),
        );
        assert!(blank.data().chunks_exact(4).all(|p| p[0] == 0));
    }

    #[test]
    fn alignment_shifts_glyphs_and_stays_inside_canvas() {
        let fonts = test_font();
        let mut canvas = Canvas::filled(400, 120, Rgba::rgb(0, 0, 0)).unwrap();
        let style = TextStyle::new(40.0)
            .color(Rgba::rgb(255, 255, 255))
            .align(Align::Center);
        draw_text(&mut canvas, fonts.bold(), "CENTER", 200.0, 70.0, &style);
        let lit: Vec<(usize, usize)> = canvas
            .data()
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 64)
            .map(|(i, _)| (i % 400, i / 400))
            .collect();
        assert!(!lit.is_empty());
        let min_x = lit.iter().map(|p| p.0).min().unwrap();
        let max_x = lit.iter().map(|p| p.0).max().unwrap();
        // Ink must straddle the 200px centre.
        assert!(min_x < 200 && max_x > 200, "min_x={min_x} max_x={max_x}");

        // Right aligned text ends at the anchor.
        let bounds = text_bounds(
            fonts.bold(),
            "RIGHT",
            380.0,
            70.0,
            &TextStyle::new(40.0).align(Align::Right),
        )
        .unwrap();
        assert!(bounds.0 + bounds.2 <= 381.0, "right-aligned text overran: {bounds:?}");
    }

    #[test]
    fn drop_shadow_adds_soft_pixels() {
        let fonts = test_font();
        let plain = {
            let mut c = Canvas::filled(300, 120, Rgba::rgb(0, 0, 0)).unwrap();
            draw_text(
                &mut c,
                fonts.bold(),
                "SHADOW",
                20.0,
                80.0,
                &TextStyle::new(48.0).color(Rgba::rgb(255, 255, 255)),
            );
            c
        };
        let shadowed = {
            let mut c = Canvas::filled(300, 120, Rgba::rgb(0, 0, 0)).unwrap();
            draw_text(
                &mut c,
                fonts.bold(),
                "SHADOW",
                20.0,
                80.0,
                &TextStyle::new(48.0)
                    .color(Rgba::rgb(255, 255, 255))
                    .shadow(Shadow::new(4.0, 6.0, 4.0, Rgba::rgb(0, 0, 255)).with_opacity(0.9)),
            );
            c
        };
        let blueish = shadowed
            .data()
            .chunks_exact(4)
            .filter(|p| p[2] > p[0].saturating_add(40))
            .count();
        assert!(blueish > 200, "shadow should tint pixels blue, got {blueish}");
        let plain_ink = plain.data().chunks_exact(4).filter(|p| p[0] > 64).count();
        assert!(plain_ink > 400);
    }

    #[test]
    fn text_can_be_clipped_by_canvas_edges() {
        let fonts = test_font();
        let mut canvas = Canvas::filled(160, 80, Rgba::rgb(0, 0, 0)).unwrap();
        // Anchor off the left edge: must not panic and must still draw ink.
        let style = TextStyle::new(48.0).color(Rgba::rgb(255, 255, 255));
        draw_text(&mut canvas, fonts.bold(), "CLIPPED", -60.0, 60.0, &style);
        let lit = canvas.data().chunks_exact(4).filter(|p| p[0] > 64).count();
        assert!(lit > 100, "clipped text should still paint ink, got {lit}");
        // Fully off-canvas is a no-op.
        let mut off = Canvas::filled(160, 80, Rgba::rgb(0, 0, 0)).unwrap();
        draw_text(&mut off, fonts.bold(), "OFFSCREEN", 5000.0, 60.0, &style);
        assert!(off.data().chunks_exact(4).all(|p| p[0] == 0));
    }

    #[test]
    fn gradient_text_fill_works() {
        let fonts = test_font();
        let mut canvas = Canvas::filled(360, 120, Rgba::rgb(0, 0, 0)).unwrap();
        let style = TextStyle::new(56.0)
            .fill(Fill::horizontal(
                Rgba::rgb(0, 220, 255),
                Rgba::rgb(255, 0, 160),
                20.0,
                320.0,
            ))
            .tracking(1.0);
        draw_text(&mut canvas, fonts.bold(), "GRADIENT", 20.0, 82.0, &style);
        let cyan = canvas
            .data()
            .chunks_exact(4)
            .filter(|p| p[2] > 120 && p[0] < 120)
            .count();
        let magenta = canvas
            .data()
            .chunks_exact(4)
            .filter(|p| p[0] > 120 && p[2] > 80)
            .count();
        assert!(cyan > 100 && magenta > 100, "cyan={cyan} magenta={magenta}");
    }

    #[test]
    fn empty_text_is_safe() {
        let fonts = test_font();
        let mut canvas = Canvas::filled(64, 64, Rgba::rgb(0, 0, 0)).unwrap();
        let style = TextStyle::new(32.0);
        assert_eq!(draw_text(&mut canvas, fonts.bold(), "", 10.0, 40.0, &style), 0.0);
        assert!(text_bounds(fonts.bold(), "", 10.0, 40.0, &style).is_none());
        let _ = Transform2D::identity();
        let _ = Blend::Normal;
    }
}
