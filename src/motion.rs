//! Timing and layout helpers for motion design.
//!
//! Ported ideas from the Cinetic motion-design skill (MIT, (c) 2026 Leonxlnx,
//! github.com/Leonxlnx/cinetic): beat placement, asymmetric travel curves,
//! discrete word exchange, staggered arrivals, arrival-field reveals and
//! arc-length travel along a drawn edge. Independent Rust re-implementation.

/// Smoothstep on `0..=1` (cinetic's `_ease`/`smooth`: `x*x*(3-2x)`).
#[inline]
pub fn smooth(x: f32) -> f32 {
    let y = x.clamp(0.0, 1.0);
    y * y * (3.0 - 2.0 * y)
}

/// Ease with fast front and long release (cinetic's kinetic `_ease`):
/// continuous velocity at both ends, `1 - (1-x)^4 * (1 + 4x)`.
#[inline]
pub fn sharp_ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(4) * (1.0 + 4.0 * x)
}

/// `travel(t, a, b, power)`: a symmetric S-curve whose peak speed is set by
/// `power`. `power = 1` is linear, larger values leave slower and arrive fast.
pub fn travel(t: f32, a: f32, b: f32, power: f32) -> f32 {
    assert!(b > a, "travel end must follow start");
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let xp = x.powf(power);
    xp / (xp + (1.0 - x).powf(power))
}

/// `arrive(t, a, b)`: fast arrival with long deceleration, `1 - (1-x)^4`.
pub fn arrive(t: f32, a: f32, b: f32) -> f32 {
    assert!(b > a, "arrive end must follow start");
    1.0 - (1.0 - ((t - a) / (b - a)).clamp(0.0, 1.0)).powi(4)
}

/// `settle(t, a, b)`: a soft mechanical landing; unity and zero velocity at
/// the end, with a small damped overshoot before it.
pub fn settle(t: f32, a: f32, b: f32) -> f32 {
    assert!(b > a, "settle end must follow start");
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3) * (5.1 * x).cos()
}

/// Absolute frame index of a musical beat.
///
/// Placing beats from absolute time avoids the drift of summing rounded beat
/// lengths. `fps` and `bpm` must be positive; `offset` is in seconds.
pub fn beat_frame(beat: f32, bpm: f32, fps: f32, offset: f32) -> i64 {
    assert!(bpm > 0.0 && fps > 0.0, "bpm and fps must be positive");
    ((beat * 60.0 / bpm + offset) * fps).round() as i64
}

/// Result of [`exchange`]: the available width, which item is shown, and the
/// entry / exit progress of the swap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exchange {
    pub width: f32,
    pub new: bool,
    pub prepare: f32,
    pub resolve: f32,
}

/// Changes one item without squashing it or overlapping its neighbours.
///
/// `times = (start, contact, finish)` in the same time unit as `t`. The
/// available space grows to fit both states before the cut and releases
/// afterwards. `clearance` adds breathing room at the widest point; `latch`
/// (defaults to `t`) picks old/new at an integer shutter centre.
pub fn exchange(
    t: f32,
    times: (f32, f32, f32),
    old: f32,
    new: f32,
    clearance: f32,
    latch: Option<f32>,
) -> Exchange {
    let (a, b, c) = times;
    let latch = latch.unwrap_or(t);
    assert!(a < b && b < c, "exchange needs start < contact < finish");
    assert!(old >= 0.0 && new >= 0.0 && clearance >= 0.0);
    let peak = old.max(new) + clearance;
    let before = smooth((t - a) / (b - a));
    let after = smooth((t - b) / (c - b));
    let w = old + (peak - old) * before + (new - peak) * after;
    Exchange {
        width: w.max(if latch >= b { new } else { old }),
        new: latch >= b,
        prepare: before,
        resolve: after,
    }
}

/// Independent phases at specified arrival times with a controllable peak speed.
///
/// Each item is `(arrival, duration)`. Phase is zero before `arrival - duration`
/// and one from `arrival` onward; `attack` in `(0,1)` is where peak speed sits.
pub fn sweep(t: f32, items: &[(f32, f32)], attack: f32) -> Vec<f32> {
    assert!(attack > 0.0 && attack < 1.0, "attack must be inside (0,1)");
    items
        .iter()
        .map(|&(stop, length)| {
            assert!(length > 0.0, "sweep durations must be positive");
            let x = (1.0 + (t - stop) / length).clamp(0.0, 1.0);
            if x < attack {
                x * x / attack
            } else {
                1.0 - (1.0 - x).powi(2) / (1.0 - attack)
            }
        })
        .collect()
}

