//! A short demo film exercising the eight compositing effects ported from the
//! Cinetic motion-design skill (MIT, (c) 2026 Leonxlnx, github.com/Leonxlnx/cinetic):
//! resolution cut, advancing matte, open a seam, moving bands, ink transfer,
//! focus, passing images and light on contact.
//!
//! 8 shots x 30 frames at 30 fps = 8 s, 640x360. Original plates and original
//! copy only; every caption fades in and away (no permanent on-screen text).
//! The sequence is a pure function of the frame index, so it renders
//! deterministically through the normal Rustmotion pipeline.

use crate::canvas::{Align, Blend, Canvas, Fill, Rgba, StrokeStyle, Transform2D};
use crate::easing::{interpolate, Easing};
use crate::fx::{
    bands, coarse_cut, matte, rack, spill, split, stamp, Axis, BandsOpt, CoarseCut, Front, Plate,
    RackOpt, StampOpt, Transfer,
};
use crate::motion::{self};
use crate::text::{draw_text, FontSet, Shadow, TextStyle};
use crate::timeline::{Composition, CompositionConfig, RenderContext};

const W: u32 = 640;
const H: u32 = 360;
const SHOT: u32 = 30;
const SHOTS: u32 = 8;

/// The Cinetic-port showcase composition.
#[derive(Clone, Debug)]
pub struct CineticDemo {
    config: CompositionConfig,
}

impl Default for CineticDemo {
    fn default() -> Self {
        Self::new()
    }
}

impl CineticDemo {
    /// 640x360, 30 fps, 240 frames (8 s): one 1-second shot per effect.
    pub fn new() -> Self {
        CineticDemo {
            config: CompositionConfig::new(W, H, 30, SHOT * SHOTS).expect("valid demo config"),
        }
    }
}

fn rng(seed: u64) -> crate::fx::Rng {
    crate::fx::Rng::new(seed)
}

fn with_alpha(c: Rgba, coverage: f32) -> [u8; 4] {
    let a = (c.a as f32 * coverage.clamp(0.0, 1.0))
        .round()
        .clamp(0.0, 255.0) as u8;
    let k = a as f32 / 255.0;
    [
        (c.r as f32 * k).round() as u8,
        (c.g as f32 * k).round() as u8,
        (c.b as f32 * k).round() as u8,
        a,
    ]
}

fn blend_px(px: &mut [u8], c: Rgba, coverage: f32) {
    let cov = coverage.clamp(0.0, 1.0);
    if cov <= 0.0 {
        return;
    }
    let src = with_alpha(c, cov);
    let sa = src[3] as u32;
    for ch in 0..4 {
        let dst = px[ch] as u32;
        px[ch] = (src[ch] as u32 + (dst * (255 - sa) + 127) / 255).min(255) as u8;
    }
}

fn paint_with<F: Fn(f32, f32) -> f32>(plate: &mut Plate, c: Rgba, coverage: F) {
    let w = plate.width as usize;
    let h = plate.height as usize;
    for y in 0..h {
        for x in 0..w {
            let cov = coverage(x as f32 + 0.5, y as f32 + 0.5);
            let o = (y * w + x) * 4;
            blend_px(&mut plate.data[o..o + 4], c, cov);
        }
    }
}

fn disc(plate: &mut Plate, cx: f32, cy: f32, r: f32, c: Rgba) {
    paint_with(plate, c, |x, y| {
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        (r - d + 0.5).clamp(0.0, 1.0)
    });
}

fn rounded_rect_mask(w: u32, h: u32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> Vec<f32> {
    let mut m = vec![0f32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let qx = ((x0 + x1) * 0.5 - px).abs() - ((x1 - x0) * 0.5 - radius);
            let qy = ((y0 + y1) * 0.5 - py).abs() - ((y1 - y0) * 0.5 - radius);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius;
            m[(y * w + x) as usize] = (0.5 - d).clamp(0.0, 1.0);
        }
    }
    m
}

fn grain(plate: &mut Plate, seed: u64, amp: f32) {
    let mut r = rng(seed);
    for px in plate.data.chunks_exact_mut(4) {
        let n = r.normal(0.0, amp);
        for ch in 0..3 {
            let v = px[ch] as f32 + n;
            px[ch] = v.round().clamp(0.0, 255.0) as u8;
        }
    }
}

