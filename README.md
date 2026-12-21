# Rustmotion

**A lean, Rust-native "video as code" engine.**

Rustmotion turns a composition — a pure function from a frame index to pixels — into a
deterministic, parallel render of lossless PNG plates plus H.264 MP4 and GIF deliverables.

It is Remotion-*in-spirit* (write code, get video) but built from scratch in Rust: no Node,
no Chromium, no headless browser, no GPU, no CDN downloads. The whole engine is
`tiny-skia` (2D rasterization), `ab_glyph` (font outlines) and `rayon` (parallelism), plus
`ffmpeg` as the only external binary for muxing.

```
cargo build --release
./target/release/rustmotion render --out out
```

That single command renders the bundled **"AI Conglomerate"** intro bumper (1280×720,
30 fps, 6.0 s) into:

```
out/
  plates/
    plate_0000.png … plate_0179.png   # 180 lossless RGBA plates
    manifest.json                     # sequence metadata for H3 pipelines
  output.mp4                          # H.264 / yuv420p / crf 18 / faststart / 30 fps
  output.gif                          # two-pass palette GIF, 15 fps, 640 px wide
```

---

## Why

Modern video pipelines increasingly need *frames as data*: clean plate sequences that a
downstream compositor or generative video model can ingest, plus a review-ready MP4/GIF.
Rustmotion treats that as the primary output rather than an afterthought:

- **Deterministic.** Rendering the same frame twice produces byte-identical PNGs. No
  randomness, no wall-clock time, no shared caches, no thread-order dependence.
- **Parallel.** All frames render concurrently through `rayon` and are collected in index
  order, so output is identical regardless of core count.
- **Self-contained.** Pure-Rust rendering; the only external dependency is `ffmpeg` for
  muxing (and you can skip it with `--plates-only`).
- **Plates first.** The PNG sequence and its `manifest.json` are a first-class deliverable,
  with an alpha-plate mode for compositing.

---

## Features

| Area | What you get |
|---|---|
| **Composition & timeline** | `CompositionConfig { width, height, fps, duration_frames }` with even-dimension enforcement for yuv420p; `duration_secs()`, `frame_time(frame)`, `progress(frame)`; the `Composition: Sync` trait (`config()` + `render_frame(frame, ctx)`). |
| **Easing** | `Linear`, all quad/cubic/quartic in/out/in-out curves, `EaseOutExpo`, `EaseOutBack`, and arbitrary `CubicBezier(x1, y1, x2, y2)`. |
| **Interpolation** | `interpolate(frame, in_range, out_range, easing)` with input clamping, plus `interpolate_color` for smooth RGBA transitions. |
| **2D drawing** | Solid fills, transparent clears, linear and radial gradients (multi-stop), filled/stroked rects, rounded rects, circles/ellipses, lines, polygons and arbitrary paths — all with 2D transforms (translate / scale / rotate) and per-draw alpha. |
| **Layered compositing** | Offscreen `Layer` pixmaps composited onto a parent canvas with opacity, transform and blend mode (`Normal`, `Multiply`, `Screen`, `Overlay`, `Add`, `Difference`, …). |
| **Text** | `ab_glyph` outlines with system font fallback, text measurement, left/centre/right alignment, tracking (letter-spacing), gradient or solid fills, opacity, and optional blurred drop shadows. |
| **Renderer** | Deterministic parallel rendering of `0..duration_frames`, lossless PNG encoding, plate-sequence export with `manifest.json`. |
| **H3 plate workflow** | `<out>/plates/plate_NNNN.png` + `manifest.json` recording composition name, width, height, fps, duration, format, colour mode and every frame filename. `--transparent` emits RGBA plates with a transparent background for overlaying onto other footage. |
| **Encoder** | `output.mp4` via libx264 (`-pix_fmt yuv420p -crf 18 -movflags +faststart`, exact fps) and `output.gif` via a two-pass `palettegen`/`paletteuse` filtergraph. |
| **Demo** | "AI Conglomerate" intro bumper: 1280×720, 30 fps, 180 frames — converging hexagonal emblem, kinetic typography, ambient shimmer, clean outro fade. |

---

## Quickstart

### Requirements

- Rust (stable) — `rustc`/`cargo`
- `ffmpeg` on `PATH` (only needed for MP4/GIF; `--plates-only` works without it)
- A TTF/OTF font — DejaVu Sans is used automatically when present, or pass `--font`

### Build

```bash
cargo build --release
```

### Render the demo

```bash
./target/release/rustmotion render --out out
```

### CLI

```
rustmotion render [OPTIONS]

  -o, --out <DIR>      Output directory (default: `out`)
      --plates-only    Write only the clean PNG plate sequence + manifest.json
      --plates         Explicitly select clean plate export (default behaviour)
      --transparent    Render RGBA plates with a transparent background
      --no-gif         Skip the GIF encode
      --no-mp4         Skip the MP4 encode
      --font <PATH>    Use this TTF/OTF face for display text
  -h, --help           Show help
  -V, --version        Print the version
```

### Transparent plates for H3 compositing

