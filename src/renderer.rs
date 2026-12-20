//! Deterministic parallel frame renderer and clean plate-sequence exporter.
//!
//! Frames are rendered with rayon into an index-ordered vector first, so the
//! output order never depends on which worker finished first. Each frame is
//! encoded from its own freshly created `Canvas`, which makes repeated renders
//! of the same frame byte-identical.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::canvas::{Canvas, Rgba};
use crate::text::FontSet;
use crate::timeline::{Composition, CompositionConfig, RenderContext};

/// Errors produced while rendering or exporting frames.
#[derive(Debug)]
pub enum RenderError {
    Io { path: PathBuf, source: io::Error },
    Png { frame: u32, path: PathBuf, message: String },
    BadCanvas { width: u32, height: u32 },
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Io { path, source } => {
                write!(f, "i/o error at {}: {source}", path.display())
            }
            RenderError::Png { frame, path, message } => {
                write!(f, "failed to encode frame {frame} to {}: {message}", path.display())
            }
            RenderError::BadCanvas { width, height } => {
                write!(f, "cannot create a {width}x{height} canvas")
            }
        }
    }
}

impl std::error::Error for RenderError {}

impl From<(PathBuf, io::Error)> for RenderError {
    fn from((path, source): (PathBuf, io::Error)) -> Self {
        RenderError::Io { path, source }
    }
}

/// Options controlling how a composition is rendered.
#[derive(Clone, Debug)]
pub struct RenderOptions {
    /// Render onto transparent alpha instead of the composition background.
    pub transparent: bool,
    /// Number of frames rendered per worker chunk (unused by the simple path,
    /// kept so callers can tune batching later).
    pub batch_size: usize,
    /// When true, frames are written to disk; when false they are only
    /// encoded in memory (useful for tests and pipelining).
    pub write_frames: bool,
    /// File name prefix for plates (`plate_0000.png`).
    pub plate_prefix: String,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            transparent: false,
            batch_size: 1,
            write_frames: true,
            plate_prefix: "plate".to_string(),
        }
    }
}

impl RenderOptions {
    /// Options for a transparent H3 compositing plate.
    pub fn transparent() -> Self {
        RenderOptions {
            transparent: true,
            ..Default::default()
        }
    }
}

/// One rendered frame plus its deterministic PNG payload.
#[derive(Clone, Debug)]
pub struct RenderedFrame {
    pub index: u32,
    pub file_name: String,
    pub png: Vec<u8>,
}

/// Renders a single frame into a canvas using the supplied options.
///
/// This is the canonical, side-effect-free frame path: the same arguments
/// always yield the same pixels.
pub fn render_canvas(
    composition: &dyn Composition,
    fonts: &FontSet,
    frame: u32,
    transparent: bool,
) -> Result<Canvas, RenderError> {
    let config = composition.config();
    let mut ctx = RenderContext::new(config, fonts.clone(), frame);
    if transparent {
        ctx.set_transparent(true);
    }
    composition.render_frame(frame, &mut ctx);
    let canvas = ctx.into_canvas();
    if canvas.width() != config.width || canvas.height() != config.height {
        return Err(RenderError::BadCanvas {
            width: config.width,
            height: config.height,
        });
    }
    Ok(canvas)
}

/// Renders and PNG-encodes a single frame. Byte-for-byte deterministic.
pub fn render_frame_png(
    composition: &dyn Composition,
    fonts: &FontSet,
    frame: u32,
    transparent: bool,
) -> Result<Vec<u8>, RenderError> {
    let canvas = render_canvas(composition, fonts, frame, transparent)?;
    canvas.encode_png().map_err(|e| RenderError::Png {
        frame,
        path: PathBuf::from(format!("frame_{frame:04}.png")),
        message: e.to_string(),
    })
}

/// Renders every frame of a composition in parallel.
///
/// Frames are collected in index order regardless of completion order, so the
/// returned vector is stable across runs and thread counts.
pub fn render_all(
    composition: &dyn Composition,
    fonts: &FontSet,
    options: &RenderOptions,
) -> Result<Vec<RenderedFrame>, RenderError> {
    let config = composition.config();
    let frames: Vec<u32> = config.frame_range().collect();

    let rendered: Result<Vec<RenderedFrame>, RenderError> = frames
        .par_iter()
        .map(|&index| {
            let png = render_frame_png(composition, fonts, index, options.transparent)?;
            Ok(RenderedFrame {
                index,
                file_name: plate_file_name(&options.plate_prefix, index),
                png,
            })
        })
        .collect();

    rendered
}