// --- Shot plates (original artwork, all procedural) -------------------------

fn plate_a() -> Plate {
    let mut p = Plate::filled(W, H, Rgba::rgb(22, 28, 54));
    // Warm sunset bands.
    for y in 0..H {
        let f = y as f32 / H as f32;
        let c = Rgba::rgb(24, 26, 62).lerp(Rgba::rgb(214, 86, 60), f.powf(1.6));
        let o = (y * W) as usize * 4;
        for x in 0..W {
            let px = &mut p.data[o + x as usize * 4..o + x as usize * 4 + 4];
            px.copy_from_slice(&with_alpha(c, 1.0));
        }
    }
    // Wide warm rings + a soft disc.
    paint_with(&mut p, Rgba::rgba(255, 196, 120, 130), |x, y| {
        let d = ((x - 320.0).powi(2) + (y - 180.0).powi(2)).sqrt();
        let band = ((d / 22.0).sin() * 0.5 + 0.5).powf(3.0) * 0.5;
        band * ((90.0 - d) / 20.0).clamp(0.0, 1.0)
    });
    disc(&mut p, 320.0, 180.0, 46.0, Rgba::rgb(255, 232, 190));
    grain(&mut p, 11, 1.6);
    p
}

fn plate_b() -> Plate {
    let mut p = Plate::filled(W, H, Rgba::rgb(8, 16, 40));
    for y in 0..H {
        let f = y as f32 / H as f32;
        let c = Rgba::rgb(7, 16, 46).lerp(Rgba::rgb(42, 104, 214), f);
        let o = (y * W) as usize * 4;
        for x in 0..W {
            let px = &mut p.data[o + x as usize * 4..o + x as usize * 4 + 4];
            px.copy_from_slice(&with_alpha(c, 1.0));
        }
    }
    // Cool diagonal stripes and a lemon disc.
    paint_with(&mut p, Rgba::rgba(120, 200, 255, 90), |x, y| {
        let s = ((x * 0.5 + y) / 16.0).sin() * 0.5 + 0.5;
        s.powf(4.0) * 0.7
    });
    disc(&mut p, 320.0, 180.0, 62.0, Rgba::rgb(224, 255, 91));
    grain(&mut p, 23, 1.4);
    p
}

fn plate_c() -> Plate {
    let mut p = Plate::filled(W, H, Rgba::rgb(240, 236, 226));
    paint_with(&mut p, Rgba::rgb(32, 44, 110), |x, _y| {
        let s = ((x - 320.0).abs() / 26.0).floor() as u32 % 2;
        if s == 0 {
            0.85
        } else {
            0.0
        }
    });
    disc(&mut p, 320.0, 180.0, 70.0, Rgba::rgb(239, 66, 72));
    disc(&mut p, 320.0, 180.0, 30.0, Rgba::rgb(250, 240, 226));
    p
}

fn plate_d() -> Plate {
    let mut p = Plate::filled(W, H, Rgba::rgb(10, 18, 34));
    paint_with(&mut p, Rgba::rgba(70, 116, 210, 120), |x, y| {
        let v = ((x / W as f32) * 6.0 + (y / H as f32) * 4.0).sin();
        (v * 0.5 + 0.5).powf(2.0) * 0.6
    });
    // Scattered dots (the transfer destination, also drawn here as texture).
    for i in 0..12 {
        let cx = 90.0 + i as f32 * 42.0;
        let cy = 180.0 + ((i as f32) * 0.9).sin() * 70.0;
        disc(&mut p, cx, cy, 12.0, Rgba::rgba(224, 255, 91, 120));
    }
    p
}