/// Coverage and a temporary leading band for a reveal tied to a subject's own
/// arrival order (`field`: finite values, smaller = earlier).
///
/// `softness` and `band` are in the field's units. At progress 0 and 1 the band
/// is exactly empty.
pub fn ridge(field: &[f32], progress: f32, softness: f32, band: f32) -> (Vec<f32>, Vec<f32>) {
    assert!(
        softness > 0.0 && band >= 0.0,
        "ridge needs positive softness, band >= 0"
    );
    let n = field.len();
    if progress <= 0.0 {
        return (vec![0.0; n], vec![0.0; n]);
    }
    if progress >= 1.0 {
        return (vec![1.0; n], vec![0.0; n]);
    }
    let first = field.iter().cloned().fold(f32::INFINITY, f32::min);
    let last = field.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
    let level = (first - softness) + (last - first + 2.0 * softness + band) * progress;
    let mut fill = vec![0f32; n];
    let mut lead = vec![0f32; n];
    for i in 0..n {
        let u = ((level - field[i]) / softness + 0.5).clamp(0.0, 1.0);
        fill[i] = u * u * (3.0 - 2.0 * u);
        if band > 0.0 {
            let v = ((level - band - field[i]) / softness + 0.5).clamp(0.0, 1.0);
            lead[i] = (fill[i] - v * v * (3.0 - 2.0 * v)).max(0.0);
        }
    }
    (fill, lead)
}

/// Visible bounds and the translation to apply to original ink (see [`row`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub left: f32,
    pub right: f32,
    pub dx: f32,
}

impl Span {
    pub fn center(&self) -> f32 {
        (self.left + self.right) * 0.5
    }
    pub fn width(&self) -> f32 {
        self.right - self.left
    }
}

/// Fits measured runs on one axis around `center`, keeping their baseline.
///
/// `widths` are visible widths (or ink boxes `(left, top, right, bottom)` as
/// `Ink { left, right }`); `gap` is one value per space (length `n - 1`).
/// Returns one [`Span`] per item in visual order.
pub fn row(widths: &[(f32, f32)], center: f32, gap: &[f32]) -> Vec<Span> {
    assert!(!widths.is_empty(), "row needs at least one width");
    assert_eq!(gap.len(), widths.len() - 1, "one gap per adjacent pair");
    for &(a, b) in widths {
        assert!(a <= b, "ink bounds are inverted");
    }
    for &g in gap {
        assert!(g >= 0.0, "gaps must be non-negative");
    }
    let total: f32 = widths.iter().map(|&(a, b)| b - a).sum::<f32>() + gap.iter().sum::<f32>();
    let mut pos = center - total / 2.0;
    let mut out = Vec::with_capacity(widths.len());
    for (i, &(a, b)) in widths.iter().enumerate() {
        let span = Span {
            left: pos,
            right: pos + (b - a),
            dx: pos - a,
        };
        out.push(span);
        pos = span.right + gap.get(i).copied().unwrap_or(0.0);
    }
    out
}

/// Moves by distance along a drawn edge, preserving corners.
#[derive(Clone, Debug)]
pub struct Polyline {
    points: Vec<(f32, f32)>,
    distances: Vec<f32>,
    length: f32,
    closed: bool,
}

