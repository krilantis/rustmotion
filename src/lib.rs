//! # Rustmotion
//!
//! A lean, Rust-native "video as code" engine.
//!
//! Rustmotion turns a [`Composition`](timeline::Composition) — a pure function
//! from a frame index to pixels — into a deterministic, parallel render of
//! clean lossless PNG plates plus H.264 MP4 and GIF deliverables.
//!
//! ## Layers of the stack
//!
//! | module | responsibility |
//! |---|---|
//! | [`timeline`] | `CompositionConfig`, the `Composition` trait, `RenderContext` |
//! | [`easing`] | interpolation, easing curves, colour blending |
//! | [`canvas`] | 2D primitives, gradients, transforms, offscreen layers, blend modes |
//! | [`text`] | font loading, measurement, tracked/aligned/shadowed text |
//! | [`renderer`] | deterministic parallel frame rendering + plate sequence export |
//! | [`encoder`] | ffmpeg-backed MP4/GIF encoding |
//! | [`demo`] | the "AI Conglomerate" intro bumper |
//!
//! ## Example
//!
//! ```no_run
//! use rustmotion::canvas::{Blend, Fill, Rgba, Transform2D};
//! use rustmotion::timeline::{Composition, CompositionConfig, RenderContext};
//!
//! struct Bumper {
//!     config: CompositionConfig,
//! }
//!
//! impl Bumper {
//!     fn new() -> Self {
//!         Bumper {
//!             config: CompositionConfig::new(1280, 720, 30, 90).unwrap(),
//!         }
//!     }
//! }
//!
//! impl Composition for Bumper {
//!     fn config(&self) -> CompositionConfig {
//!         self.config
//!     }
//!
//!     fn render_frame(&self, frame: u32, ctx: &mut RenderContext) {
//!         let t = ctx.progress();
//!         ctx.canvas().clear(Rgba::rgb(6, 8, 18));
//!         ctx.canvas().fill_circle(
//!             640.0,
//!             360.0,
//!             40.0 + 80.0 * t,
//!             &Fill::radial(
//!                 (0.0, 0.0),
//!                 120.0,
//!                 Rgba::rgb(72, 226, 255),
//!                 Rgba::rgba(72, 226, 255, 0),
//!             ),
//!             1.0,
//!             Transform2D::translate(640.0, 360.0),
//!             Blend::Screen,
//!         );
//!         let _ = frame;
//!     }
//! }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_debug_implementations)]

pub mod canvas;
pub mod cinetic_demo;
pub mod demo;
pub mod easing;
pub mod encoder;
pub mod fx;
pub mod motion;
pub mod renderer;
pub mod tempo;
pub mod text;
pub mod timeline;

pub use canvas::{
    Blend, Canvas, Fill, Layer, Rgba, Stop, StrokeStyle, Transform2D,
};
pub use easing::{interpolate, interpolate_color, Easing};
pub use renderer::{render_all, render_frame_png, RenderOptions, RenderedFrame};
pub use text::{FontSet, TextStyle};
pub use timeline::{Composition, CompositionConfig, RenderContext};

/// Version of the engine, mirrored from `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Renders the bundled demo composition, a convenience entry point for the CLI.
pub fn demo_composition() -> demo::AiConglomerate {
    demo::AiConglomerate::new()
}
