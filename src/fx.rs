//! Compositing effects for short, art-directed exchanges.
//!
//! An independent Rust re-implementation of the eight effects described in the
//! Cinetic motion-design skill (MIT, (c) 2026 Leonxlnx, github.com/Leonxlnx/cinetic):
//! resolution cut, advancing matte, open a seam, moving bands, ink transfer,
//! focus (rack), passing images (stamp) and light on contact (spill).
//! No Cinetic code is copied; the maths follows the published behaviour.
//!
//! Plates are premultiplied 8-bit RGBA. Progress `t` is clamped: `t <= 0`
//! returns an exact copy of the first plate, `t >= 1` an exact copy of the second.

use std::f32::consts::PI;

use crate::canvas::{Canvas, Rgba};

/// A premultiplied RGBA image used by the compositing effects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plate {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA bytes, row-major.
    pub data: Vec<u8>,
}

impl Plate {
    /// Zero-filled (fully transparent) plate.
    pub fn new(width: u32, height: u32) -> Self {
        assert!(width > 0 && height > 0, "plate dimensions must be non-zero");
        Plate {
            width,
            height,
            data: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Opaque plate filled with `color` (straight RGBA is premultiplied here).
    pub fn filled(width: u32, height: u32, color: Rgba) -> Self {
        let mut p = Plate::new(width, height);
        let a = color.a as f32 / 255.0;
        let pr = (color.r as f32 * a).round().clamp(0.0, 255.0) as u8;
        let pg = (color.g as f32 * a).round().clamp(0.0, 255.0) as u8;
        let pb = (color.b as f32 * a).round().clamp(0.0, 255.0) as u8;
        for px in p.data.chunks_exact_mut(4) {
            px.copy_from_slice(&[pr, pg, pb, color.a]);
        }
        p
    }

    /// Takes a copy of a canvas's premultiplied pixels.
    pub fn from_canvas(canvas: &Canvas) -> Self {
        Plate {
            width: canvas.width(),
            height: canvas.height(),
            data: canvas.data().to_vec(),
        }
    }

    /// Wraps the plate as a canvas that can be drawn and PNG-encoded.
    pub fn to_canvas(&self) -> Canvas {
        let mut c = Canvas::new(self.width, self.height).expect("non-zero plate");
        c.data_mut().copy_from_slice(&self.data);
        c
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let o = ((y as usize) * self.width as usize + x as usize) * 4;
        [
            self.data[o],
            self.data[o + 1],
            self.data[o + 2],
            self.data[o + 3],
        ]
    }
}

/// Which axis an effect works along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// Edge handling for resampling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Border {
    /// Outside the image is transparent black.
    Zero,
    /// Edge pixels are repeated.
    Replicate,
}

// ---------------------------------------------------------------------------
// Deterministic PRNG (SplitMix64) — no OS entropy, no thread state.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x853C_49E6_748F_EA9B)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `[0, 1)`.
    pub fn uniform(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32)
    }
    /// Uniform in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.uniform()
    }
    /// Approximate normal deviate (Box-Muller).
    pub fn normal(&mut self, mean: f32, sigma: f32) -> f32 {
        let u1 = self.uniform().max(1e-7);
        let u2 = self.uniform();
        mean + sigma * (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

#[inline]
fn smooth(x: f32) -> f32 {
    let y = x.clamp(0.0, 1.0);
    y * y * (3.0 - 2.0 * y)
}

#[inline]
fn to_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn same_size(a: &Plate, b: &Plate) {
    assert_eq!(
        (a.width, a.height),
        (b.width, b.height),
        "plates must have the same dimensions"
    );
}

fn transpose(p: &Plate) -> Plate {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut out = Plate::new(p.height, p.width);
    for y in 0..h {
        for x in 0..w {
            let s = (y * w + x) * 4;
            let d = (x * h + y) * 4;
            out.data[d..d + 4].copy_from_slice(&p.data[s..s + 4]);
        }
    }
    out
}

/// Bilinear sample at pixel-centre coordinates (integer = pixel centre).
fn sample_bilinear(p: &Plate, x: f32, y: f32, border: Border) -> [f32; 4] {
    let x0f = x.floor();
    let y0f = y.floor();
    let fx = x - x0f;
    let fy = y - y0f;
    let x0 = x0f as i64;
    let y0 = y0f as i64;
    let get = |ix: i64, iy: i64| -> [f32; 4] {
        let (cx, cy) = match border {
            Border::Replicate => (
                ix.clamp(0, p.width as i64 - 1),
                iy.clamp(0, p.height as i64 - 1),
            ),
            Border::Zero => {
                if ix < 0 || iy < 0 || ix >= p.width as i64 || iy >= p.height as i64 {
                    return [0.0; 4];
                }
                (ix, iy)
            }
        };
        let o = ((cy as usize) * p.width as usize + cx as usize) * 4;
        [
            p.data[o] as f32,
            p.data[o + 1] as f32,
            p.data[o + 2] as f32,
            p.data[o + 3] as f32,
        ]
    };
    let a = get(x0, y0);
    let b = get(x0 + 1, y0);
    let c = get(x0, y0 + 1);
    let d = get(x0 + 1, y0 + 1);
    let mut o = [0f32; 4];
    for i in 0..4 {
        let top = a[i] * (1.0 - fx) + b[i] * fx;
        let bot = c[i] * (1.0 - fx) + d[i] * fx;
        o[i] = top * (1.0 - fy) + bot * fy;
    }
    o
}

fn gauss_kernel(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil().max(1.0) as i32;
    let mut k = Vec::with_capacity((2 * radius + 1) as usize);
    let mut sum = 0.0f32;
    for i in -radius..=radius {
        let v = (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        k.push(v);
        sum += v;
    }
    for v in &mut k {
        *v /= sum;
    }
    k
}

/// Separable Gaussian blur of a scalar field.
pub fn blur_plane(src: &[f32], w: usize, h: usize, sigma: f32, border: Border) -> Vec<f32> {
    if sigma <= 0.0 {
        return src.to_vec();
    }
    let kernel = gauss_kernel(sigma);
    let r = (kernel.len() / 2) as i64;
    let mut tmp = vec![0f32; w * h];
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        for x in 0..w {
            let mut acc = 0.0f32;
            for (k, &kv) in kernel.iter().enumerate() {
                let ix = x as i64 + k as i64 - r;
                let v = match border {
                    Border::Replicate => row[ix.clamp(0, w as i64 - 1) as usize],
                    Border::Zero => {
                        if ix < 0 || ix >= w as i64 {
                            0.0
                        } else {
                            row[ix as usize]
                        }
                    }
                };
                acc += v * kv;
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0f32;
            for (k, &kv) in kernel.iter().enumerate() {
                let iy = y as i64 + k as i64 - r;
                let v = match border {
                    Border::Replicate => tmp[(iy.clamp(0, h as i64 - 1) as usize) * w + x],
                    Border::Zero => {
                        if iy < 0 || iy >= h as i64 {
                            0.0
                        } else {
                            tmp[(iy as usize) * w + x]
                        }
                    }
                };
                acc += v * kv;
            }
            out[y * w + x] = acc;
        }
    }
    out
}

fn blur_plate(p: &Plate, sigma: f32, border: Border) -> Plate {
    if sigma <= 0.0 {
        return p.clone();
    }
    let (w, h) = (p.width as usize, p.height as usize);
    let n = w * h;
    let mut out = Plate::new(p.width, p.height);
    for c in 0..4 {
        let plane: Vec<f32> = (0..n).map(|i| p.data[i * 4 + c] as f32).collect();
        let blurred = blur_plane(&plane, w, h, sigma, border);
        for i in 0..n {
            out.data[i * 4 + c] = to_u8(blurred[i]);
        }
    }
    out
}

fn mix_plates(a: &Plate, b: &Plate, t: f32) -> Plate {
    same_size(a, b);
    let t = t.clamp(0.0, 1.0);
    let mut out = a.clone();
    for (o, (&x, &y)) in out.data.iter_mut().zip(a.data.iter().zip(b.data.iter())) {
        *o = to_u8(x as f32 * (1.0 - t) + y as f32 * t);
    }
    out
}

// ---------------------------------------------------------------------------
// matte, over
// ---------------------------------------------------------------------------

/// Coverage blend: 0 keeps `a`, 1 replaces with `b`.
pub fn matte(a: &Plate, b: &Plate, coverage: &[f32]) -> Plate {
    same_size(a, b);
    assert_eq!(coverage.len(), (a.width * a.height) as usize);
    let mut out = a.clone();
    for (i, (&av, &bv)) in a.data.iter().zip(b.data.iter()).enumerate() {
        let w = coverage[i / 4].clamp(0.0, 1.0);
        out.data[i] = to_u8(av as f32 * (1.0 - w) + bv as f32 * w);
    }
    out
}

/// Places a premultiplied RGBA patch, clipping at integer pixel edges.
pub fn over(base: &Plate, layer: &Plate, xy: (i32, i32)) -> Plate {
    let (w, h) = (base.width as i32, base.height as i32);
    let mut out = base.clone();
    let l = xy.0.max(0);
    let r = (xy.0 + layer.width as i32).min(w);
    let u = xy.1.max(0);
    let d = (xy.1 + layer.height as i32).min(h);
    if l < r && u < d {
        for y in u..d {
            for x in l..r {
                let si = (((y - xy.1) as usize) * layer.width as usize + (x - xy.0) as usize) * 4;
                let di = ((y as usize) * base.width as usize + x as usize) * 4;
                let sa = layer.data[si + 3] as u32;
                for c in 0..4 {
                    let dst = out.data[di + c] as u32;
                    let src = layer.data[si + c] as u32;
                    out.data[di + c] = (src + (dst * (255 - sa) + 127) / 255).min(255) as u8;
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// coarse_cut — resolution cut
// ---------------------------------------------------------------------------

/// Options for [`coarse_cut`].
#[derive(Clone, Debug)]
pub struct CoarseCut {
    /// Coarsest grid pitch in pixels.
    pub cell: u32,
    /// Pixel origin the grid is registered to.
    pub origin: (i32, i32),
    /// Progress in `(0, 1)` at which the plate switches and the grid is coarsest.
    pub peak: f32,
}

impl Default for CoarseCut {
    fn default() -> Self {
        CoarseCut {
            cell: 32,
            origin: (0, 0),
            peak: 0.42,
        }
    }
}

fn blocks(a: &Plate, cell: u32, origin: (i32, i32)) -> Plate {
    if cell <= 1 {
        return a.clone();
    }
    let (w, h) = (a.width as usize, a.height as usize);
    let c = cell as usize;
    // Same Python `%` semantics: non-negative remainder, round-half-to-even.
    let pad_x = ((-(origin.0 as f64)).round() as i64).rem_euclid(cell as i64) as usize;
    let pad_y = ((-(origin.1 as f64)).round() as i64).rem_euclid(cell as i64) as usize;
    let rw = (w + pad_x + c - 1) / c;
    let rh = (h + pad_y + c - 1) / c;
    let mut small = vec![[0f32; 4]; rw * rh];
    for by in 0..rh {
        for bx in 0..rw {
            let mut sum = [0f64; 4];
            for yy in 0..c {
                let py = ((by * c + yy) as i64 - pad_y as i64).clamp(0, h as i64 - 1) as usize;
                for xx in 0..c {
                    let px = ((bx * c + xx) as i64 - pad_x as i64).clamp(0, w as i64 - 1) as usize;
                    let o = (py * w + px) * 4;
                    for ch in 0..4 {
                        sum[ch] += a.data[o + ch] as f64;
                    }
                }
            }
            let n = (c * c) as f64;
            let blk = &mut small[by * rw + bx];
            for ch in 0..4 {
                blk[ch] = (sum[ch] / n) as f32;
            }
        }
    }
    let mut out = Plate::new(a.width, a.height);
    for y in 0..h {
        let by = (y + pad_y) / c;
        for x in 0..w {
            let bx = (x + pad_x) / c;
            let blk = small[by * rw + bx];
            let o = (y * w + x) * 4;
            for ch in 0..4 {
                out.data[o + ch] = to_u8(blk[ch]);
            }
        }
    }
    out
}

/// Removes detail, cuts once at the coarsest grid, then resolves the new plate.
///
/// Grid pitch doubles around a fixed pixel origin; only neighbouring levels of
/// the same plate mix. `t <= 0` / `t >= 1` return exact copies of `a` / `b`.
pub fn coarse_cut(a: &Plate, b: &Plate, t: f32, opt: &CoarseCut) -> Plate {
    same_size(a, b);
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    assert!(
        opt.cell >= 1 && opt.cell <= a.width.max(a.height) && opt.peak > 0.0 && opt.peak < 1.0,
        "coarse_cut needs a valid cell and peak in (0,1)"
    );
    let src = if t < opt.peak { a } else { b };
    let u = if t < opt.peak {
        t / opt.peak
    } else {
        (1.0 - t) / (1.0 - opt.peak)
    };
    let scale = u * (opt.cell as f32).log2();
    let lo = 1u32 << (scale.floor() as u32);
    let hi = opt.cell.min(lo * 2);
    if lo >= hi {
        return blocks(src, lo, opt.origin);
    }
    let mix = smooth((scale - (lo as f32).log2()) / ((hi as f32).log2() - (lo as f32).log2()));
    let bl = blocks(src, lo, opt.origin);
    let bh = blocks(src, hi, opt.origin);
    mix_plates(&bl, &bh, mix)
}

// ---------------------------------------------------------------------------
// Front — advancing matte
// ---------------------------------------------------------------------------

/// Exact squared Euclidean distance transform (Felzenszwalb–Huttenlocher).
fn edt_1d(f: &[f64], d: &mut [f64], v: &mut [isize], z: &mut [f64]) {
    let n = f.len();
    let mut k: isize = 0;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qf = q as f64;
        let s = loop {
            let vk = v[k as usize] as f64;
            let s = ((f[q] + qf * qf) - (f[vk as usize] + vk * vk)) / (2.0 * (qf - vk));
            if s <= z[k as usize] && k > 0 {
                k -= 1;
            } else {
                break s;
            }
        };
        k += 1;
        v[k as usize] = q as isize;
        z[k as usize] = s;
        z[(k + 1) as usize] = f64::INFINITY;
    }
    let mut k: usize = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let vk = v[k] as f64;
        d[q] = (q as f64 - vk) * (q as f64 - vk) + f[v[k] as usize];
    }
}

/// Distance from every pixel to the nearest pixel where `binary == target`.
fn distance_to(binary: &[u8], w: usize, h: usize, target: u8) -> Vec<f32> {
    const INF: f64 = 1e12;
    let n = w * h;
    let mut f = vec![0f64; n.max(w).max(h)];
    let mut tmp = vec![0f64; n.max(w).max(h)];
    let mut d = vec![0f64; n.max(w).max(h)];
    let mut v = vec![0isize; n.max(w).max(h) + 1];
    let mut z = vec![0f64; n.max(w).max(h) + 2];
    // Columns first: f(x,y) = 0 at target pixels else INF, transformed along y.
    for x in 0..w {
        for y in 0..h {
            f[y] = if binary[y * w + x] == target {
                0.0
            } else {
                INF
            };
        }
        edt_1d(&f[..h], &mut d[..h], &mut v, &mut z);
        for y in 0..h {
            tmp[y * w + x] = d[y];
        }
    }
    // Then rows: transform along x.
    for y in 0..h {
        let off = y * w;
        for x in 0..w {
            f[x] = tmp[off + x];
        }
        edt_1d(&f[..w], &mut d[..w], &mut v, &mut z);
        for x in 0..w {
            tmp[off + x] = d[x];
        }
    }
    tmp.iter().map(|&v| (v.max(0.0)).sqrt() as f32).collect()
}

/// A stable advancing edge ordered by a per-pixel field, value, time or tone.
///
/// Build once per shot; evaluate [`Front::at`] or [`Front::cut`] per frame.
#[derive(Clone, Debug)]
pub struct Front {
    width: u32,
    height: u32,
    cell: u32,
    grid_w: u32,
    grid_h: u32,
    order: Vec<f32>,
}

impl Front {
    /// Builds a front from a `width * height` order field (smaller arrives first).
    pub fn new(order: &[f32], width: u32, height: u32, cell: u32, jitter: f32, seed: u64) -> Self {
        assert_eq!(order.len(), (width * height) as usize, "order field size");
        let cell = cell.max(1).min(width.max(height));
        let gw = (width + cell - 1) / cell;
        let gh = (height + cell - 1) / cell;
        let mut v = vec![0f64; (gw * gh) as usize];
        if cell > 1 {
            for by in 0..gh {
                for bx in 0..gw {
                    let x0 = bx * cell;
                    let x1 = (x0 + cell).min(width);
                    let y0 = by * cell;
                    let y1 = (y0 + cell).min(height);
                    let mut sum = 0f64;
                    let mut n = 0f64;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            sum += order[(y * width + x) as usize] as f64;
                            n += 1.0;
                        }
                    }
                    v[(by * gw + bx) as usize] = sum / n;
                }
            }
        } else {
            for (i, z) in order.iter().enumerate() {
                v[i] = *z as f64;
            }
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for &z in &v {
            lo = lo.min(z);
            hi = hi.max(z);
        }
        let span = hi - lo;
        if span > 0.0 {
            for z in &mut v {
                *z = (*z - lo) / span;
            }
        } else {
            for z in &mut v {
                *z = 0.5;
            }
        }
        if jitter != 0.0 {
            let mut rng = Rng::new(seed);
            for z in &mut v {
                *z += rng.range(-jitter, jitter) as f64;
            }
            for z in &mut v {
                *z = (*z + jitter as f64) / (1.0 + 2.0 * jitter as f64);
            }
        }
        Front {
            width,
            height,
            cell,
            grid_w: gw,
            grid_h: gh,
            order: v.into_iter().map(|z| z as f32).collect(),
        }
    }

    /// Builds a front that starts inside a silhouette, crosses its edge and
    /// expands through its holes. Coverage is a `width * height` field in `[0,1]`.
    pub fn from_mask(
        coverage: &[f32],
        width: u32,
        height: u32,
        cell: u32,
        jitter: f32,
        seed: u64,
    ) -> Self {
        let n = (width * height) as usize;
        assert_eq!(coverage.len(), n, "mask size");
        let mut k = vec![0u8; n];
        let mut ink = false;
        let mut bg = false;
        for (i, &c) in coverage.iter().enumerate() {
            if c >= 0.5 {
                k[i] = 1;
                ink = true;
            } else {
                bg = true;
            }
        }
        assert!(ink && bg, "Front::from_mask needs both ink and background");
        // `outer`: distance from outside to the nearest ink pixel; `inner`:
        // distance from inside ink to the nearest background pixel. Inside the
        // silhouette the order is negative, so it arrives first.
        let outer = distance_to(&k, width as usize, height as usize, 1);
        let inner = distance_to(&k, width as usize, height as usize, 0);
        let order: Vec<f32> = (0..n).map(|i| outer[i] - inner[i]).collect();
        Front::new(&order, width, height, cell, jitter, seed)
    }

    /// Returns `(new coverage, moving rim)` as `width * height` fields in `[0,1]`.
    ///
    /// `softness` is the edge width as a fraction of the order range; `width`
    /// is the rim half-width in the same units (0 = no rim).
    pub fn at(&self, t: f32, softness: f32, width: f32) -> (Vec<f32>, Vec<f32>) {
        let (w, h) = (self.width as usize, self.height as usize);
        let n = w * h;
        if t <= 0.0 || t >= 1.0 {
            return (vec![if t >= 1.0 { 1.0 } else { 0.0 }; n], vec![0.0; n]);
        }
        let margin = (softness * 0.5).max(width);
        let gn = (self.grid_w * self.grid_h) as usize;
        let mut cover_g = vec![0f32; gn];
        let mut rim_g = vec![0f32; gn];
        for i in 0..gn {
            let d = (1.0 + 2.0 * margin) * t - margin - self.order[i];
            cover_g[i] = if softness > 0.0 {
                smooth(0.5 + d / softness)
            } else if d >= 0.0 {
                1.0
            } else {
                0.0
            };
            rim_g[i] = if width > 0.0 {
                smooth(1.0 - d.abs() / width)
            } else {
                0.0
            };
        }
        let (cw, ch) = (self.grid_w as usize, self.grid_h as usize);
        let c = self.cell as usize;
        let mut cover = vec![0f32; n];
        let mut rim = vec![0f32; n];
        for y in 0..h {
            let gy = (y / c).min(ch - 1);
            for x in 0..w {
                let gx = (x / c).min(cw - 1);
                cover[y * w + x] = cover_g[gy * cw + gx];
                rim[y * w + x] = rim_g[gy * cw + gx];
            }
        }
        (cover, rim)
    }

    /// Cuts from `a` to `b`; an optional third registered `ink` plate appears
    /// only along the moving rim.
    pub fn cut(
        &self,
        a: &Plate,
        b: &Plate,
        t: f32,
        softness: f32,
        width: f32,
        ink: Option<&Plate>,
    ) -> Plate {
        assert_eq!((a.width, a.height), (self.width, self.height));
        same_size(a, b);
        let (cover, rim) = self.at(t, softness, width);
        let plate = matte(a, b, &cover);
        match ink {
            Some(ink) => {
                assert_eq!((ink.width, ink.height), (self.width, self.height));
                matte(&plate, ink, &rim)
            }
            None => plate,
        }
    }
}

/// Convenience wrapper around [`Front::cut`].
#[allow(clippy::too_many_arguments)]
pub fn front_cut(
    front: &Front,
    a: &Plate,
    b: &Plate,
    t: f32,
    softness: f32,
    width: f32,
    ink: Option<&Plate>,
) -> Plate {
    front.cut(a, b, t, softness, width, ink)
}

// ---------------------------------------------------------------------------
// split — open a seam
// ---------------------------------------------------------------------------

/// Separates an existing seam to expose the next image at native scale.
///
/// `pivot` is a normalised position on `axis`, `bend` bows the leading edge
/// around the middle, `roll` compresses departing material near the moving lip.
pub fn split(a: &Plate, b: &Plate, t: f32, axis: Axis, pivot: f32, bend: f32, roll: f32) -> Plate {
    same_size(a, b);
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    assert!(
        0.0 <= pivot && pivot <= 1.0 && (-1.0..=1.0).contains(&bend) && (0.0..=1.0).contains(&roll),
        "split options out of range"
    );
    let ta;
    let tb;
    let (sa, sb) = match axis {
        Axis::X => (a, b),
        Axis::Y => {
            ta = transpose(a);
            tb = transpose(b);
            (&ta, &tb)
        }
    };
    let w = sa.width as usize;
    let h = sa.height as usize;
    let wf = w as f32;
    let hf = h as f32;
    let reach = (0.16 * wf).max(1.0);
    let mut out = Plate::new(sa.width, sa.height);
    for row in 0..h {
        let v = ((row as f32 + 0.5) * 2.0 / hf) - 1.0;
        let phase = t + bend * t * (1.0 - t) * (1.0 - 2.0 * v * v);
        let opening = smooth(phase);
        let left = wf * pivot * opening;
        let right = wf * (1.0 - pivot) * opening;
        for col in 0..w {
            let x = col as f32 + 0.5;
            let d = x - wf * pivot;
            let gap = if d < 0.0 { left } else { right };
            let dist = d.abs() - gap;
            let local = (1.0 - dist / reach).clamp(0.0, 1.0);
            let shift = gap - gap.min(reach) * (roll * local * 4.0 * t * (1.0 - t));
            let mx = x - 0.5 - if d < 0.0 { -shift } else { shift };
            let old = sample_bilinear(sa, mx, row as f32, Border::Replicate);
            let amount = ((d + 0.5).min(right) - (d - 0.5).max(-left)).clamp(0.0, 1.0);
            let o = (row * w + col) * 4;
            for c in 0..4 {
                let nb = sb.data[o + c] as f32;
                out.data[o + c] = to_u8(old[c] * (1.0 - amount) + nb * amount);
            }
        }
    }
    match axis {
        Axis::X => out,
        Axis::Y => transpose(&out),
    }
}

// ---------------------------------------------------------------------------
// bands — moving bands
// ---------------------------------------------------------------------------

/// Options for [`bands`].
#[derive(Clone, Debug)]
pub struct BandsOpt {
    /// Interior strip boundaries in pixels along the travel axis.
    pub cuts: Vec<u32>,
    /// One phase in `[0,1]` per strip; empty = evenly spread.
    pub order: Vec<f32>,
    /// How much the strips are staggered (0 = together, <1).
    pub lag: f32,
    /// One sign (`+1` / `-1`) per strip; empty = all `+1`.
    pub direction: Vec<i8>,
    /// Axis the strips run along (cuts are perpendicular to it).
    pub axis: Axis,
    /// Maximum line exposure in pixels during rapid travel.
    pub blur: f32,
}

impl Default for BandsOpt {
    fn default() -> Self {
        BandsOpt {
            cuts: Vec::new(),
            order: Vec::new(),
            lag: 0.42,
            direction: Vec::new(),
            axis: Axis::X,
            blur: 0.0,
        }
    }
}

/// Exchanges material along actual row or column boundaries, with per-strip
/// delays, direction and optional horizontal travel blur.
pub fn bands(a: &Plate, b: &Plate, t: f32, opt: &BandsOpt) -> Plate {
    same_size(a, b);
    if t <= 0.0 {
        return a.clone();
    }
    if t >= 1.0 {
        return b.clone();
    }
    assert!(opt.lag >= 0.0 && opt.lag < 1.0, "lag must be in [0,1)");
    let ta;
    let tb;
    let (sa, sb) = match opt.axis {
        Axis::X => (a, b),
        Axis::Y => {
            ta = transpose(a);
            tb = transpose(b);
            (&ta, &tb)
        }
    };
    let w = sa.width as usize;
    let h = sa.height as usize;
    let mut edges: Vec<usize> = Vec::with_capacity(opt.cuts.len() + 2);
    edges.push(0);
    for &c in &opt.cuts {
        let cu = c as usize;
        assert!(cu > 0 && cu < h, "cuts must be interior pixel edges");
        edges.push(cu);
    }
    edges.push(h);
    for pair in edges.windows(2) {
        assert!(pair[1] > pair[0], "cuts must be ordered");
    }
    let n = edges.len() - 1;
    let delays: Vec<f32> = if opt.order.is_empty() {
        (0..n)
            .map(|i| {
                if n > 1 {
                    i as f32 / (n - 1) as f32
                } else {
                    0.0
                }
            })
            .collect()
    } else {
        assert_eq!(opt.order.len(), n, "one delay per strip");
        opt.order.clone()
    };
    for &d in &delays {
        assert!((0.0..=1.0).contains(&d), "delays in [0,1]");
    }
    let signs: Vec<i8> = if opt.direction.is_empty() {
        vec![1; n]
    } else {
        assert_eq!(opt.direction.len(), n, "one sign per strip");
        for &s in &opt.direction {
            assert!(s == 1 || s == -1, "direction must be +1 or -1");
        }
        opt.direction.clone()
    };
    let mut result = sa.clone();
    for i in 0..n {
        let top = edges[i];
        let bottom = edges[i + 1];
        let u = (t - opt.lag * delays[i]) / (1.0 - opt.lag);
        if u <= 0.0 || u >= 1.0 {
            let src = if u >= 1.0 { sb } else { sa };
            let range = top * w * 4..bottom * w * 4;
            result.data[range.clone()].copy_from_slice(&src.data[range]);
            continue;
        }
        let weight = smooth(u);
        let right = signs[i] == 1;
        // Concatenate the pair of strips horizontally: width 2w each row.
        let rw = 2 * w;
        let mut plate = vec![[0f32; 4]; (bottom - top) * rw];
        for (ri, y) in (top..bottom).enumerate() {
            for x in 0..w {
                let oa = (y * w + x) * 4;
                let ob = (y * w + x) * 4;
                let first = if right {
                    &sb.data[ob..ob + 4]
                } else {
                    &sa.data[oa..oa + 4]
                };
                let second = if right {
                    &sa.data[oa..oa + 4]
                } else {
                    &sb.data[ob..ob + 4]
                };
                let d0 = (ri * rw + x) * 4;
                let d1 = (ri * rw + w + x) * 4;
                for c in 0..4 {
                    plate[(d0 + c) / 4][c % 4] = first[c] as f32;
                    plate[(d1 + c) / 4][c % 4] = second[c] as f32;
                }
            }
        }
        let radius = (opt.blur * 2.0 * u * (1.0 - u)).round().max(0.0) as i32;
        if radius > 0 {
            let r = radius as i64;
            let mut blurred = plate.clone();
            let norm = (2 * r + 1) as f32;
            for ri in 0..(bottom - top) {
                let row = &plate[ri * rw..(ri + 1) * rw];
                for x in 0..rw {
                    let mut acc = [0f32; 4];
                    for k in -r..=r {
                        let ix = (x as i64 + k).clamp(0, rw as i64 - 1) as usize;
                        for c in 0..4 {
                            acc[c] += row[ix][c];
                        }
                    }
                    for c in 0..4 {
                        blurred[ri * rw + x][c] = acc[c] / norm;
                    }
                }
            }
            plate = blurred;
        }
        let offset = if right {
            w as f32 * (1.0 - weight)
        } else {
            w as f32 * weight
        };
        let j = offset.floor() as usize;
        let f = offset - j as f32;
        for (ri, y) in (top..bottom).enumerate() {
            for x in 0..w {
                let o = (y * w + x) * 4;
                let p0 = &plate[ri * rw + j + x];
                if f == 0.0 {
                    for c in 0..4 {
                        result.data[o + c] = to_u8(p0[c]);
                    }
                } else {
                    let p1 = &plate[ri * rw + j + x + 1];
                    for c in 0..4 {
                        result.data[o + c] = to_u8(p0[c] * (1.0 - f) + p1[c] * f);
                    }
                }
            }
        }
    }
    match opt.axis {
        Axis::X => result,
        Axis::Y => transpose(&result),
    }
}

// ---------------------------------------------------------------------------
// Transfer — ink transfer
// ---------------------------------------------------------------------------

fn spread_bits(k: u32) -> u32 {
    let mut n = k;
    n = (n | n.wrapping_shl(8)) & 0x00ff_00ff;
    n = (n | n.wrapping_shl(4)) & 0x0f0f_0f0f;
    n = (n | n.wrapping_shl(2)) & 0x3333_3333;
    (n | n.wrapping_shl(1)) & 0x5555_5555
}

fn seeds(mask: &[f32], w: usize, h: usize, count: usize, rng: &mut Rng) -> Vec<(f32, f32)> {
    let mut pts: Vec<(u32, u32)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] > 0.0 {
                pts.push((x as u32, y as u32));
            }
        }
    }
    assert!(!pts.is_empty(), "each ink mask needs visible coverage");
    let mut keyed: Vec<(u32, usize)> = pts
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let kx = spread_bits((x as u64 * 65535 / w as u64) as u32);
            let ky = spread_bits((y as u64 * 65535 / h as u64) as u32);
            (kx | (ky << 1), i)
        })
        .collect();
    keyed.sort_by_key(|&(k, i)| (k, i));
    let order: Vec<usize> = keyed.iter().map(|&(_, i)| i).collect();
    let mut cum = Vec::with_capacity(order.len());
    let mut acc = 0f64;
    for &i in &order {
        let (x, y) = pts[i];
        acc += mask[y as usize * w + x as usize] as f64;
        cum.push(acc);
    }
    let total = acc;
    let mut chosen = Vec::with_capacity(count);
    for k in 0..count {
        let u = (k as f64 + rng.uniform() as f64) * (total / count as f64);
        let idx = cum
            .partition_point(|&c| c < u)
            .min(order.len().saturating_sub(1));
        let (x, y) = pts[order[idx]];
        chosen.push((
            x as f32 + rng.range(-0.45, 0.45),
            y as f32 + rng.range(-0.45, 0.45),
        ));
    }
    chosen
}

