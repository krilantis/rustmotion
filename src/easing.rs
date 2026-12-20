//! Interpolation, easing curves and RGBA colour blending.
//!
//! Every curve here is a pure function of the normalised input `t` (clamped to
//! `0.0..=1.0`), which is what makes Rustmotion frames bit-for-bit reproducible.

/// A timing curve used to remap a normalised `0..1` progress value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    EaseInQuad,
    EaseOutQuad,
    EaseInOutQuad,
    EaseInCubic,
    EaseOutCubic,
    EaseInOutCubic,
    EaseInQuart,
    EaseOutQuart,
    EaseInOutQuart,
    EaseOutExpo,
    EaseOutBack,
    /// A cubic Bézier curve with the canonical `(x1, y1, x2, y2)` definition,
    /// endpoints pinned at `(0, 0)` and `(1, 1)`.
    CubicBezier(f32, f32, f32, f32),
}

impl Easing {
    /// Remaps an already normalised `t` (expected in `0.0..=1.0`).
    ///
    /// Values outside the unit interval are clamped, so callers can pass raw
    /// progress without worrying about overshoot.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::EaseInQuad => t * t,
            Easing::EaseOutQuad => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOutQuad => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(2) / 2.0
                }
            }
            Easing::EaseInCubic => t * t * t,
            Easing::EaseOutCubic => 1.0 - (1.0 - t).powi(3),
            Easing::EaseInOutCubic => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Easing::EaseInQuart => t * t * t * t,
            Easing::EaseOutQuart => 1.0 - (1.0 - t).powi(4),
            Easing::EaseInOutQuart => {
                if t < 0.5 {
                    8.0 * t * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(4) / 2.0
                }
            }
            Easing::EaseOutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f32.powf(-10.0 * t)
                }
            }
            Easing::EaseOutBack => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                let u = t - 1.0;
                1.0 + C3 * u * u * u + C1 * u * u
            }
            Easing::CubicBezier(x1, y1, x2, y2) => cubic_bezier(t, x1, y1, x2, y2),
        }
    }

    /// Convenience constructor for the CSS `ease` curve.
    pub const fn ease() -> Self {
        Easing::CubicBezier(0.25, 0.1, 0.25, 1.0)
    }

    /// Convenience constructor for the CSS `ease-in-out` curve.
    pub const fn ease_in_out() -> Self {
        Easing::CubicBezier(0.42, 0.0, 0.58, 1.0)
    }
}

impl Default for Easing {
    fn default() -> Self {
        Easing::Linear
    }
}