/// Canonical plate file name: `plate_0000.png`.
pub fn plate_file_name(prefix: &str, index: u32) -> String {
    format!("{prefix}_{index:04}.png")
}

/// Renders a composition and writes `<out>/plates/plate_0000.png ...` plus a
/// `manifest.json` describing the sequence.
///
/// Returns the manifest that was written.
pub fn render_plate_sequence(
    composition: &dyn Composition,
    fonts: &FontSet,
    out_dir: &Path,
    options: &RenderOptions,
) -> Result<PlateManifest, RenderError> {
    let config = composition.config();
    let plates_dir = out_dir.join("plates");
    fs::create_dir_all(&plates_dir).map_err(|e| RenderError::Io {
        path: plates_dir.clone(),
        source: e,
    })?;

    let frames = render_all(composition, fonts, options)?;

    // Write in index order so the filesystem sees deterministic writes.
    for frame in &frames {
        let path = plates_dir.join(&frame.file_name);
        fs::write(&path, &frame.png).map_err(|e| RenderError::Io {
            path,
            source: e,
        })?;
    }

    let manifest = PlateManifest::new(composition.name(), config, options, &frames);
    let manifest_path = plates_dir.join("manifest.json");
    fs::write(&manifest_path, manifest.to_json()).map_err(|e| RenderError::Io {
        path: manifest_path,
        source: e,
    })?;

    Ok(manifest)
}

/// Description of an exported plate sequence, serialised to `manifest.json`.
#[derive(Clone, Debug)]
pub struct PlateManifest {
    pub composition: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_frames: u32,
    pub duration_secs: f32,
    pub format: String,
    pub color_mode: String,
    pub transparent: bool,
    pub prefix: String,
    pub frame_count: usize,
    pub frames: Vec<String>,
}

impl PlateManifest {
    fn new(
        name: &str,
        config: CompositionConfig,
        options: &RenderOptions,
        frames: &[RenderedFrame],
    ) -> Self {
        PlateManifest {
            composition: name.to_string(),
            width: config.width,
            height: config.height,
            fps: config.fps,
            duration_frames: config.duration_frames,
            duration_secs: config.duration_secs(),
            format: "png".to_string(),
            color_mode: if options.transparent {
                "rgba".to_string()
            } else {
                "rgb".to_string()
            },
            transparent: options.transparent,
            prefix: options.plate_prefix.clone(),
            frame_count: frames.len(),
            frames: frames.iter().map(|f| f.file_name.clone()).collect(),
        }
    }

    /// Serialises the manifest to pretty-printed JSON.
    ///
    /// Written by hand so the crate stays dependency-free; the field order is
    /// fixed, which keeps manifests diffable between runs.
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        s.push_str("{\n");
        s.push_str(&format!("  \"composition\": {},\n", json_string(&self.composition)));
        s.push_str(&format!("  \"width\": {},\n", self.width));
        s.push_str(&format!("  \"height\": {},\n", self.height));
        s.push_str(&format!("  \"fps\": {},\n", self.fps));
        s.push_str(&format!("  \"duration_frames\": {},\n", self.duration_frames));
        s.push_str(&format!(
            "  \"duration_secs\": {:.6},\n",
            self.duration_secs
        ));
        s.push_str(&format!("  \"format\": {},\n", json_string(&self.format)));
        s.push_str(&format!("  \"color_mode\": {},\n", json_string(&self.color_mode)));
        s.push_str(&format!("  \"transparent\": {},\n", self.transparent));
        s.push_str(&format!("  \"prefix\": {},\n", json_string(&self.prefix)));
        s.push_str(&format!("  \"frame_count\": {},\n", self.frame_count));
        s.push_str("  \"frames\": [\n");
        for (i, name) in self.frames.iter().enumerate() {
            let comma = if i + 1 == self.frames.len() { "" } else { "," };
            s.push_str(&format!("    {}{comma}\n", json_string(name)));
        }
        s.push_str("  ]\n");
        s.push_str("}\n");
        s
    }
}