impl Polyline {
    /// Builds a path from `points`; `closed` loops back to the first point.
    pub fn new(mut points: Vec<(f32, f32)>, closed: bool) -> Self {
        if closed && points.len() > 1 && points[0] == points[points.len() - 1] {
            points.pop();
        }
        assert!(
            points.len() >= if closed { 3 } else { 2 },
            "an open line needs two points, a closed loop three"
        );
        if closed {
            points.push(points[0]);
        }
        let mut distances = vec![0f32];
        let mut acc = 0f32;
        for pair in points.windows(2) {
            let d = (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
            assert!(d > 1e-8, "remove zero-length edges");
            acc += d;
            distances.push(acc);
        }
        Polyline {
            points,
            distances,
            length: acc,
            closed,
        }
    }

    /// Total path length.
    pub fn length(&self) -> f32 {
        self.length
    }

    /// Point at `distance` along the path. Loops wrap; open paths clamp.
    pub fn at(&self, distance: f32) -> (f32, f32) {
        let s = if self.closed {
            distance.rem_euclid(self.length)
        } else {
            distance.clamp(0.0, self.length)
        };
        let idx = match self
            .distances
            .binary_search_by(|d| d.partial_cmp(&s).unwrap())
        {
            Ok(i) => return self.points[i],
            Err(i) => i.saturating_sub(1),
        };
        let i = idx.min(self.points.len() - 2);
        let d0 = self.distances[i];
        let d1 = self.distances[i + 1];
        let f = if d1 > d0 { (s - d0) / (d1 - d0) } else { 0.0 };
        let a = self.points[i];
        let b = self.points[i + 1];
        (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f)
    }

    /// Position and heading (radians) for an object of `footprint` width whose
    /// centre travels at `distance`. A positive `offset` is to the right when
    /// moving forward in screen space.
    pub fn pose(&self, distance: f32, footprint: f32, offset: f32) -> (f32, f32, f32) {
        assert!(footprint > 0.0, "footprint must be positive");
        let s = if self.closed {
            distance.rem_euclid(self.length)
        } else {
            distance.clamp(0.0, self.length)
        };
        let origin = self.at(s);
        let a = if self.closed {
            (s - footprint / 2.0).rem_euclid(self.length)
        } else {
            (s - footprint / 2.0).max(0.0)
        };
        let b = if self.closed {
            (s + footprint / 2.0).rem_euclid(self.length)
        } else {
            (s + footprint / 2.0).min(self.length)
        };
        let pa = self.at(a);
        let pb = self.at(b);
        let cx = pb.0 - pa.0;
        let cy = pb.1 - pa.1;
        let norm = cx.hypot(cy);
        assert!(norm > 1e-8, "the footprint doubles back on itself");
        (
            origin.0 - offset * cy / norm,
            origin.1 + offset * cx / norm,
            cy.atan2(cx),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_curves_hit_endpoints_and_are_monotonic() {
        for window in [(0.0f32, 1.0f32), (0.3, 1.7)] {
            let a = window.0;
            let b = window.1;
            assert_eq!(travel(a - 1.0, a, b, 2.15), 0.0);
            assert_eq!(travel(b + 1.0, a, b, 2.15), 1.0);
            assert_eq!(arrive(a - 1.0, a, b), 0.0);
            assert_eq!(arrive(b + 1.0, a, b), 1.0);
            let mut prev = 0.0;
            for i in 0..=20 {
                let t = a + (b - a) * i as f32 / 20.0;
                let v = travel(t, a, b, 2.15);
                assert!(v >= prev - 1e-6);
                prev = v;
            }
        }
        let s = settle(0.0, 0.0, 1.0);
        assert!((s - 0.0).abs() < 1e-6);
        let s1 = settle(1.0, 0.0, 1.0);
        assert!((s1 - 1.0).abs() < 1e-6);
        assert_eq!(smooth(-1.0), 0.0);
        assert_eq!(smooth(2.0), 1.0);
        assert_eq!(sharp_ease(0.0), 0.0);
        assert_eq!(sharp_ease(1.0), 1.0);
    }

    #[test]
    fn beat_frame_places_beats_without_drift() {
        // 120 bpm at 60 fps: one beat every 30 frames.
        assert_eq!(beat_frame(0.0, 120.0, 60.0, 0.0), 0);
        assert_eq!(beat_frame(4.0, 120.0, 60.0, 0.0), 120);
        assert_eq!(beat_frame(1.0, 120.0, 60.0, 0.25), 45);
        assert_eq!(beat_frame(1.0, 90.0, 30.0, 0.0), 20);
    }

    #[test]
    fn exchange_reserves_width_and_latches_the_switch() {
        let e0 = exchange(0.0, (0.0, 0.5, 1.0), 100.0, 60.0, 8.0, None);
        assert!(!e0.new);
        assert_eq!(e0.width, 100.0);
        let mid = exchange(0.5, (0.0, 0.5, 1.0), 100.0, 60.0, 8.0, None);
        assert!(mid.new);
        assert!((mid.width - 108.0).abs() < 1e-4, "peak = max + clearance");
        let e1 = exchange(1.0, (0.0, 0.5, 1.0), 100.0, 60.0, 8.0, None);
        assert!(e1.new);
        assert!((e1.width - 60.0).abs() < 1e-4);
        // Shutter latch overrides the switch.
        let latched = exchange(0.5, (0.0, 0.5, 1.0), 100.0, 60.0, 8.0, Some(0.4));
        assert!(!latched.new);
    }

    #[test]
    fn sweep_arrivals_are_staggered_and_bounded() {
        let items = [(1.0, 0.5), (1.4, 0.5), (2.0, 0.4)];
        let at1 = sweep(1.0, &items, 0.5);
        assert_eq!(at1[0], 1.0);
        assert!(at1[1] < 0.9 && at1[2] < 0.2);
        let at0 = sweep(0.0, &items, 0.5);
        assert!(at0.iter().all(|&v| v == 0.0));
        let at2 = sweep(3.0, &items, 0.5);
        assert!(at2.iter().all(|&v| v == 1.0));
        // Symmetric attack peak: speed is continuous at the peak.
        let eps = 1e-3;
        let d = |t: f32| {
            (sweep(t + eps, &items[..1], 0.5)[0] - sweep(t - eps, &items[..1], 0.5)[0])
                / (2.0 * eps)
        };
        let t_peak = 1.0 - 0.5 + 0.5 * 0.5;
        let left = d(t_peak - 0.01);
        let right = d(t_peak + 0.01);
        assert!(
            (left - right).abs() < 0.02,
            "peak speed should be continuous: {left} vs {right}"
        );
    }

    #[test]
    fn ridge_reveals_by_arrival_order_with_a_leading_band() {
        let field: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let (c0, b0) = ridge(&field, 0.0, 4.0, 8.0);
        assert!(c0.iter().all(|&v| v == 0.0) && b0.iter().all(|&v| v == 0.0));
        let (c1, b1) = ridge(&field, 1.0, 4.0, 8.0);
        assert!(c1.iter().all(|&v| v == 1.0) && b1.iter().all(|&v| v == 0.0));
        let (cm, bm) = ridge(&field, 0.5, 4.0, 8.0);
        assert!(cm[10] > cm[90], "smaller field values arrive earlier");
        assert!(
            bm.iter().any(|&v| v > 0.0),
            "leading band should appear mid-reveal"
        );
        assert!(bm.iter().zip(&cm).all(|(&b, &c)| b <= c + 1e-6));
    }

    #[test]
    fn row_centres_runs_with_gaps() {
        let spans = row(&[(0.0, 100.0), (0.0, 50.0)], 200.0, &[20.0]);
        assert!((spans[0].width() - 100.0).abs() < 1e-5);
        assert!((spans[1].width() - 50.0).abs() < 1e-5);
        let left = spans[0].left;
        let right = spans[1].right;
        assert!(((left + right) / 2.0 - 200.0).abs() < 1e-4);
        assert!(((spans[1].left - spans[0].right) - 20.0).abs() < 1e-4);
        let single = row(&[(10.0, 40.0)], 50.0, &[]);
        assert_eq!(single[0].width(), 30.0);
        // Original ink starts at 10; the span starts at 35, so dx = 25.
        assert!(
            (single[0].dx - 25.0).abs() < 1e-5,
            "dx shifts the original ink to the span"
        );
    }

    #[test]
    fn polyline_walks_distance_and_pose() {
        let line = Polyline::new(vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], false);
        assert!((line.length() - 200.0).abs() < 1e-5);
        assert_eq!(line.at(50.0), (50.0, 0.0));
        let (x, y) = line.at(150.0);
        assert!((x - 100.0).abs() < 1e-5 && (y - 50.0).abs() < 1e-5);
        // Clamps outside an open path.
        assert_eq!(line.at(-10.0), (0.0, 0.0));
        assert_eq!(line.at(999.0), (100.0, 100.0));
        let (px, py, ang) = line.pose(50.0, 10.0, 0.0);
        assert!((px - 50.0).abs() < 1e-4 && py.abs() < 1e-4 && ang.abs() < 1e-5);
        let (qx, qy, ang2) = line.pose(150.0, 10.0, 0.0);
        assert!((qx - 100.0).abs() < 1e-4 && (qy - 50.0).abs() < 1e-4);
        assert!((ang2 - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        // A closed loop wraps.
        let loop_path = Polyline::new(
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            true,
        );
        assert!((loop_path.length() - 40.0).abs() < 1e-4);
        let p = loop_path.at(45.0);
        assert!((p.0 - 5.0).abs() < 1e-4 && p.1.abs() < 1e-4);
    }
}