```bash
# Foreground overlay: emblem + typography on alpha, no backdrop, no MP4/GIF
./target/release/rustmotion render --out out/overlay --transparent --plates-only
```

`out/overlay/plates/manifest.json` records `"color_mode": "rgba"` and
`"transparent": true`, so a downstream tool can ingest the sequence directly:

```json
{
  "composition": "ai-conglomerate-intro",
  "width": 1280,
  "height": 720,
  "fps": 30,
  "duration_frames": 180,
  "duration_secs": 6.000000,
  "format": "png",
  "color_mode": "rgba",
  "transparent": true,
  "prefix": "plate",
  "frame_count": 180,
  "frames": [
    "plate_0000.png",
    "plate_0001.png"
  ]
}
```

---

## Architecture

```
src/
  lib.rs        crate root, re-exports, ASCII diagram of the stack
  timeline.rs   CompositionConfig, the Composition trait, RenderContext
  easing.rs     easing curves, cubic-bezier, interpolate / interpolate_color
  canvas.rs     Rgba, Fill (solid/linear/radial), Transform2D, StrokeStyle,
                Canvas (tiny-skia), Layer compositing, blend modes
  text.rs       FontSet (system fallback), measure_text, draw_text, shadows
  renderer.rs   deterministic parallel frame rendering, plate export, manifest
  encoder.rs    ffmpeg MP4 + two-pass GIF encoding
  demo.rs       the "AI Conglomerate" intro bumper
  main.rs       CLI
```

### How a frame is made

1. `renderer::render_all` fans `0..duration_frames` out to rayon workers.
2. Each worker creates a fresh `RenderContext` (its own `Canvas`) and calls
   `Composition::render_frame(frame, &mut ctx)`.
3. `ctx.canvas()` exposes the drawing surface; `ctx.fonts()` exposes the loaded font pair;
   `ctx.time()` / `ctx.progress()` / `ctx.config()` expose the timeline.
4. The finished canvas is PNG-encoded (straight alpha, lossless) and returned in
   index order.
5. `render_plate_sequence` writes `plates/plate_NNNN.png` in order plus `manifest.json`.
6. `encoder` feeds that exact plate sequence to `ffmpeg` for the MP4 and GIF — so the
   video is always derived from the same frames you exported.

Because a composition only depends on `frame` and its immutable `self`, rendering is
embarrassingly parallel *and* reproducible.

---

## API example

Implement `Composition` and render it:

```rust
use rustmotion::canvas::{Blend, Fill, Rgba, Transform2D};
use rustmotion::easing::{interpolate, Easing};
use rustmotion::renderer::{render_plate_sequence, RenderOptions};
use rustmotion::text::{draw_text_centered_in, FontSet, TextStyle};
use rustmotion::timeline::{Composition, CompositionConfig, RenderContext};

#[derive(Clone)]
struct TitleCard {
    config: CompositionConfig,
}

impl TitleCard {
    fn new() -> Self {
        TitleCard {
            // 1280x720, 30 fps, 3 seconds (90 frames)
            config: CompositionConfig::new(1280, 720, 30, 90).unwrap(),
        }
    }
}

impl Composition for TitleCard {
    fn config(&self) -> CompositionConfig {
        self.config
    }

    fn name(&self) -> &str {
        "title-card"
    }

    fn render_frame(&self, frame: u32, ctx: &mut RenderContext) {
        let t = ctx.time();                 // seconds
        let cx = ctx.config().width as f32 * 0.5;

        // Dark radial backdrop
        ctx.canvas().clear(Rgba::rgb(4, 6, 16));
        ctx.canvas().fill_circle(
            cx,
            360.0,
            420.0,
            &Fill::radial(
                (0.0, 0.0),
                420.0,
                Rgba::rgba(60, 200, 255, 90),
                Rgba::rgba(60, 200, 255, 0),
            ),
            1.0,
            Transform2D::translate(cx, 360.0),  // radial gradient in local space
            Blend::Screen,
        );

        // Kinetic title: rises 30 px while fading and tightening tracking
        let p = interpolate(t, (0.2, 1.0), (0.0, 1.0), Easing::EaseOutCubic);
        let style = TextStyle::new(72.0)
            .color(Rgba::rgb(240, 250, 255))
            .tracking(2.0 + (1.0 - p) * 14.0)
            .opacity(p);
        let fonts = ctx.fonts().clone();
        draw_text_centered_in(
            ctx.canvas(),
            fonts.bold(),
            "HELLO RUSTMOTION",
            cx,
            360.0 + (1.0 - p) * 30.0,
            &style,
        );
        let _ = frame;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let comp = TitleCard::new();
    let fonts = FontSet::system_default()?;
    let opts = RenderOptions::default();          // or RenderOptions::transparent()
    let manifest = render_plate_sequence(&comp, &fonts, std::path::Path::new("out"), &opts)?;
    println!("wrote {} plates", manifest.frame_count);
    Ok(())
}
```

Rendering a single frame to bytes (useful for previews and tests):

```rust
use rustmotion::renderer::render_frame_png;

let png: Vec<u8> = render_frame_png(&TitleCard::new(), &fonts, 45, false)?;
let transparent_png: Vec<u8> = render_frame_png(&TitleCard::new(), &fonts, 45, true)?;
```