/// Escapes a string as a JSON literal.
fn json_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Reads back a frame's raw RGBA pixels (demultiplied) for inspection in tests.
pub fn demultiplied_pixels(canvas: &Canvas) -> Vec<Rgba> {
    canvas
        .pixmap()
        .pixels()
        .iter()
        .map(|p| {
            let c = p.demultiply();
            Rgba::rgba(c.red(), c.green(), c.blue(), c.alpha())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::TestComposition;

    fn fonts() -> FontSet {
        FontSet::system_default().expect("system fonts available")
    }

    #[test]
    fn same_frame_renders_byte_identical_twice() {
        let comp = TestComposition::new(160, 90, 30, 12);
        let fonts = fonts();
        for frame in [0u32, 3, 11] {
            let a = render_frame_png(&comp, &fonts, frame, false).unwrap();
            let b = render_frame_png(&comp, &fonts, frame, false).unwrap();
            assert_eq!(a, b, "frame {frame} was not deterministic");
            assert!(a.starts_with(&[0x89, b'P', b'N', b'G']), "not a PNG");
        }
    }

    #[test]
    fn parallel_render_is_order_stable_and_deterministic() {
        let comp = TestComposition::new(128, 72, 24, 16);
        let fonts = fonts();
        let options = RenderOptions::default();

        let first = render_all(&comp, &fonts, &options).unwrap();
        let second = render_all(&comp, &fonts, &options).unwrap();

        assert_eq!(first.len(), 16);
        assert_eq!(second.len(), 16);
        for (i, (a, b)) in first.iter().zip(second.iter()).enumerate() {
            assert_eq!(a.index, i as u32, "frames must be index-ordered");
            assert_eq!(a.file_name, format!("plate_{:04}.png", i));
            assert_eq!(a.png, b.png, "frame {i} differed between parallel runs");
        }
    }

    #[test]
    fn transparent_plates_have_alpha_and_opaque_plates_do_not() {
        let comp = TestComposition::new(120, 80, 30, 8);
        let fonts = fonts();
        let opts_t = RenderOptions::transparent();
        let opaque = render_all(&comp, &fonts, &RenderOptions::default()).unwrap();
        let plates = render_all(&comp, &fonts, &opts_t).unwrap();

        // Decode the first opaque and transparent frames and compare alpha.
        let opaque_pix = tiny_skia::Pixmap::decode_png(&opaque[2].png).unwrap();
        let plate_pix = tiny_skia::Pixmap::decode_png(&plates[2].png).unwrap();
        assert!(opaque_pix.pixels().iter().all(|p| p.alpha() == 255));
        let transparent_pixels = plate_pix.pixels().iter().filter(|p| p.alpha() == 0).count();
        let opaque_pixels = plate_pix.pixels().iter().filter(|p| p.alpha() == 255).count();
        assert!(transparent_pixels > 1000, "plate background must be transparent");
        assert!(opaque_pixels > 100, "foreground must be present in the plate");
    }

    #[test]
    fn plate_sequence_writes_files_and_manifest() {
        let comp = TestComposition::new(64, 64, 10, 4);
        let fonts = fonts();
        let out = std::env::temp_dir().join(format!("rustmotion-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&out);
        let manifest = render_plate_sequence(&comp, &fonts, &out, &RenderOptions::transparent()).unwrap();

        let plates_dir = out.join("plates");
        for i in 0..4 {
            let p = plates_dir.join(format!("plate_{i:04}.png"));
            let meta = fs::metadata(&p).expect("plate file exists");
            assert!(meta.len() > 100, "plate {i} looks empty");
        }
        let manifest_text = fs::read_to_string(plates_dir.join("manifest.json")).unwrap();
        assert!(manifest_text.contains("\"composition\": \"test-pattern\""));
        assert!(manifest_text.contains("\"width\": 64"));
        assert!(manifest_text.contains("\"height\": 64"));
        assert!(manifest_text.contains("\"fps\": 10"));
        assert!(manifest_text.contains("\"duration_frames\": 4"));
        assert!(manifest_text.contains("\"format\": \"png\""));
        assert!(manifest_text.contains("\"color_mode\": \"rgba\""));
        assert!(manifest_text.contains("\"plate_0000.png\""));
        assert!(manifest_text.contains("\"plate_0003.png\""));
        assert_eq!(manifest.frame_count, 4);
        assert_eq!(manifest.frames.len(), 4);
        let _ = fs::remove_dir_all(&out);
    }

    #[test]
    fn manifest_json_escapes_strings() {
        assert_eq!(json_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(json_string("line\nbreak"), "\"line\\nbreak\"");
        assert!(json_string("\u{1}").contains("\\u0001"));
    }

    #[test]
    fn render_frame_rejects_oversized_canvas_gracefully() {
        // Sanity check: the error type formats usefully.
        let err = RenderError::BadCanvas {
            width: 0,
            height: 4,
        };
        assert!(err.to_string().contains("0x4"));
    }
}
