//! Composition metadata, timeline helpers and the `Composition` trait.
//!
//! A `Composition` is a pure function from a frame index to a rendered
//! `RenderContext`. Nothing inside is allowed to depend on wall-clock time,
//! thread scheduling, or global mutable state, so frames can be rendered in
//! parallel and in any order.

use crate::canvas::{Canvas, Rgba};
use crate::text::FontSet;

/// Timing and format description of a composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompositionConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_frames: u32,
}

impl CompositionConfig {
    /// Creates a config, rounding the dimensions up to the nearest even value.
    ///
    /// yuv420p (used by H.264 MP4) subsamples chroma 2x2, so odd dimensions are
    /// rejected by most players and by ffmpeg's `yuv420p` muxer. Rustmotion
    /// therefore normalises width and height to even numbers at construction
    /// time rather than failing later during encoding.
    ///
    /// Returns `None` when any dimension is zero.
    pub fn new(width: u32, height: u32, fps: u32, duration_frames: u32) -> Option<Self> {
        if width == 0 || height == 0 || fps == 0 || duration_frames == 0 {
            return None;
        }
        Some(CompositionConfig {
            width: make_even(width),
            height: make_even(height),
            fps,
            duration_frames,
        })
    }

    /// Rounds `self` so that width and height are even, leaving everything else
    /// untouched.
    pub fn normalized(self) -> Self {
        CompositionConfig {
            width: make_even(self.width),
            height: make_even(self.height),
            ..self
        }
    }

    /// True when both dimensions are already even.
    pub fn is_even(&self) -> bool {
        self.width % 2 == 0 && self.height % 2 == 0
    }

    /// Total duration in seconds.
    pub fn duration_secs(&self) -> f32 {
        self.duration_frames as f32 / self.fps as f32
    }

    /// Presentation time of `frame` in seconds.
    pub fn frame_time(&self, frame: u32) -> f32 {
        frame as f32 / self.fps as f32
    }

    /// Linear progress of `frame` through the composition, in `0.0..=1.0`.
    pub fn progress(&self, frame: u32) -> f32 {
        if self.duration_frames <= 1 {
            return 1.0;
        }
        (frame as f32 / (self.duration_frames - 1) as f32).clamp(0.0, 1.0)
    }

    /// Number of frames that need to be rendered.
    pub fn frame_range(&self) -> std::ops::Range<u32> {
        0..self.duration_frames
    }

    /// Width/height as a float pair.
    pub fn dimensions(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }
}

/// Rounds up to an even number, never below 2.
pub fn make_even(v: u32) -> u32 {
    if v == 0 {
        return 0;
    }
    if v % 2 == 0 {
        v
    } else {
        (v + 1).max(2)
    }
}

/// Per-frame rendering state handed to [`Composition::render_frame`].
///
/// Owns the canvas being painted into plus the fonts and the timeline config,
/// so a composition only needs `&self` and `&mut RenderContext`.
pub struct RenderContext {
    canvas: Canvas,
    config: CompositionConfig,
    fonts: FontSet,
    frame: u32,
    transparent: bool,
}

impl RenderContext {
    /// Creates a context for `frame`, cleared to opaque black.
    pub fn new(config: CompositionConfig, fonts: FontSet, frame: u32) -> Self {
        let canvas = Canvas::filled(config.width, config.height, Rgba::rgb(0, 0, 0))
            .expect("non-zero composition dimensions");
        RenderContext {
            canvas,
            config,
            fonts,
            frame,
            transparent: false,
        }
    }