Timeline and easing helpers:

```rust
use rustmotion::easing::{interpolate, interpolate_color, Easing};
use rustmotion::timeline::CompositionConfig;

let cfg = CompositionConfig::new(1280, 720, 30, 180).unwrap();
assert_eq!(cfg.width % 2, 0);               // even dimensions enforced
assert!((cfg.duration_secs() - 6.0).abs() < 1e-6);
assert!((cfg.frame_time(30) - 1.0).abs() < 1e-6);

// Clamped input, eased output
let x = interpolate(0.5, (0.0, 1.0), (-40.0, 0.0), Easing::EaseOutBack);
let bez = Easing::CubicBezier(0.25, 0.1, 0.25, 1.0).apply(0.5);

// Smooth RGBA transitions
let fade = interpolate_color(10.0, (0.0, 30.0), ([0, 0, 0, 0], [255, 255, 255, 255]), Easing::Linear);
```

---

## Testing

```bash
cargo test
```

The suite covers:

- **Easing** — bounds and values for every curve, monotonicity, clamping, and cubic-bezier
  accuracy against an independent bisection solver.
- **Interpolation** — input clamping, descending ranges, degenerate ranges, colour blending.
- **Canvas** — non-empty pixels for rects, rounded rects, circles, lines and polygons;
  gradients; transforms; layer compositing with opacity, `Screen` and `Multiply`.
- **Text** — font loading, measurement, alignment, tracking, gradient fills, drop shadows,
  clipping at canvas edges.
- **Transparent plates** — alpha background preserved, foreground present.
- **Determinism** — the same frame rendered twice is byte-identical, for both opaque frames
  and transparent plates, including a parallel render of a full sequence.
- **Plate export** — file names, `manifest.json` contents, JSON string escaping.
- **Encoder** — required ffmpeg flags (`libx264`, `-pix_fmt yuv420p`, `-crf 18`,
  `-movflags +faststart`, `palettegen`/`paletteuse`), missing-input handling.
- **Demo** — keyframes are non-blank with real contrast, the title is centred and unclipped,
  the outro lands on a clean dark frame, and phases progress over time.
- **CLI** — flag parsing, defaults, help/version, error paths.

---

## Cinetic effects and pace review

Compositing effects and timing ideas ported from
[Cinetic](https://github.com/Leonxlnx/cinetic) (MIT, (c) 2026 Leonxlnx) — an
independent Rust re-implementation for Rustmotion; no Cinetic code, media or
font files are included. See `THIRD_PARTY_NOTICES.md` and
`/srv/rustizer-tasks/CINETIC_PORT_OUT.md` for the port table.

| Module | What it gives you |
|---|---|
| `fx` | Eight effects on premultiplied RGBA `Plate` buffers: `coarse_cut` (resolution cut), `Front` + `front_cut` (advancing matte ordered by a field or silhouette distance, with a moving rim), `split` (open a seam), `bands` (moving bands), `Transfer` (ink becomes points and lands), `rack` (arrive into focus), `stamp` (project an RGBA tile with shutter exposure), `spill` (light spread in linear light), plus `matte` / `over`. Exact endpoint copies at `t <= 0` and `t >= 1`; deterministic (SplitMix64 seeds). |
| `motion` | Timing and layout helpers: `travel`, `arrive`, `settle`, `sharp_ease`, `smooth`, `beat_frame`, `exchange`, `sweep`, `ridge`, `row`/`Span`, `Polyline`. |
| `tempo` | Pace review: sample a plate sequence every 100 ms, compare with 200 ms earlier (>16 code-value change), report quiet runs, review windows and the strongest passage. |
| `cinetic_demo` | 8 s showcase film (640x360, 30 fps, 240 frames): one 1-second shot per effect, original plates and copy, every caption fades out. |

```bash
rustmotion cinetic --out out/cinetic_demo          # render the 8-effect showcase
rustmotion tempo --plates-dir out/cinetic_demo/plates --out out/cinetic_demo/pace.json
```

Timings and direction notes adopted from Cinetic (trials at 60 fps; scale to
your rate): a small arrival within 0.25 s, a variation 0.25–0.55 s later, a
composition change within 0.8–1.4 s, then one payoff; keep one place to read;
let a two-frame handover be checked frame by frame; no permanent on-screen
text in demos.

---

## Design notes

- **Even dimensions.** H.264's `yuv420p` subsamples chroma 2×2, so `CompositionConfig::new`
  rounds width and height up to even values and `normalized()` can fix a struct literal.
- **Radial gradients in local space.** A radial `Fill` is defined around `(0, 0)`; pass
  `Transform2D::translate(cx, cy)` as the draw transform to place it. The gradient support
  then matches the shape exactly, so glows feather to zero alpha with no clip edge.
- **No `unsafe`.** The crate is `#![forbid(unsafe_code)]`.
- **No extra dependencies.** The `manifest.json` writer is hand-rolled with a fixed field
  order so manifests are diffable between runs.

---

## License

MIT — see [LICENSE](LICENSE).

Copyright (c) 2026 Bobby Cagle (Krilantis)