/// Evaluates a cubic Bézier timing curve `(x1, y1, x2, y2)` at `x = t`.
///
/// The x-axis mapping is monotonic after clamping the control points into
/// `0..=1`, so a deterministic bisection is sufficient (and exactly repeatable).
pub fn cubic_bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);

    let sample_x = |u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * x1 + 3.0 * v * u * u * x2 + u * u * u
    };
    let sample_y = |u: f32| {
        let v = 1.0 - u;
        3.0 * v * v * u * y1 + 3.0 * v * u * u * y2 + u * u * u
    };

    // Bisect for the parameter `u` whose curve x equals t. 32 iterations gives
    // far more precision than f32 can represent.
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..32 {
        let mid = (lo + hi) * 0.5;
        if sample_x(mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    sample_y((lo + hi) * 0.5)
}

/// Interpolates `frame` from `in_range` into `out_range`, clamping the input to
/// `in_range` before applying `easing`.
///
/// A degenerate input range (`in_range.0 == in_range.1`) snaps to the start of
/// the output range, which keeps callers from producing NaN progress.
pub fn interpolate(
    frame: f32,
    in_range: (f32, f32),
    out_range: (f32, f32),
    easing: Easing,
) -> f32 {
    let (a, b) = in_range;
    if (b - a).abs() < f32::EPSILON {
        return out_range.0;
    }
    let progress = ((frame - a) / (b - a)).clamp(0.0, 1.0);
    let eased = easing.apply(progress);
    out_range.0 + (out_range.1 - out_range.0) * eased
}

/// Interpolates between two RGBA colours (`0..=255` components) with easing.
///
/// The alpha channel is blended linearly alongside the colour channels so
/// fades and colour shifts stay in step.
pub fn interpolate_color(
    frame: f32,
    in_range: (f32, f32),
    out_range: ([u8; 4], [u8; 4]),
    easing: Easing,
) -> [u8; 4] {
    let (a, b) = in_range;
    if (b - a).abs() < f32::EPSILON {
        return out_range.0;
    }
    let progress = ((frame - a) / (b - a)).clamp(0.0, 1.0);
    let eased = easing.apply(progress);
    let mut out = [0u8; 4];
    for i in 0..4 {
        let from = out_range.0[i] as f32;
        let to = out_range.1[i] as f32;
        out[i] = (from + (to - from) * eased).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Interpolates two floating point RGBA colours (`0.0..=1.0` per channel).
pub fn interpolate_color_f32(
    frame: f32,
    in_range: (f32, f32),
    out_range: ([f32; 4], [f32; 4]),
    easing: Easing,
) -> [f32; 4] {
    let (a, b) = in_range;
    if (b - a).abs() < f32::EPSILON {
        return out_range.0;
    }
    let progress = ((frame - a) / (b - a)).clamp(0.0, 1.0);
    let eased = easing.apply(progress);
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        out[i] = out_range.0[i] + (out_range.1[i] - out_range.0[i]) * eased;
    }
    out
}

/// Clamps `v` into the unit interval.
pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Linearly remaps `v` from one range to another without clamping the result.
pub fn map_range(v: f32, in_range: (f32, f32), out_range: (f32, f32)) -> f32 {
    let (a, b) = in_range;
    if (b - a).abs() < f32::EPSILON {
        return out_range.0;
    }
    out_range.0 + (out_range.1 - out_range.0) * ((v - a) / (b - a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn easing_bounds_hold_for_every_curve() {
        let curves = [
            Easing::Linear,
            Easing::EaseInQuad,
            Easing::EaseOutQuad,
            Easing::EaseInOutQuad,
            Easing::EaseInCubic,
            Easing::EaseOutCubic,
            Easing::EaseInOutCubic,
            Easing::EaseInQuart,
            Easing::EaseOutQuart,
            Easing::EaseInOutQuart,
            Easing::EaseOutExpo,
            Easing::EaseOutBack,
            Easing::CubicBezier(0.25, 0.1, 0.25, 1.0),
        ];
        for curve in curves {
            assert!(approx(curve.apply(0.0), 0.0, 1e-6), "{curve:?} at 0");
            assert!(approx(curve.apply(1.0), 1.0, 1e-5), "{curve:?} at 1");
            let mut prev = curve.apply(0.0);
            for i in 1..=100 {
                let v = curve.apply(i as f32 / 100.0);
                assert!(v.is_finite(), "{curve:?} not finite at {i}");
                // Out-back intentionally overshoots above 1.0 mid-curve.
                assert!(v >= -0.2 && v <= 1.2, "{curve:?} out of range at {i}: {v}");
                if !matches!(curve, Easing::EaseOutBack) {
                    assert!(v + 1e-5 >= prev, "{curve:?} not monotonic at {i}");
                }
                prev = v;
            }
        }
    }

    #[test]
    fn easing_known_values() {
        assert!(approx(Easing::Linear.apply(0.25), 0.25, 1e-6));
        assert!(approx(Easing::EaseInQuad.apply(0.5), 0.25, 1e-6));
        assert!(approx(Easing::EaseOutQuad.apply(0.5), 0.75, 1e-6));
        assert!(approx(Easing::EaseInOutQuad.apply(0.5), 0.5, 1e-6));
        assert!(approx(Easing::EaseInCubic.apply(0.5), 0.125, 1e-6));
        assert!(approx(Easing::EaseOutCubic.apply(0.5), 0.875, 1e-6));
        assert!(approx(Easing::EaseInOutCubic.apply(0.5), 0.5, 1e-6));
        assert!(approx(Easing::EaseOutExpo.apply(0.0), 0.0, 1e-6));
        assert!(approx(Easing::EaseOutExpo.apply(1.0), 1.0, 1e-6));
        assert!(Easing::EaseOutExpo.apply(0.5) > 0.9);
        // EaseOutBack overshoots 1.0 before settling.
        let peak = (0..=100)
            .map(|i| Easing::EaseOutBack.apply(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.05, "expected overshoot, got {peak}");
        assert!(approx(Easing::EaseOutBack.apply(1.0), 1.0, 1e-5));
    }

    #[test]
    fn easing_clamps_out_of_range_input() {
        for curve in [Easing::Linear, Easing::EaseOutCubic, Easing::EaseInQuad] {
            assert!(approx(curve.apply(-3.0), 0.0, 1e-6));
            assert!(approx(curve.apply(4.0), 1.0, 1e-6));
        }
    }

    #[test]
    fn cubic_bezier_matches_reference_samples() {
        // Reference values produced by an independent bisection solver.
        let ease = Easing::CubicBezier(0.25, 0.1, 0.25, 1.0);
        let samples = [
            (0.1, 0.094796),
            (0.25, 0.408511),
            (0.5, 0.802403),
            (0.75, 0.960459),
            (0.9, 0.994316),
        ];
        for (t, expected) in samples {
            let got = ease.apply(t);
            assert!(approx(got, expected, 2e-4), "ease({t}) = {got}, want {expected}");
        }

        let ease_in_out = Easing::CubicBezier(0.42, 0.0, 0.58, 1.0);
        for (t, expected) in [(0.1, 0.019722), (0.25, 0.129162), (0.5, 0.5), (0.9, 0.980278)] {
            let got = ease_in_out.apply(t);
            assert!(approx(got, expected, 2e-4), "ease_in_out({t}) = {got}, want {expected}");
        }
    }

    #[test]
    fn cubic_bezier_identity_is_linear() {
        for i in 0..=20 {
            let t = i as f32 / 20.0;
            let got = cubic_bezier(t, 0.0, 0.0, 1.0, 1.0);
            assert!(approx(got, t, 1e-4), "linear bezier({t}) = {got}");
        }
    }

    #[test]
    fn interpolate_clamps_and_maps() {
        assert!(approx(
            interpolate(0.0, (0.0, 100.0), (10.0, 20.0), Easing::Linear),
            10.0,
            1e-6
        ));
        assert!(approx(
            interpolate(50.0, (0.0, 100.0), (10.0, 20.0), Easing::Linear),
            15.0,
            1e-6
        ));
        assert!(approx(
            interpolate(100.0, (0.0, 100.0), (10.0, 20.0), Easing::Linear),
            20.0,
            1e-6
        ));
        // Out-of-range frames clamp to the ends of the output range.
        assert!(approx(
            interpolate(-500.0, (0.0, 100.0), (10.0, 20.0), Easing::Linear),
            10.0,
            1e-6
        ));
        assert!(approx(
            interpolate(500.0, (0.0, 100.0), (10.0, 20.0), Easing::Linear),
            20.0,
            1e-6
        ));
        // Descending output ranges work too.
        assert!(approx(
            interpolate(25.0, (0.0, 100.0), (1.0, 0.0), Easing::Linear),
            0.75,
            1e-6
        ));
        // Degenerate input range snaps, never NaN.
        let degenerate = interpolate(42.0, (5.0, 5.0), (1.0, 2.0), Easing::Linear);
        assert!(approx(degenerate, 1.0, 1e-6));
        // Eased interpolation sits between the endpoints.
        let eased = interpolate(50.0, (0.0, 100.0), (0.0, 1.0), Easing::EaseOutCubic);
        assert!(approx(eased, 0.875, 1e-6));
    }

    #[test]
    fn interpolate_color_blends_channels() {
        let start = [0, 0, 0, 255];
        let end = [255, 128, 64, 0];
        let mid = interpolate_color(5.0, (0.0, 10.0), (start, end), Easing::Linear);
        assert_eq!(mid[0], 128);
        assert_eq!(mid[1], 64);
        assert_eq!(mid[2], 32);
        assert_eq!(mid[3], 128);

        let clamped_low = interpolate_color(-10.0, (0.0, 10.0), (start, end), Easing::Linear);
        assert_eq!(clamped_low, start);
        let clamped_high = interpolate_color(99.0, (0.0, 10.0), (start, end), Easing::Linear);
        assert_eq!(clamped_high, end);

        let eased = interpolate_color(5.0, (0.0, 10.0), (start, end), Easing::EaseInQuad);
        assert_eq!(eased[0], 64);
        assert_eq!(eased[3], 191);
    }

    #[test]
    fn map_range_is_unclamped() {
        assert!(approx(map_range(1.5, (0.0, 1.0), (0.0, 10.0)), 15.0, 1e-6));
        assert!(approx(map_range(-0.5, (0.0, 1.0), (0.0, 10.0)), -5.0, 1e-6));
        assert_eq!(clamp01(2.0), 1.0);
    }
}