    /// The canvas being drawn into.
    pub fn canvas(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    /// Shared reference to the canvas.
    pub fn canvas_ref(&self) -> &Canvas {
        &self.canvas
    }

    /// Fonts available to the composition.
    pub fn fonts(&self) -> &FontSet {
        &self.fonts
    }

    /// The resolved composition configuration.
    pub fn config(&self) -> CompositionConfig {
        self.config
    }

    /// The frame currently being rendered.
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Time of the current frame in seconds.
    pub fn time(&self) -> f32 {
        self.config.frame_time(self.frame)
    }

    /// Progress of the current frame through the composition (`0..=1`).
    pub fn progress(&self) -> f32 {
        self.config.progress(self.frame)
    }

    /// Whether this render targets a transparent-background plate.
    pub fn is_transparent(&self) -> bool {
        self.transparent
    }

    /// Marks the render as a transparent plate and clears the canvas to
    /// fully transparent alpha.
    pub fn set_transparent(&mut self, transparent: bool) {
        self.transparent = transparent;
        if transparent {
            self.canvas.clear_transparent();
        } else {
            self.canvas.clear(Rgba::rgb(0, 0, 0));
        }
    }

    /// Consumes the context and returns the finished canvas.
    pub fn into_canvas(self) -> Canvas {
        self.canvas
    }

    /// Consumes the context and returns the finished canvas's pixels.
    pub fn into_pixmap(self) -> tiny_skia::Pixmap {
        self.canvas.pixmap().clone()
    }
}

impl std::fmt::Debug for RenderContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderContext")
            .field("frame", &self.frame)
            .field("config", &self.config)
            .field("transparent", &self.transparent)
            .finish()
    }
}

/// A renderable composition.
///
/// Implementors must be `Sync`: the renderer calls `render_frame` from several
/// rayon worker threads at once, each with its own `RenderContext`.
pub trait Composition: Sync {
    /// Timeline and format description.
    fn config(&self) -> CompositionConfig;

    /// Human readable composition name, recorded in `manifest.json`.
    fn name(&self) -> &str {
        "composition"
    }

    /// Draws `frame` into `ctx`.
    fn render_frame(&self, frame: u32, ctx: &mut RenderContext);

    /// Convenience helper: renders one frame onto a fresh canvas.
    ///
    /// The canvas starts cleared to opaque black; for transparent plates pass
    /// `transparent = true`.
    fn render_to_canvas(&self, fonts: FontSet, frame: u32, transparent: bool) -> Canvas {
        let mut ctx = RenderContext::new(self.config(), fonts, frame);
        if transparent {
            ctx.set_transparent(true);
        }
        self.render_frame(frame, &mut ctx);
        ctx.into_canvas()
    }
}

/// A tiny test composition: a moving white square on black.
///
/// Used by the unit tests to check determinism and the parallel renderer
/// without depending on the demo artwork.
#[derive(Clone, Debug)]
pub struct TestComposition {
    config: CompositionConfig,
}

impl TestComposition {
    pub fn new(width: u32, height: u32, fps: u32, duration_frames: u32) -> Self {
        TestComposition {
            config: CompositionConfig::new(width, height, fps, duration_frames)
                .expect("valid test composition config"),
        }
    }
}

impl Composition for TestComposition {
    fn config(&self) -> CompositionConfig {
        self.config
    }

    fn name(&self) -> &str {
        "test-pattern"
    }

    fn render_frame(&self, frame: u32, ctx: &mut RenderContext) {
        let cfg = ctx.config();
        let (w, h) = cfg.dimensions();
        ctx.canvas().clear(Rgba::rgb(0, 0, 0));
        if ctx.is_transparent() {
            ctx.canvas().clear_transparent();
        }
        let t = cfg.progress(frame);
        let size = 32.0;
        let x = (w - size) * t;
        ctx.canvas().fill_rect(
            x,
            h * 0.5 - size * 0.5,
            size,
            size,
            &crate::canvas::Fill::solid(Rgba::rgb(255, 255, 255)),
            1.0,
            crate::canvas::Transform2D::identity(),
            crate::canvas::Blend::Normal,
        );
    }
}