fn tile(seed: u64) -> Plate {
    let mut t = Plate::filled(64, 64, Rgba::rgb(0, 0, 0));
    let palettes = [
        (Rgba::rgb(255, 108, 62), Rgba::rgb(255, 214, 150)),
        (Rgba::rgb(72, 150, 250), Rgba::rgb(206, 232, 255)),
        (Rgba::rgb(232, 66, 92), Rgba::rgb(255, 196, 170)),
        (Rgba::rgb(120, 96, 240), Rgba::rgb(224, 210, 255)),
    ];
    let (a, b) = palettes[(seed as usize) % palettes.len()];
    let mut r = rng(seed);
    for y in 8..56 {
        for x in 8..56 {
            let f = (x + y) as f32 / 112.0;
            let c = a.lerp(b, f);
            let o = (y * 64 + x) * 4;
            t.data[o..o + 4].copy_from_slice(&with_alpha(c, 1.0));
        }
    }
    for _ in 0..3 {
        let cx = r.range(18.0, 46.0);
        let cy = r.range(18.0, 46.0);
        disc(
            &mut t,
            cx,
            cy,
            r.range(5.0, 12.0),
            Rgba::rgba(255, 255, 255, 170),
        );
    }
    // Transparent outside the rounded square (alpha 0 premultiplied).
    for y in 0..64 {
        for x in 0..64 {
            if x < 8 || y < 8 || x >= 56 || y >= 56 {
                let o = (y * 64 + x) * 4;
                t.data[o..o + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    t
}

// --- Shot renderers ----------------------------------------------------------

fn shot_frame(shot: u32, local: f32) -> Plate {
    match shot {
        0 => shot_coarse(local),
        1 => shot_front(local),
        2 => shot_split(local),
        3 => shot_bands(local),
        4 => shot_transfer(local),
        5 => shot_rack(local),
        6 => shot_stamp(local),
        _ => shot_spill(local),
    }
}

fn shot_coarse(t: f32) -> Plate {
    let a = plate_a();
    let b = plate_b();
    let opt = CoarseCut {
        cell: 40,
        origin: (320, 180),
        peak: 7.0 / 17.0,
    };
    let p = coarse_cut(&a, &b, t, &opt);
    // A small riding accent: a thin bar that slides in and out with the cut.
    let mut out = p;
    let x = 46.0 + motion::travel(t, 0.0, 1.0, 2.0) * 60.0;
    paint_with(&mut out, Rgba::rgb(255, 255, 255), |px, py| {
        let in_bar = px >= x && px <= x + 4.0 && py >= 40.0 && py <= 320.0;
        if in_bar {
            0.8
        } else {
            0.0
        }
    });
    out
}

fn shot_front(t: f32) -> Plate {
    let a = plate_c();
    let b = plate_b();
    let ink = Plate::filled(W, H, Rgba::rgb(224, 255, 91));
    let mask = rounded_rect_mask(W, H, 150.0, 70.0, 490.0, 290.0, 36.0);
    let front = Front::from_mask(&mask, W, H, 6, 0.06, 7);
    let eased = motion::sharp_ease(t);
    front.cut(&a, &b, eased, 0.028, 0.095, Some(&ink))
}

fn shot_split(t: f32) -> Plate {
    let a = plate_a();
    let b = plate_c();
    split(&a, &b, t, Axis::X, 0.5, 0.75, 0.42)
}

fn shot_bands(t: f32) -> Plate {
    let a = plate_d();
    let b = plate_a();
    let cuts: Vec<u32> = (1..8).map(|i| i * H / 8).collect();
    let n = cuts.len() + 1;
    let order: Vec<f32> = (0..n)
        .map(|i| {
            let u = i as f32 / (n - 1) as f32;
            0.5 + 0.5 * (u * 6.3 - 2.2).sin()
        })
        .collect();
    let mut direction = Vec::new();
    for i in 0..n {
        direction.push(if i % 2 == 0 { 1 } else { -1 });
    }
    let opt = BandsOpt {
        cuts,
        order,
        lag: 0.54,
        direction,
        axis: Axis::X,
        blur: 14.0,
    };
    bands(&a, &b, t, &opt)
}

fn shot_transfer(t: f32) -> Plate {
    let ground = plate_d();
    let ink = Plate::filled(W, H, Rgba::rgb(224, 255, 91));
    let src = rounded_rect_mask(W, H, 270.0, 120.0, 370.0, 240.0, 30.0);
    let mut dst = vec![0f32; (W * H) as usize];
    for i in 0..7 {
        let cx = 120.0 + i as f32 * 68.0;
        let cy = 180.0 + (i as f32 * 0.9).sin() * 56.0;
        for y in 0..H {
            for x in 0..W {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let v = (13.0 - d + 0.5).clamp(0.0, 1.0);
                let idx = (y * W + x) as usize;
                if v > dst[idx] {
                    dst[idx] = v;
                }
            }
        }
    }
    let tr = Transfer::new(&src, &dst, W, H, 2600, 3, 0.20, (18.0, -42.0), 9.0);
    let eased = motion::smooth(t);
    let cov = tr.at(eased, 1.35, 1.25);
    matte(&ground, &ink, &cov)
}

fn shot_rack(t: f32) -> Plate {
    let mut base = plate_d();
    // A racked card entering from the right while soft.
    let card = tile(2);
    let opt = RackOpt {
        shift: (46.0, 0.0),
        sigma: 7.0,
        shutter: 0.5,
        extend: false,
    };
    let soft = motion::smooth(t);
    let t_arr = motion::sharp_ease(t);
    let _ = soft;
    // Push the whole background slightly with a racked accent, then the card.
    let mut bg = base.clone();
    disc(
        &mut bg,
        320.0 - 30.0 * (1.0 - t_arr),
        180.0,
        78.0,
        Rgba::rgb(239, 66, 72),
    );
    base = bg;
    let layer = if t_arr > 0.0 {
        rack(&card, t_arr.clamp(0.0, 1.0), &opt)
    } else {
        card.clone()
    };
    let mut out = base;
    let cx = 320.0;
    let w = layer.width as f32;
    let h = layer.height as f32;
    // Composite the racked card in the centre using a sub-plate window.
    let x0 = (cx - w / 2.0) as i32;
    let y0 = (180.0 - h / 2.0) as i32;
    // Manual alpha-over of a region.
    for y in 0..layer.height {
        for x in 0..layer.width {
            let dx = x0 + x as i32;
            let dy = y0 + y as i32;
            if dx < 0 || dy < 0 || dx >= W as i32 || dy >= H as i32 {
                continue;
            }
            let si = ((y * layer.width + x) * 4) as usize;
            let di = ((dy as u32 * W + dx as u32) * 4) as usize;
            let sa = layer.data[si + 3] as u32;
            for ch in 0..4 {
                let dst = out.data[di + ch] as u32;
                let src = layer.data[si + ch] as u32;
                out.data[di + ch] = (src + (dst * (255 - sa) + 127) / 255).min(255) as u8;
            }
        }
    }
    out
}

fn shot_stamp(t: f32) -> Plate {
    let mut out = plate_d();
    let tiles = [tile(0), tile(1), tile(2), tile(3)];
    // Two lanes of images crossing past the middle, with shutter exposure.
    for lane in 0..2 {
        let sign = if lane == 0 { -1.0 } else { 1.0 };
        let mut phase = -0.7 + 1.35 * motion::travel(t, 0.0, 1.0, 2.0);
        if lane == 1 {
            phase = 0.7 - 1.35 * motion::travel(t, 0.0, 1.0, 2.0);
        }
        for j in 0..4 {
            let z = phase + sign * j as f32 * 0.19;
            let cx = 320.0 + z * 360.0;
            let cy = 180.0 + sign * (24.0 + j as f32 * 12.0) + (z * 6.0).sin() * 18.0;
            let t_prev = 320.0 + (z - sign * 0.02) * 360.0;
            let vel = ((cx - t_prev), ((z * 6.0).cos()) * 18.0 * sign);
            let opt = StampOpt {
                scale: 0.95 + 0.10 * (z * 5.0).sin(),
                angle: 7.0 * (z * 4.0).cos(),
                opacity: 1.0,
                sigma: 1.2,
                travel: vel,
                shutter: 0.45,
            };
            out = stamp(&out, &tiles[j % 4], (cx, cy), &opt);
        }
    }
    out
}

fn shot_spill(t: f32) -> Plate {
    let mut base = plate_d();
    // A dark ground with an edge for the light to catch.
    paint_with(&mut base, Rgba::rgb(26, 36, 66), |x, _y| {
        if x > 400.0 {
            0.9
        } else {
            0.0
        }
    });
    // Moving emitter: a bright small disc travelling left to right.
    let cx = 120.0 + motion::travel(t, 0.0, 1.0, 2.4) * 400.0;
    let cy = 180.0 + (t * 6.0).sin() * 20.0;
    let r = 22.0;
    let mut emitter = vec![0f32; (W * H) as usize];
    for y in 0..H {
        for x in 0..W {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            emitter[(y * W + x) as usize] = (r - d + 0.5).clamp(0.0, 1.0);
        }
    }
    let lit = spill(&base, &emitter, (76, 182, 255), 86.0, 1.9);
    let mut out = lit;
    disc(&mut out, cx, cy, r, Rgba::rgb(196, 232, 255));
    out
}

fn caption(canvas: &mut Canvas, fonts: &FontSet, title: &str, sub: &str, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let style = TextStyle::new(17.0)
        .color(Rgba::rgba(255, 255, 255, 220))
        .opacity(alpha)
        .shadow(Shadow::new(0.0, 2.0, 6.0, Rgba::rgb(0, 0, 0)).with_opacity(0.7));
    draw_text(canvas, fonts.bold(), title, 26.0, 36.0, &style);
    let style2 = TextStyle::new(12.0)
        .color(Rgba::rgba(210, 226, 255, 200))
        .opacity(alpha * 0.95)
        .shadow(Shadow::new(0.0, 1.0, 4.0, Rgba::rgb(0, 0, 0)).with_opacity(0.6));
    draw_text(canvas, fonts.regular(), sub, 26.0, 56.0, &style2);
}

impl Composition for CineticDemo {
    fn config(&self) -> CompositionConfig {
        self.config
    }

    fn name(&self) -> &str {
        "cinetic-demo"
    }

    fn render_frame(&self, frame: u32, ctx: &mut RenderContext) {
        let shot = (frame / SHOT).min(SHOTS - 1);
        let local = (frame % SHOT) as f32 / SHOT as f32;
        let plate = shot_frame(shot, local);
        let mut canvas = plate.to_canvas();

        // Caption fades in over the first 0.18 s and leaves by the last 0.22 s.
        let fade_in = interpolate(local, (0.0, 0.18), (0.0, 1.0), Easing::EaseOutCubic);
        let fade_out = interpolate(local, (0.76, 1.0), (1.0, 0.0), Easing::EaseInCubic);
        let alpha = (fade_in * fade_out).clamp(0.0, 1.0);
        let titles = [
            ("01  Resolution cut", "coarse_cut — cut once, then resolve"),
            (
                "02  Advancing matte",
                "Front — an edge ordered by the subject",
            ),
            (
                "03  Open a seam",
                "split — bend and roll, reveal in register",
            ),
            (
                "04  Moving bands",
                "bands — staggered strips with travel blur",
            ),
            (
                "05  Ink transfer",
                "Transfer — ink breaks into points and lands",
            ),
            ("06  Focus", "rack — arrives sharp, moves softest first"),
            ("07  Passing images", "stamp — shutter exposure on the path"),
            (
                "08  Light on contact",
                "spill — light spread in linear light",
            ),
        ];
        let (t, s) = titles[shot as usize];
        let fonts = ctx.fonts().clone();
        caption(&mut canvas, &fonts, t, s, alpha);

        // A thin progress rule along the bottom fades with the caption.
        if alpha > 0.0 {
            let total = (frame as f32 / (SHOT * SHOTS) as f32).clamp(0.0, 1.0);
            canvas.fill_rect(
                26.0,
                H as f32 - 22.0,
                588.0,
                2.0,
                &Fill::solid(Rgba::rgba(255, 255, 255, 70)),
                alpha,
                Transform2D::identity(),
                Blend::Normal,
            );
            canvas.fill_rect(
                26.0,
                H as f32 - 22.0,
                588.0 * total,
                2.0,
                &Fill::solid(Rgba::rgba(255, 255, 255, 220)),
                alpha,
                Transform2D::identity(),
                Blend::Normal,
            );
            let _ = Align::Left;
            let _ = StrokeStyle::new(1.0);
        }

        let dst = ctx.canvas().data_mut();
        dst.copy_from_slice(&canvas.data()[..dst.len()]);
    }
}