/// Breaks actual ink into points and lands them in a second silhouette.
///
/// Both masks share a local coordinate system and use coverage in `[0,1]`.
#[derive(Clone, Debug)]
pub struct Transfer {
    width: u32,
    height: u32,
    count: usize,
    source: Vec<f32>,
    target: Vec<f32>,
    start: Vec<(f32, f32)>,
    stop: Vec<(f32, f32)>,
    arc: Vec<(f32, f32)>,
    delay: Vec<f32>,
    lag: f32,
}

impl Transfer {
    /// Builds a transfer between two coverage masks.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        source: &[f32],
        target: &[f32],
        width: u32,
        height: u32,
        count: usize,
        seed: u64,
        stagger: f32,
        bend: (f32, f32),
        spread: f32,
    ) -> Self {
        let n = (width * height) as usize;
        assert_eq!(source.len(), n);
        assert_eq!(target.len(), n);
        assert!(count >= 1 && (0.0..1.0).contains(&stagger) && spread >= 0.0);
        let (w, h) = (width as usize, height as usize);
        let mut rng = Rng::new(seed);
        let start = seeds(source, w, h, count, &mut rng);
        let stop = seeds(target, w, h, count, &mut rng);
        let mut arc = Vec::with_capacity(count);
        for _ in 0..count {
            arc.push((
                bend.0 + rng.normal(0.0, spread),
                bend.1 + rng.normal(0.0, spread),
            ));
        }
        let xmin = start.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let xmax = start.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let xspan = (xmax - xmin).max(1.0);
        let mut delay = Vec::with_capacity(count);
        for p in &start {
            delay.push(stagger * (0.7 * ((p.0 - xmin) / xspan) + 0.3 * rng.uniform()));
        }
        Transfer {
            width,
            height,
            count,
            source: source.to_vec(),
            target: target.to_vec(),
            start,
            stop,
            arc,
            delay,
            lag: stagger,
        }
    }

    /// Number of points in flight.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Fractional pixel positions of every point at progress `t`.
    pub fn points(&self, t: f32) -> Vec<(f32, f32)> {
        if t <= 0.0 {
            return self.start.clone();
        }
        if t >= 1.0 {
            return self.stop.clone();
        }
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            let u = smooth((t - self.delay[i]) / (1.0 - self.lag));
            let s = self.start[i];
            let e = self.stop[i];
            let a = self.arc[i];
            out.push((
                s.0 + (e.0 - s.0) * u + a.0 * 4.0 * u * (1.0 - u),
                s.1 + (e.1 - s.1) * u + a.1 * 4.0 * u * (1.0 - u),
            ));
        }
        out
    }

    /// Antialiased coverage at progress `t`; exact at both ends, sparse in flight.
    pub fn at(&self, t: f32, sigma: f32, gain: f32) -> Vec<f32> {
        if t <= 0.0 {
            return self.source.clone();
        }
        if t >= 1.0 {
            return self.target.clone();
        }
        let (w, h) = (self.width as usize, self.height as usize);
        let pts = self.points(t);
        let mut plane = vec![0f32; w * h];
        for &(px, py) in &pts {
            let xf = px.floor();
            let yf = py.floor();
            let a = px - xf;
            let b = py - yf;
            let xi = xf as i64;
            let yi = yf as i64;
            let taps = [
                (xi, yi, (1.0 - a) * (1.0 - b)),
                (xi + 1, yi, a * (1.0 - b)),
                (xi, yi + 1, (1.0 - a) * b),
                (xi + 1, yi + 1, a * b),
            ];
            for (ix, iy, wgt) in taps {
                if ix >= 0 && iy >= 0 && ix < w as i64 && iy < h as i64 {
                    plane[iy as usize * w + ix as usize] += wgt;
                }
            }
        }
        let blur = blur_plane(&plane, w, h, sigma, Border::Zero);
        let factor = gain * 2.0 * PI * sigma * sigma;
        let core = if t < 0.5 { &self.source } else { &self.target };
        let p = smooth(t.min(1.0 - t) / 0.19);
        (0..w * h)
            .map(|i| core[i] * (1.0 - p) + (blur[i] * factor).clamp(0.0, 1.0) * p)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// rack — arrive into focus
// ---------------------------------------------------------------------------

/// Options for [`rack`].
#[derive(Clone, Debug)]
pub struct RackOpt {
    /// Total displacement in output pixels.
    pub shift: (f32, f32),
    /// Maximum blur sigma in pixels.
    pub sigma: f32,
    /// Fraction of the travel exposed as motion blur (0..1).
    pub shutter: f32,
    /// True holds edge pixels (`extend`), false clears them (`clear`).
    pub extend: bool,
}

impl Default for RackOpt {
    fn default() -> Self {
        RackOpt {
            shift: (0.0, 14.0),
            sigma: 5.0,
            shutter: 0.45,
            extend: false,
        }
    }
}

/// Arrives into focus, moving fastest while soft. `t = 0` is already visible,
/// `t >= 1` returns the plate unchanged.
pub fn rack(plate: &Plate, t: f32, opt: &RackOpt) -> Plate {
    if t >= 1.0 {
        return plate.clone();
    }
    let r = (1.0 - t.max(0.0)).powi(3);
    let border = if opt.extend {
        Border::Replicate
    } else {
        Border::Zero
    };
    let (dx, dy) = opt.shift;
    let move_len = dx.hypot(dy) * r * opt.shutter;
    let denom = (1.0f32).max(opt.sigma * r);
    let count = (1.0 + (move_len / denom).ceil()).min(17.0) as usize;
    let count = count.max(1);
    let (w, h) = (plate.width as usize, plate.height as usize);
    let mut accum = vec![0f32; w * h * 4];
    for i in 0..count {
        let u = r * (1.0 + opt.shutter * ((i as f32 + 0.5) / count as f32 - 0.5));
        let sx = u * dx;
        let sy = u * dy;
        for y in 0..h {
            for x in 0..w {
                let s = sample_bilinear(plate, x as f32 - sx, y as f32 - sy, border);
                let o = (y * w + x) * 4;
                for c in 0..4 {
                    accum[o + c] += s[c];
                }
            }
        }
    }
    let inv = 1.0 / count as f32;
    for v in &mut accum {
        *v *= inv;
    }
    let sigma = opt.sigma * r;
    if sigma > 0.08 {
        let mut blurred = vec![0f32; w * h * 4];
        for c in 0..4 {
            let plane: Vec<f32> = (0..w * h).map(|i| accum[i * 4 + c]).collect();
            let b = blur_plane(&plane, w, h, sigma, border);
            for i in 0..w * h {
                blurred[i * 4 + c] = b[i];
            }
        }
        accum = blurred;
    }
    let mut out = Plate::new(plate.width, plate.height);
    for (i, v) in accum.iter().enumerate() {
        out.data[i] = to_u8(*v);
    }
    out
}

// ---------------------------------------------------------------------------
// stamp — project an RGBA tile
// ---------------------------------------------------------------------------

/// Options for [`stamp`].
#[derive(Clone, Debug)]
pub struct StampOpt {
    pub scale: f32,
    /// Clockwise rotation in degrees.
    pub angle: f32,
    pub opacity: f32,
    pub sigma: f32,
    /// This frame's velocity in output pixels per frame.
    pub travel: (f32, f32),
    pub shutter: f32,
}

impl Default for StampOpt {
    fn default() -> Self {
        StampOpt {
            scale: 1.0,
            angle: 0.0,
            opacity: 1.0,
            sigma: 0.0,
            travel: (0.0, 0.0),
            shutter: 0.4,
        }
    }
}

/// Projects one premultiplied RGBA tile, including the exposure of its path.
///
/// `center` is the absolute pixel coordinate of the image rectangle's centre.
/// Positive `angle` is clockwise in degrees.
pub fn stamp(base: &Plate, tile: &Plate, center: (f32, f32), opt: &StampOpt) -> Plate {
    if opt.opacity <= 0.0 {
        return base.clone();
    }
    assert!(opt.scale > 0.0, "stamp scale must be positive");
    assert!((0.0..=1.0).contains(&opt.opacity));
    assert!((0.0..=1.0).contains(&opt.shutter));
    let (bw, bh) = (base.width as i32, base.height as i32);
    let tw = tile.width as f32;
    let th = tile.height as f32;
    let (cx, cy) = center;
    let (dx, dy) = opt.travel;
    let sigma = opt.sigma;

    let filtered;
    let tile_ref = if opt.scale < 0.72 {
        let inside = 1.0 / (opt.scale * opt.scale) - 1.0;
        let sig = th.max(tw).min(0.45 * inside.sqrt());
        filtered = blur_plate(tile, sig, Border::Zero);
        &filtered
    } else {
        tile
    };

    // cv.getRotationMatrix2D((cx, cy), -angle, scale)
    let ang = -opt.angle.to_radians();
    let alpha = opt.scale * ang.cos();
    let beta = opt.scale * ang.sin();
    let rcx = (tw - 1.0) / 2.0;
    let rcy = (th - 1.0) / 2.0;
    let mut tx = (1.0 - alpha) * rcx - beta * rcy;
    let mut ty = beta * rcx + (1.0 - alpha) * rcy;
    let mut rx = alpha.abs() * tw / 2.0 + beta.abs() * th / 2.0;
    let mut ry = beta.abs() * tw / 2.0 + alpha.abs() * th / 2.0;
    let pad = (3.0 * sigma + opt.scale + 2.0).ceil();
    rx += pad + 0.5 * dx.abs() * opt.shutter;
    ry += pad + 0.5 * dy.abs() * opt.shutter;
    if cx + rx < 0.0 || cy + ry < 0.0 || cx - rx > bw as f32 || cy - ry > bh as f32 {
        return base.clone();
    }
    let x0 = (-pad).max((cx - rx).floor()) as i32;
    let y0 = (-pad).max((cy - ry).floor()) as i32;
    let x1 = (bw as f32 + pad).min((cx + rx).ceil()) as i32;
    let y1 = (bh as f32 + pad).min((cy + ry).ceil()) as i32;
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0 || height <= 0 {
        return base.clone();
    }
    tx += cx - x0 as f32 - tw / 2.0;
    ty += cy - y0 as f32 - th / 2.0;
    let length = dx.hypot(dy) * opt.shutter;
    let denom = (1.0f32).max(sigma);
    let count = (1.0 + (length / denom).ceil()).min(23.0) as usize;
    let count = count.max(1);
    let det = alpha * alpha + beta * beta;
    let mut dest = vec![0f32; (width as usize) * (height as usize) * 4];
    for i in 0..count {
        let u = opt.shutter * ((i as f32 + 0.5) / count as f32 - 0.5);
        let stx = tx + u * dx;
        let sty = ty + u * dy;
        for y in 0..height {
            for x in 0..width {
                let px = x as f32 - stx;
                let py = y as f32 - sty;
                // Inverse of [[alpha, beta], [-beta, alpha]].
                let sx = (alpha * px - beta * py) / det;
                let sy = (beta * px + alpha * py) / det;
                let s = sample_bilinear(tile_ref, sx, sy, Border::Zero);
                let o = ((y * width + x) * 4) as usize;
                for c in 0..4 {
                    dest[o + c] += s[c];
                }
            }
        }
    }
    let wu = width as usize;
    let hu = height as usize;
    if sigma > 0.08 {
        let mut blurred = vec![0f32; wu * hu * 4];
        for c in 0..4 {
            let plane: Vec<f32> = (0..wu * hu).map(|i| dest[i * 4 + c]).collect();
            let b = blur_plane(&plane, wu, hu, sigma, Border::Zero);
            for i in 0..wu * hu {
                blurred[i * 4 + c] = b[i];
            }
        }
        dest = blurred;
    }
    let mut layer = Plate::new(width as u32, height as u32);
    let gain = opt.opacity / count as f32;
    for (i, &v) in dest.iter().enumerate() {
        layer.data[i] = to_u8(v * gain);
    }
    over(base, &layer, (x0, y0))
}

// ---------------------------------------------------------------------------
// spill — light on contact
// ---------------------------------------------------------------------------

/// Short scatter from a moving matte. Opaque sRGB plates only; add titles later.
///
/// `emitter` is a `width * height` coverage field in `[0,1]`; light spreads in
/// linear light across three Gaussian lobes.
pub fn spill(rgb: &Plate, emitter: &[f32], color: (u8, u8, u8), radius: f32, gain: f32) -> Plate {
    let (w, h) = (rgb.width as usize, rgb.height as usize);
    assert_eq!(emitter.len(), w * h);
    assert!(
        radius > 0.0 && radius <= rgb.width.max(rgb.height) as f32 && gain >= 0.0,
        "spill radius/gain out of range"
    );
    if gain == 0.0 || !emitter.iter().any(|&m| m > 0.0) {
        return rgb.clone();
    }
    let l1 = blur_plane(emitter, w, h, radius * 0.12, Border::Zero);
    let l2 = blur_plane(emitter, w, h, radius * 0.38, Border::Zero);
    let l3 = blur_plane(emitter, w, h, radius, Border::Zero);
    let mut light = vec![0f32; w * h];
    for i in 0..w * h {
        light[i] = 0.40 * l1[i] + 0.36 * l2[i] + 0.24 * l3[i];
    }
    let mut linear = [0f32; 256];
    for (i, v) in linear.iter_mut().enumerate() {
        let u = i as f32 / 255.0;
        *v = if u <= 0.04045 {
            u / 12.92
        } else {
            ((u + 0.055) / 1.055).powf(2.4)
        };
    }
    let tint = [
        linear[color.0 as usize],
        linear[color.1 as usize],
        linear[color.2 as usize],
    ];
    let mut out = rgb.clone();
    for i in 0..w * h {
        let li = light[i];
        for c in 0..3 {
            let tc = tint[c];
            if tc == 0.0 {
                continue;
            }
            let base = linear[rgb.data[i * 4 + c] as usize];
            let level = base + (1.0 - base) * (-(gain * tc * li)).exp_m1() * -1.0;
            let encoded = if level <= 0.0031308 {
                12.92 * level
            } else {
                1.055 * level.powf(1.0 / 2.4) - 0.055
            };
            out.data[i * 4 + c] = to_u8(encoded * 255.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp_plate(w: u32, h: u32, seed: u8) -> Plate {
        let mut p = Plate::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                p.data[o] = ((x * 255 / w.max(1)) as u8).wrapping_add(seed);
                p.data[o + 1] = (y * 255 / h.max(1)) as u8;
                p.data[o + 2] = ((x + y) % 256) as u8;
                p.data[o + 3] = 255;
            }
        }
        p
    }

    fn circle_mask(w: u32, h: u32, cx: f32, cy: f32, r: f32) -> Vec<f32> {
        let mut m = vec![0f32; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                m[(y * w + x) as usize] = (r - d + 0.5).clamp(0.0, 1.0);
            }
        }
        m
    }

    #[test]
    fn matte_and_coarse_cut_endpoints_are_exact() {
        let a = ramp_plate(32, 24, 0);
        let b = ramp_plate(32, 24, 90);
        let cov = vec![0.5; 32 * 24];
        assert_eq!(matte(&a, &a, &cov), a);
        let opt = CoarseCut {
            cell: 8,
            origin: (3, 5),
            peak: 0.42,
        };
        assert_eq!(coarse_cut(&a, &b, 0.0, &opt), a);
        assert_eq!(coarse_cut(&a, &b, 1.0, &opt), b);
        let mid = coarse_cut(&a, &b, 0.4, &opt);
        assert_ne!(mid, a);
        assert_ne!(mid, b);
    }

    #[test]
    fn coarse_cut_gets_blockier_toward_the_peak() {
        let a = ramp_plate(64, 64, 0);
        let b = ramp_plate(64, 64, 90);
        let opt = CoarseCut {
            cell: 16,
            origin: (0, 0),
            peak: 0.42,
        };
        // Number of distinct colours within one plate is a proxy for detail.
        let distinct = |p: &Plate| {
            let mut s = std::collections::BTreeSet::new();
            for px in p.data.chunks_exact(4) {
                s.insert([px[0], px[1], px[2]]);
            }
            s.len()
        };
        let start = distinct(&coarse_cut(&a, &b, 0.001, &opt));
        let near = distinct(&coarse_cut(&a, &b, 0.40, &opt));
        assert!(
            near < start,
            "coarse cut should reduce detail: {near} vs {start}"
        );
    }

    #[test]
    fn front_advances_from_inside_out_and_has_rim() {
        let w = 48;
        let h = 48;
        let mask = circle_mask(w, h, 24.0, 24.0, 12.0);
        let front = Front::from_mask(&mask, w, h, 2, 0.0, 7);
        let (c0, _) = front.at(0.0, 0.02, 0.05);
        let (c1, _) = front.at(1.0, 0.02, 0.05);
        assert!(c0.iter().all(|&v| v == 0.0));
        assert!(c1.iter().all(|&v| v == 1.0));
        let (cm, rm) = front.at(0.5, 0.02, 0.05);
        let inside = cm[24 * w as usize + 24];
        let corner = cm[0];
        assert!(inside > corner, "edge should start inside the silhouette");
        assert!(
            rm.iter().any(|&v| v > 0.0),
            "moving rim should be visible mid-run"
        );
        // Deterministic build.
        let f2 = Front::from_mask(&mask, w, h, 2, 0.0, 7);
        let (cm2, rm2) = f2.at(0.5, 0.02, 0.05);
        assert_eq!(cm, cm2);
        assert_eq!(rm, rm2);
    }

    #[test]
    fn front_cut_with_ink_reaches_b_and_uses_ink_on_rim() {
        let a = Plate::filled(32, 32, Rgba::rgb(0, 0, 0));
        let b = Plate::filled(32, 32, Rgba::rgb(0, 0, 255));
        let ink = Plate::filled(32, 32, Rgba::rgb(255, 0, 0));
        let order: Vec<f32> = (0..32 * 32).map(|i| (i % 32) as f32).collect();
        let front = Front::new(&order, 32, 32, 1, 0.0, 1);
        assert_eq!(front.cut(&a, &b, 0.0, 0.02, 0.05, Some(&ink)), a);
        assert_eq!(front.cut(&a, &b, 1.0, 0.02, 0.05, Some(&ink)), b);
        let mid = front.cut(&a, &b, 0.5, 0.02, 0.05, Some(&ink));
        let has_red = mid.data.chunks_exact(4).any(|p| p[0] > 100);
        assert!(has_red, "ink should appear on the moving edge");
    }

    #[test]
    fn split_bands_and_transfer_endpoints_and_determinism() {
        let a = ramp_plate(40, 30, 10);
        let b = ramp_plate(40, 30, 120);
        assert_eq!(split(&a, &b, 0.0, Axis::X, 0.5, 0.3, 0.4), a);
        assert_eq!(split(&a, &b, 1.0, Axis::X, 0.5, 0.3, 0.4), b);
        assert_eq!(
            split(&a, &b, 0.5, Axis::X, 0.5, 0.3, 0.4),
            split(&a, &b, 0.5, Axis::X, 0.5, 0.3, 0.4)
        );
        assert_eq!(
            split(&a, &b, 0.5, Axis::Y, 0.5, 0.3, 0.4),
            split(&a, &b, 0.5, Axis::Y, 0.5, 0.3, 0.4)
        );

        let opt = BandsOpt {
            cuts: vec![10, 20],
            order: vec![0.0, 0.5, 1.0],
            lag: 0.4,
            direction: vec![1, -1, 1],
            axis: Axis::X,
            blur: 2.0,
        };
        assert_eq!(bands(&a, &b, 0.0, &opt), a);
        assert_eq!(bands(&a, &b, 1.0, &opt), b);
        assert_eq!(bands(&a, &b, 0.5, &opt), bands(&a, &b, 0.5, &opt));

        let src = circle_mask(40, 30, 14.0, 15.0, 8.0);
        let dst = circle_mask(40, 30, 28.0, 15.0, 5.0);
        let tr = Transfer::new(&src, &dst, 40, 30, 400, 3, 0.2, (4.0, -6.0), 1.0);
        assert_eq!(tr.at(0.0, 1.0, 1.25), src);
        assert_eq!(tr.at(1.0, 1.0, 1.25), dst);
        let mid = tr.at(0.5, 1.0, 1.25);
        assert!(mid.iter().any(|&v| v > 0.0));
        let mid2 =
            Transfer::new(&src, &dst, 40, 30, 400, 3, 0.2, (4.0, -6.0), 1.0).at(0.5, 1.0, 1.25);
        assert_eq!(mid, mid2);
    }

    #[test]
    fn rack_stamp_and_spill_behave() {
        let base = Plate::filled(64, 48, Rgba::rgb(20, 20, 30));
        let tile = Plate::filled(10, 10, Rgba::rgb(250, 200, 60));
        let r0 = rack(
            &tile,
            0.0,
            &RackOpt {
                shift: (6.0, 0.0),
                sigma: 2.0,
                shutter: 0.5,
                extend: false,
            },
        );
        let r1 = rack(
            &tile,
            1.0,
            &RackOpt {
                shift: (6.0, 0.0),
                sigma: 2.0,
                shutter: 0.5,
                extend: false,
            },
        );
        assert_eq!(r1, tile);
        assert_ne!(r0, tile, "t=0 should expose the shift/blur");

        let s0 = stamp(&base, &tile, (32.0, 24.0), &StampOpt::default());
        assert_ne!(s0, base);
        let stamped = s0.pixel(32, 24);
        assert!(stamped[0] > 200 && stamped[1] > 150);
        let moved = stamp(&base, &tile, (60.0, 24.0), &StampOpt::default());
        assert_ne!(
            moved.pixel(32, 24),
            stamped,
            "stamp should follow its center"
        );
        let zero = stamp(
            &base,
            &tile,
            (32.0, 24.0),
            &StampOpt {
                opacity: 0.0,
                ..Default::default()
            },
        );
        assert_eq!(zero, base);

        let mut emitter = vec![0f32; 64 * 48];
        for y in 18..30 {
            for x in 26..38 {
                emitter[y * 64 + x] = 1.0;
            }
        }
        let lit = spill(&base, &emitter, (76, 182, 255), 12.0, 2.0);
        assert!(
            lit.pixel(32, 24)[2] > base.pixel(32, 24)[2],
            "spill should add blue light"
        );
        assert!(lit.pixel(32, 24)[0] > base.pixel(32, 24)[0]);
        let off = spill(&base, &emitter, (76, 182, 255), 12.0, 0.0);
        assert_eq!(off, base);
    }
}