/// Builds a `RenderContext` for a composition, propagating font errors.
pub fn prepare_context(
    config: CompositionConfig,
    fonts: FontSet,
    frame: u32,
    transparent: bool,
) -> RenderContext {
    let mut ctx = RenderContext::new(config, fonts, frame);
    if transparent {
        ctx.set_transparent(true);
    }
    ctx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_enforces_even_dimensions() {
        let cfg = CompositionConfig::new(1279, 721, 30, 180).unwrap();
        assert_eq!(cfg.width, 1280);
        assert_eq!(cfg.height, 722);
        assert!(cfg.is_even());

        let already_even = CompositionConfig::new(1280, 720, 30, 180).unwrap();
        assert_eq!(already_even.width, 1280);
        assert_eq!(already_even.height, 720);

        assert!(CompositionConfig::new(0, 720, 30, 180).is_none());
        assert!(CompositionConfig::new(1280, 0, 30, 180).is_none());
        assert!(CompositionConfig::new(1280, 720, 0, 180).is_none());
        assert!(CompositionConfig::new(1280, 720, 30, 0).is_none());

        let odd = CompositionConfig {
            width: 101,
            height: 55,
            fps: 24,
            duration_frames: 48,
        };
        assert!(!odd.is_even());
        let fixed = odd.normalized();
        assert_eq!((fixed.width, fixed.height), (102, 56));
    }

    #[test]
    fn timeline_helpers_are_consistent() {
        let cfg = CompositionConfig::new(1280, 720, 30, 180).unwrap();
        assert!((cfg.duration_secs() - 6.0).abs() < 1e-6);
        assert!((cfg.frame_time(0) - 0.0).abs() < 1e-6);
        assert!((cfg.frame_time(30) - 1.0).abs() < 1e-6);
        assert!((cfg.frame_time(90) - 3.0).abs() < 1e-6);
        assert!((cfg.frame_time(180) - 6.0).abs() < 1e-6);
        assert_eq!(cfg.progress(0), 0.0);
        assert_eq!(cfg.progress(179), 1.0);
        assert!((cfg.progress(90) - 0.5).abs() < 0.01);
        // Clamps beyond the end.
        assert_eq!(cfg.progress(9999), 1.0);
        assert_eq!(cfg.frame_range().count(), 180);
        assert_eq!(cfg.dimensions(), (1280.0, 720.0));
        // Single-frame compositions never divide by zero.
        let single = CompositionConfig::new(64, 64, 30, 1).unwrap();
        assert_eq!(single.progress(0), 1.0);
    }

    #[test]
    fn test_composition_renders_moving_square() {
        let comp = TestComposition::new(128, 64, 30, 10);
        let fonts = FontSet::system_default().unwrap();
        let first = comp.render_to_canvas(fonts.clone(), 0, false);
        let last = comp.render_to_canvas(fonts, 9, false);
        let lit_first: Vec<usize> = first
            .data()
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 128)
            .map(|(i, _)| i)
            .collect();
        let lit_last: Vec<usize> = last
            .data()
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[0] > 128)
            .map(|(i, _)| i)
            .collect();
        assert!(!lit_first.is_empty() && !lit_last.is_empty());
        // The square moves right, so the centroid shifts.
        let cx = |v: &[usize]| v.iter().map(|i| (i % 128) as f32).sum::<f32>() / v.len() as f32;
        assert!(cx(&lit_last) > cx(&lit_first) + 10.0);
    }

    #[test]
    fn transparent_context_clears_alpha() {
        let cfg = CompositionConfig::new(64, 64, 30, 10).unwrap();
        let fonts = FontSet::system_default().unwrap();
        let mut ctx = RenderContext::new(cfg, fonts, 0);
        assert!(!ctx.is_transparent());
        assert_eq!(ctx.canvas_ref().data()[3], 255);
        ctx.set_transparent(true);
        assert!(ctx.is_transparent());
        assert_eq!(ctx.canvas_ref().data()[3], 0);
        ctx.set_transparent(false);
        assert_eq!(ctx.canvas_ref().data()[3], 255);
        assert_eq!(ctx.frame(), 0);
        assert_eq!(ctx.time(), 0.0);
        assert_eq!(ctx.progress(), 0.0);
    }
}
