//! The "AI Conglomerate" intro bumper.
//!
//! 1280x720 at 30 fps for 180 frames (6.0 s). The timeline is split into four
//! overlapping phases:
//!
//! * 0.0s - 1.5s  converging hexagonal emblem with orbiting nodes
//! * 1.0s - 3.2s  emblem rises, accent line sweeps, title + subtitle reveal
//! * 3.2s - 5.0s  ambient shimmer and breathing glow
//! * 5.0s - 6.0s  coordinated outro fade to a clean dark frame
//!
//! In `--transparent` plate mode the backdrop, grid and glow are omitted and
//! only the emblem, accent line and typography are drawn, producing a clean
//! RGBA overlay for H3 compositing.

use crate::canvas::{
    Blend, Canvas, Fill, Rgba, Stop, StrokeStyle, Transform2D,
};
use crate::easing::{clamp01, interpolate, Easing};
use crate::text::{draw_text_centered_in, FontSet, Shadow, TextStyle};
use crate::timeline::{Composition, CompositionConfig, RenderContext};

/// Palette for the bumper. Kept in one place so the whole look is tunable.
mod palette {
    use crate::canvas::Rgba;

    pub const NIGHT_DEEP: Rgba = Rgba::rgb(3, 5, 13);
    pub const NIGHT_MID: Rgba = Rgba::rgb(9, 14, 34);
    pub const NIGHT_SOFT: Rgba = Rgba::rgb(14, 22, 48);

    pub const CYAN: Rgba = Rgba::rgb(72, 226, 255);
    pub const ELECTRIC_BLUE: Rgba = Rgba::rgb(58, 122, 255);
    pub const VIOLET: Rgba = Rgba::rgb(142, 98, 255);
    pub const AMBER: Rgba = Rgba::rgb(255, 176, 84);

    pub const TITLE_TOP: Rgba = Rgba::rgb(246, 251, 255);
    pub const TITLE_BOTTOM: Rgba = Rgba::rgb(186, 222, 255);
    pub const SUBTITLE: Rgba = Rgba::rgb(126, 168, 214);
}

/// Timing of the four phases, in seconds.
///
/// Phase 1 (emblem convergence) runs `0.0 - 1.5`, phase 2 (title reveal)
/// `1.0 - 3.2`, phase 3 (ambient shimmer) `3.2 - 5.0` and phase 4 (outro fade)
/// `5.0 - 6.0`.
const PHASE_REVEAL_START: f32 = 1.0;
const OUTRO_START: f32 = 5.0;
const OUTRO_END: f32 = 5.95;

/// Documentation anchors for the phase boundaries (used by tests and docs).
pub const PHASE_BOUNDS: [(f32, f32); 4] = [
    (0.0, 1.5),
    (1.0, 3.2),
    (3.2, 5.0),
    (5.0, 6.0),
];

/// Emblem geometry.
const EMBLEM_RADIUS: f32 = 86.0;
const HEX_RADIUS: f32 = 96.0;
const NODE_COUNT: usize = 6;

/// The demo composition.
#[derive(Clone, Debug)]
pub struct AiConglomerate {
    config: CompositionConfig,
}

impl Default for AiConglomerate {
    fn default() -> Self {
        Self::new()
    }
}

impl AiConglomerate {
    /// 1280x720, 30 fps, 180 frames (6.0 s).
    pub fn new() -> Self {
        AiConglomerate {
            config: CompositionConfig::new(1280, 720, 30, 180)
                .expect("demo composition config is valid"),
        }
    }

    /// Emblem vertical position: centred during phase 1, then lifted to make
    /// room for the typography.
    fn emblem_center_y(t: f32) -> f32 {
        let settle = interpolate(
            t,
            (1.15, 2.25),
            (0.0, 1.0),
            Easing::CubicBezier(0.22, 0.9, 0.24, 1.0),
        );
        372.0 + (236.0 - 372.0) * settle
    }

    /// Entrance progress of the emblem (0 = scattered/off, 1 = assembled).
    fn emblem_assembly(t: f32) -> f32 {
        clamp01(t / 1.45)
    }

    /// Global outro multiplier: 1 while on screen, easing to 0 at the end.
    fn outro_fade(t: f32) -> f32 {
        1.0 - interpolate(t, (OUTRO_START, OUTRO_END), (0.0, 1.0), Easing::CubicBezier(0.4, 0.0, 0.2, 1.0))
    }

    /// Gentle breathing pulse used during the hold.
    fn breathing(t: f32) -> f32 {
        let phase = (t - PHASE_REVEAL_START) * std::f32::consts::TAU / 2.6;
        0.5 + 0.5 * phase.sin()
    }

    /// The opaque backdrop: midnight radial gradient, grid and accent orbs.
    fn draw_backdrop(&self, canvas: &mut Canvas, t: f32, frame: u32) {
        let w = self.config.width as f32;
        let h = self.config.height as f32;

        // Base radial gradient: soft navy core falling off to near-black.
        canvas.fill_background_with(&Fill::radial_stops(
            (w * 0.5, h * 0.44),
            h * 0.95,
            vec![
                Stop::new(0.0, palette::NIGHT_SOFT),
                Stop::new(0.42, palette::NIGHT_MID),
                Stop::new(1.0, palette::NIGHT_DEEP),
            ],
        ));

        // A slow diagonal sheen so the background never reads as flat.
        let sweep = interpolate(t, (0.0, 3.4), (0.0, 1.0), Easing::EaseInOutCubic);
        let sheen_x = -260.0 + sweep * (w + 520.0);
        // A feathered band (alpha 0 at both horizontal edges) so the diagonal
        // sheen reads as a slow light drift rather than a moving rectangle.
        canvas.fill_rect(
            sheen_x,
            -h * 0.25,
            320.0,
            h * 1.5,
            &Fill::linear_stops(
                (sheen_x, 0.0),
                (sheen_x + 320.0, 0.0),
                vec![
                    Stop::new(0.0, Rgba::rgba(120, 190, 255, 0)),
                    Stop::new(0.5, Rgba::rgba(120, 190, 255, 16)),
                    Stop::new(1.0, Rgba::rgba(120, 190, 255, 0)),
                ],
            ),
            0.8,
            Transform2D {
                rotate: 14.0,
                ..Default::default()
            },
            Blend::Screen,
        );

        // Subtle animated geometric grid. Lines drift slowly and pulse in alpha.
        let grid_alpha = interpolate(t, (0.0, 1.2), (0.0, 1.0), Easing::EaseOutCubic);
        let drift = (t * 9.0) % 80.0;
        let cell = 80.0_f32;
        let line = Fill::solid(Rgba::rgba(96, 148, 224, 22));
        let stroke = StrokeStyle::new(1.0);
        let mut x = -80.0 + drift;
        while x < w + 80.0 {
            canvas.stroke_line(
                x,
                0.0,
                x,
                h,
                &line,
                stroke,
                grid_alpha * 0.85,
                Transform2D::identity(),
                Blend::Normal,
            );
            x += cell;
        }
        let mut y = (h * 0.5) % cell + drift * 0.35;
        while y < h + 80.0 {
            canvas.stroke_line(
                0.0,
                y,
                w,
                y,
                &line,
                stroke,
                grid_alpha * 0.7,
                Transform2D::identity(),
                Blend::Normal,
            );
            y += cell;
        }

        // A faint horizon sweep line crossing the emblem area.
        let horizon = interpolate(t, (0.4, 2.2), (0.0, 1.0), Easing::EaseOutCubic);
        if horizon > 0.0 {
            let sweep_w = 420.0 * horizon;
            canvas.stroke_line(
                w * 0.5 - sweep_w,
                h * 0.5,
                w * 0.5 + sweep_w,
                h * 0.5,
                &Fill::solid(Rgba::rgba(88, 168, 255, 40)),
                StrokeStyle::new(1.0),
                horizon * 0.9,
                Transform2D::identity(),
                Blend::Normal,
            );
        }

        // Soft glowing accent orbs: cyan upper-left, violet right, amber low.
        let breathe = Self::breathing(t);
        let orb_fade = interpolate(t, (0.0, 1.0), (0.0, 1.0), Easing::EaseOutCubic);
        Self::draw_orb(
            canvas,
            214.0 + 26.0 * (t * 0.35).sin(),
            168.0 + 14.0 * (t * 0.5).cos(),
            320.0,
            palette::CYAN,
            0.20 + 0.045 * breathe,
            orb_fade,
        );
        Self::draw_orb(
            canvas,
            1064.0 - 22.0 * (t * 0.4).sin(),
            206.0 + 18.0 * (t * 0.33).cos(),
            360.0,
            palette::VIOLET,
            0.24 + 0.05 * breathe,
            orb_fade,
        );
        Self::draw_orb(
            canvas,
            940.0 + 16.0 * (t * 0.3).sin(),
            596.0,
            300.0,
            palette::AMBER,
            0.10 + 0.025 * (1.0 - breathe),
            orb_fade,
        );
        Self::draw_orb(
            canvas,
            352.0,
            566.0 + 12.0 * (t * 0.45).sin(),
            280.0,
            palette::ELECTRIC_BLUE,
            0.16 + 0.04 * breathe,
            orb_fade,
        );

        // A sparse field of tiny deterministic stars for depth.
        for i in 0..64u32 {
            let seed = i.wrapping_mul(2654435761);
            let sx = (seed % 1280) as f32;
            let sy = ((seed >> 11) % 720) as f32;
            let twinkle = 0.35 + 0.35 * ((t * (0.8 + (i % 5) as f32 * 0.22) + i as f32).sin());
            let a = (twinkle * 34.0 * orb_fade) as u8;
            canvas.fill_rect(
                sx,
                sy,
                1.0,
                1.0,
                &Fill::solid(Rgba::rgba(190, 220, 255, a.max(1))),
                1.0,
                Transform2D::identity(),
                Blend::Normal,
            );
        }
        let _ = frame;
    }

    /// Draws a soft elliptical glow whose alpha reaches exactly zero at its
    /// own boundary.
    ///
    /// The gradient is defined in a unit square (`radius = 1.0`) and scaled by
    /// the transform, so the shape and the gradient support coincide. That
    /// means there is no visible clip edge where the glow fades out; the last
    /// stop is fully transparent, so the glow feathers to nothing.
    fn soft_glow(
        canvas: &mut Canvas,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        stops: Vec<Stop>,
        opacity: f32,
        blend: Blend,
    ) {
        if opacity <= 0.0 || rx <= 0.0 || ry <= 0.0 {
            return;
        }
        canvas.fill_rect(
            -1.0,
            -1.0,
            2.0,
            2.0,
            &Fill::radial_stops((0.0, 0.0), 1.0, stops),
            opacity,
            Transform2D {
                translate_x: cx,
                translate_y: cy,
                scale_x: rx,
                scale_y: ry,
                rotate: 0.0,
            },
            blend,
        );
    }

    /// Builds the standard stop ramp for a coloured glow: opaque-ish core
    /// falling off smoothly to fully transparent at the edge.
    fn glow_stops(color: Rgba, peak_alpha: u8) -> Vec<Stop> {
        vec![
            Stop::new(0.0, color.with_alpha(peak_alpha)),
            Stop::new(0.22, color.with_alpha((peak_alpha as f32 * 0.58) as u8)),
            Stop::new(0.48, color.with_alpha((peak_alpha as f32 * 0.26) as u8)),
            Stop::new(0.74, color.with_alpha((peak_alpha as f32 * 0.08) as u8)),
            Stop::new(1.0, color.with_alpha(0)),
        ]
    }

    fn draw_orb(
        canvas: &mut Canvas,
        cx: f32,
        cy: f32,
        radius: f32,
        color: Rgba,
        strength: f32,
        opacity: f32,
    ) {
        Self::soft_glow(
            canvas,
            cx,
            cy,
            radius,
            radius * 0.86,
            Self::glow_stops(color, 255),
            strength * opacity,
            Blend::Screen,
        );
    }

    /// Phase 1: converging emblem — hex rings, diamond, and orbiting nodes.
    fn draw_emblem(&self, canvas: &mut Canvas, t: f32, cy: f32, fade: f32, opaque: bool) {
        if fade <= 0.001 {
            return;
        }
        let cx = self.config.width as f32 * 0.5;
        let assembly = Self::emblem_assembly(t);
        let ease = Easing::EaseOutCubic;
        let settle = Easing::CubicBezier(0.2, 0.92, 0.25, 1.0);

        // Rings converge from a wide scatter (scale 1.55) into formation.
        let ring_scale = interpolate(assembly, (0.0, 1.0), (1.62, 1.0), settle);
        // Rings start faintly visible so frame 0 already reads as "materialising"
        // geometry rather than an empty backdrop.
        let ring_opacity = interpolate(assembly, (0.0, 0.55), (0.16, 1.0), ease) * fade;
        let ring_rotation = (1.0 - assembly) * -52.0;
        let shimmer = 0.5 + 0.5 * (t * 1.35).sin();

        let glow_strength = if opaque {
            0.55 + 0.25 * Self::breathing(t)
        } else {
            0.42
        };

        // Soft core glow behind the emblem (feathered to zero alpha at its rim).
        let glow_radius = 156.0 * ring_scale;
        Self::soft_glow(
            canvas,
            cx,
            cy,
            glow_radius,
            glow_radius * 0.92,
            Self::glow_stops(Rgba::rgb(88, 196, 255), 170),
            ring_opacity * glow_strength,
            Blend::Screen,
        );

        // Outer hexagon ring (thick, gradient stroke).
        let outer_hex = crate::canvas::regular_polygon(
            0.0,
            0.0,
            HEX_RADIUS * ring_scale,
            6,
            ring_rotation,
        );
        let outer_stroke_fill = Fill::linear_stops(
            (-HEX_RADIUS, -HEX_RADIUS),
            (HEX_RADIUS, HEX_RADIUS),
            vec![
                Stop::new(0.0, palette::CYAN),
                Stop::new(0.5, palette::ELECTRIC_BLUE),
                Stop::new(1.0, palette::VIOLET),
            ],
        );
        canvas.stroke_polygon(
            &outer_hex,
            true,
            &outer_stroke_fill,
            StrokeStyle::round(3.2 + 0.6 * shimmer),
            ring_opacity * 0.92,
            Transform2D::translate(cx, cy),
            Blend::Normal,
        );

        // Inner hexagon, counter-rotating and thinner.
        let inner_hex = crate::canvas::regular_polygon(
            0.0,
            0.0,
            (HEX_RADIUS - 24.0) * ring_scale,
            6,
            -ring_rotation * 1.4,
        );
        canvas.stroke_polygon(
            &inner_hex,
            true,
            &Fill::solid(Rgba::rgba(120, 196, 255, 150)),
            StrokeStyle::round(1.6),
            ring_opacity * 0.8,
            Transform2D::translate(cx, cy),
            Blend::Normal,
        );

        // A diamond (rotated square) cutting through the rings.
        let diamond = vec![
            (0.0, -EMBLEM_RADIUS * ring_scale),
            (EMBLEM_RADIUS * ring_scale, 0.0),
            (0.0, EMBLEM_RADIUS * ring_scale),
            (-EMBLEM_RADIUS * ring_scale, 0.0),
        ];
        canvas.stroke_polygon(
            &diamond,
            true,
            &Fill::linear_stops(
                (-EMBLEM_RADIUS, 0.0),
                (EMBLEM_RADIUS, 0.0),
                vec![
                    Stop::new(0.0, palette::VIOLET.with_alpha(210)),
                    Stop::new(1.0, palette::CYAN.with_alpha(210)),
                ],
            ),
            StrokeStyle::round(2.2),
            ring_opacity * 0.85,
            Transform2D::translate(cx, cy),
            Blend::Normal,
        );

        // Solid inner core: a small rounded diamond that catches the light.
        let core_r = 26.0 * interpolate(assembly, (0.0, 1.0), (0.35, 1.0), Easing::EaseOutBack);
        let core = vec![
            (0.0, -core_r),
            (core_r, 0.0),
            (0.0, core_r),
            (-core_r, 0.0),
        ];
        canvas.fill_polygon(
            &core,
            &Fill::linear_stops(
                (-core_r, -core_r),
                (core_r, core_r),
                vec![
                    Stop::new(0.0, Rgba::rgb(232, 250, 255)),
                    Stop::new(0.55, Rgba::rgb(96, 190, 255)),
                    Stop::new(1.0, Rgba::rgb(64, 104, 255)),
                ],
            ),
            ring_opacity * 0.95,
            Transform2D::translate(cx, cy),
            Blend::Normal,
        );

        // Orbiting nodes: six dots on a slightly flattened orbit around the
        // hexagon. The orbit is wider than it is tall so nodes never dip into
        // the accent bar or the headline below.
        let node_orbit = t * 0.9;
        for i in 0..NODE_COUNT {
            let angle = node_orbit
                + std::f32::consts::TAU * (i as f32) / (NODE_COUNT as f32)
                + (1.0 - assembly) * 1.4;
            let orbit_rx = (HEX_RADIUS + 24.0) * ring_scale;
            let orbit_ry = (HEX_RADIUS - 6.0) * ring_scale;
            let nx = cx + orbit_rx * angle.cos();
            let ny = cy + orbit_ry * angle.sin();
            let pulse = 0.65 + 0.35 * ((t * 1.7 + i as f32 * 1.05).sin() * 0.5 + 0.5);
            let node_r = (3.4 + 1.4 * pulse) * interpolate(assembly, (0.0, 0.5), (0.0, 1.0), Easing::EaseOutBack).max(0.0);
            let color = match i % 3 {
                0 => palette::CYAN,
                1 => palette::AMBER,
                _ => palette::VIOLET,
            };
            // Halo
            let halo_r = node_r * 3.6;
            Self::soft_glow(
                canvas,
                nx,
                ny,
                halo_r,
                halo_r,
                Self::glow_stops(color, 150),
                ring_opacity * 0.85,
                Blend::Screen,
            );
            canvas.fill_circle(
                nx,
                ny,
                node_r,
                &Fill::solid(color),
                ring_opacity * (0.75 + 0.25 * pulse),
                Transform2D::identity(),
                Blend::Normal,
            );
        }

        // Six short spokes tying the core to the outer hexagon, drawn in late.
        let spoke_opacity = interpolate(assembly, (0.45, 1.0), (0.0, 1.0), ease) * fade;
        if spoke_opacity > 0.001 {
            for i in 0..NODE_COUNT {
                let angle = std::f32::consts::TAU * (i as f32) / (NODE_COUNT as f32)
                    - std::f32::consts::FRAC_PI_2;
                let r0 = core_r * 1.5;
                let r1 = (HEX_RADIUS - 24.0) * ring_scale;
                canvas.stroke_line(
                    cx + r0 * angle.cos(),
                    cy + r0 * angle.sin(),
                    cx + r1 * angle.cos(),
                    cy + r1 * angle.sin(),
                    &Fill::solid(Rgba::rgba(140, 206, 255, 110)),
                    StrokeStyle::new(1.2),
                    spoke_opacity * 0.7,
                    Transform2D::identity(),
                    Blend::Normal,
                );
            }
        }

        // Light sweep across the emblem during the hold (opaque mode only).
        if opaque {
            let sweep_t = interpolate(t, (3.1, 4.3), (0.0, 1.0), Easing::EaseInOutCubic);
            if sweep_t > 0.0 && sweep_t < 1.0 {
                let sweep_x = cx - (HEX_RADIUS + 60.0) + sweep_t * (HEX_RADIUS + 60.0) * 2.0;
                // Feathered bloom that fades to zero in every direction, plus a
                // soft-core line so the sweep reads as light, not as a box.
                let bloom_h = HEX_RADIUS + 34.0;
                Self::soft_glow(
                    canvas,
                    sweep_x,
                    cy,
                    22.0,
                    bloom_h,
                    Self::glow_stops(Rgba::rgb(160, 224, 255), 90),
                    fade * 0.85,
                    Blend::Screen,
                );
                Self::soft_glow(
                    canvas,
                    sweep_x,
                    cy,
                    6.0,
                    bloom_h * 0.92,
                    Self::glow_stops(Rgba::rgb(214, 242, 255), 150),
                    fade * 0.7,
                    Blend::Screen,
                );
            }
        }

    }

    /// Phase 2 instrumentation: the accent bar under the emblem, which sweeps
    /// outward from the centre, plus the title and subtitle.
    fn draw_typography(&self, canvas: &mut Canvas, fonts: &FontSet, t: f32, fade: f32) {
        if fade <= 0.001 {
            return;
        }
        let cx = self.config.width as f32 * 0.5;
        let w = self.config.width as f32;

        // Accent bar: sweeps out from the centre starting at 1.0s.
        let bar_t = interpolate(t, (1.0, 1.95), (0.0, 1.0), Easing::EaseOutCubic);
        let bar_fade = interpolate(t, (1.0, 1.35), (0.0, 1.0), Easing::EaseOutCubic) * fade;
        let bar_half = 190.0 * bar_t;
        // The bar sits clear of the emblem's lowest vertex and the headline.
        let bar_y = 346.0;
        if bar_half > 1.0 {
            // Soft glow under the bar.
            canvas.fill_rounded_rect(
                cx - bar_half - 10.0,
                bar_y - 5.0,
                bar_half * 2.0 + 20.0,
                10.0,
                5.0,
                &Fill::linear_stops(
                    (cx - bar_half, 0.0),
                    (cx + bar_half, 0.0),
                    vec![
                        Stop::new(0.0, Rgba::rgba(72, 226, 255, 130)),
                        Stop::new(0.5, Rgba::rgba(160, 232, 255, 150)),
                        Stop::new(1.0, Rgba::rgba(142, 98, 255, 130)),
                    ],
                ),
                bar_fade * 0.35,
                Transform2D::identity(),
                Blend::Screen,
            );
            canvas.fill_rounded_rect(
                cx - bar_half,
                bar_y - 2.0,
                bar_half * 2.0,
                4.0,
                2.0,
                &Fill::linear_stops(
                    (cx - bar_half, 0.0),
                    (cx + bar_half, 0.0),
                    vec![
                        Stop::new(0.0, palette::CYAN),
                        Stop::new(0.5, Rgba::rgb(190, 240, 255)),
                        Stop::new(1.0, palette::VIOLET),
                    ],
                ),
                bar_fade,
                Transform2D::identity(),
                Blend::Normal,
            );
            // Bright flare at the leading edges.
            for (x, col) in [
                (cx - bar_half, palette::CYAN),
                (cx + bar_half, palette::VIOLET),
            ] {
                canvas.fill_circle(
                    x,
                    bar_y,
                    9.0,
                    &Fill::radial_stops(
                        (0.0, 0.0),
                        9.0,
                        vec![
                            Stop::new(0.0, col.with_alpha(190)),
                            Stop::new(1.0, col.with_alpha(0)),
                        ],
                    ),
                    bar_fade * 0.85,
                    Transform2D::identity(),
                    Blend::Screen,
                );
            }
        }

        // Title: rises 34px while fading in and tightening its tracking.
        let title_in = interpolate(t, (1.12, 2.15), (0.0, 1.0), Easing::CubicBezier(0.16, 0.94, 0.24, 1.0));
        let title_alpha = interpolate(t, (1.12, 1.95), (0.0, 1.0), Easing::EaseOutCubic) * fade;
        let title_y = 424.0 + (1.0 - title_in) * 34.0;
        let tracking = 2.6 + (1.0 - title_in) * 11.0;
        let title_size = 84.0;

        if title_alpha > 0.001 {
            let style = TextStyle::new(title_size)
                .fill(Fill::vertical_stops(
                    palette::TITLE_TOP,
                    palette::TITLE_BOTTOM,
                    title_y - 66.0,
                    title_y + 12.0,
                ))
                .tracking(tracking)
                .opacity(title_alpha)
                .shadow(
                    Shadow::new(0.0, 6.0, 12.0, Rgba::rgb(2, 6, 20)).with_opacity(0.55),
                );
            draw_text_centered_in(canvas, fonts.bold(), "AI CONGLOMERATE", cx, title_y - 22.0, &style);
        }

        // Subtitle: fades and slides in a beat after the title.
        let sub_in = interpolate(t, (1.95, 2.85), (0.0, 1.0), Easing::CubicBezier(0.16, 0.94, 0.24, 1.0));
        let sub_alpha = interpolate(t, (1.95, 2.7), (0.0, 1.0), Easing::EaseOutCubic) * fade;
        let sub_y = 488.0 + (1.0 - sub_in) * 18.0;
        if sub_alpha > 0.001 {
            let sub_tracking = 6.6 + (1.0 - sub_in) * 5.0;
            let style = TextStyle::new(25.0)
                .color(palette::SUBTITLE)
                .tracking(sub_tracking)
                .opacity(sub_alpha * 0.96)
                .shadow(Shadow::new(0.0, 3.0, 7.0, Rgba::rgb(2, 6, 20)).with_opacity(0.5));
            draw_text_centered_in(canvas, fonts.regular(), "AUTONOMOUS CREATIVE SYSTEMS", cx, sub_y, &style);
        }

        // A hairline beneath the subtitle that expands as the title settles.
        let rule_t = interpolate(t, (2.1, 3.1), (0.0, 1.0), Easing::EaseOutCubic);
        if rule_t > 0.0 {
            let half = 132.0 * rule_t;
            canvas.fill_rect(
                cx - half,
                520.0,
                half * 2.0,
                1.2,
                &Fill::solid(Rgba::rgba(112, 164, 226, 90)),
                fade * 0.8,
                Transform2D::identity(),
                Blend::Normal,
            );
        }

        // Hold-phase shimmer: a soft diagonal sheen drifting across the lockup.
        let hold_t = interpolate(t, (3.3, 4.6), (0.0, 1.0), Easing::EaseInOutCubic);
        if hold_t > 0.0 && hold_t < 1.0 {
            let sweep_x = cx - w * 0.34 + hold_t * w * 0.68;
            // Wide, feathered light band; alpha is zero at every edge.
            Self::soft_glow(
                canvas,
                sweep_x,
                442.0,
                30.0,
                132.0,
                Self::glow_stops(Rgba::rgb(190, 228, 255), 58),
                fade * 0.9,
                Blend::Screen,
            );
            Self::soft_glow(
                canvas,
                sweep_x - 8.0,
                442.0,
                7.0,
                118.0,
                Self::glow_stops(Rgba::rgb(226, 246, 255), 96),
                fade * 0.8,
                Blend::Screen,
            );
        }
    }
}

impl Composition for AiConglomerate {
    fn config(&self) -> CompositionConfig {
        self.config
    }

    fn name(&self) -> &str {
        "ai-conglomerate-intro"
    }

    fn render_frame(&self, frame: u32, ctx: &mut RenderContext) {
        let t = ctx.time();
        let opaque = !ctx.is_transparent();
        let fade = Self::outro_fade(t);

        if opaque {
            {
                let canvas = ctx.canvas();
                // Outro: once the fade starts we pull the backdrop toward deep black.
                self.draw_backdrop(canvas, t, frame);
                let darken = (1.0 - fade).clamp(0.0, 1.0);
                if darken > 0.001 {
                    canvas.fill_rect(
                        0.0,
                        0.0,
                        self.config.width as f32,
                        self.config.height as f32,
                        &Fill::solid(palette::NIGHT_DEEP),
                        darken,
                        Transform2D::identity(),
                        Blend::Normal,
                    );
                }
            }
        }

        let cy = Self::emblem_center_y(t);
        let fonts = ctx.fonts().clone();
        {
            let canvas = ctx.canvas();
            self.draw_emblem(canvas, t, cy, fade, opaque);
            self.draw_typography(canvas, &fonts, t, fade);
        }

        // Outro: guarantee a clean deep-dark final frame on opaque renders.
        if opaque && fade <= 0.001 {
            ctx.canvas().clear(palette::NIGHT_DEEP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::{render_canvas, render_frame_png};

    fn fonts() -> FontSet {
        FontSet::system_default().expect("system fonts available")
    }

    fn stats(canvas: &Canvas) -> (usize, f32, f32, usize) {
        let data = canvas.data();
        let mut lit = 0usize;
        let mut sum = 0.0f64;
        let mut max = 0u8;
        let mut transparent = 0usize;
        for px in data.chunks_exact(4) {
            let luma = 0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32;
            if px[3] == 0 {
                transparent += 1;
            }
            if luma > 24.0 {
                lit += 1;
            }
            sum += luma as f64;
            max = max.max(px[0]).max(px[1]).max(px[2]);
        }
        let count = (data.len() / 4) as f64;
        (lit, (sum / count) as f32, max as f32, transparent)
    }

    #[test]
    fn config_matches_the_brief() {
        let comp = AiConglomerate::new();
        let cfg = comp.config();
        assert_eq!(cfg.width, 1280);
        assert_eq!(cfg.height, 720);
        assert_eq!(cfg.fps, 30);
        assert_eq!(cfg.duration_frames, 180);
        assert!((cfg.duration_secs() - 6.0).abs() < 1e-6);
        assert_eq!(comp.name(), "ai-conglomerate-intro");
    }

    #[test]
    fn keyframes_are_rich_and_non_blank() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        for frame in [0u32, 30, 60, 90, 120, 150, 175] {
            let canvas = render_canvas(&comp, &fonts, frame, false).unwrap();
            let (lit, mean, max, transparent) = stats(&canvas);
            assert_eq!(transparent, 0, "opaque frame {frame} has transparent pixels");
            // Every frame carries at least the dark backdrop (never a blank canvas).
            assert!(max >= 12.0, "frame {frame} max channel only {max}");
            assert!(mean > 2.0, "frame {frame} is completely black (mean {mean})");
            let total = 1280.0 * 720.0;
            if (60..=150).contains(&frame) {
                // Mid-film frames carry the emblem plus the full title lockup.
                assert!(
                    max > 200.0,
                    "frame {frame} lacks highlight contrast (max {max})"
                );
                assert!(
                    lit as f32 / total > 0.02,
                    "frame {frame} has too little lit area: {lit} px"
                );
            }
        }
    }

    #[test]
    fn final_frame_is_clean_dark() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        let canvas = render_canvas(&comp, &fonts, 179, false).unwrap();
        let (lit, mean, max, transparent) = stats(&canvas);
        assert_eq!(transparent, 0);
        assert!(max < 24.0, "outro frame must be deep dark, max={max}");
        assert!(mean < 12.0, "outro frame mean too bright: {mean}");
        assert_eq!(lit, 0, "outro frame still has {lit} lit pixels");
    }

    #[test]
    fn emblem_and_title_occupy_expected_regions() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        let canvas = render_canvas(&comp, &fonts, 110, false).unwrap();

        // Bright pixels in the title band must be horizontally centred.
        let y0 = 360usize;
        let y1 = 456usize;
        let mut min_x = usize::MAX;
        let mut max_x = 0usize;
        let mut bright = 0usize;
        for y in y0..y1 {
            for x in 0..1280usize {
                let i = (y * 1280 + x) * 4;
                let p = &canvas.data()[i..i + 4];
                if p[0] > 160 && p[1] > 190 && p[2] > 220 {
                    bright += 1;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                }
            }
        }
        assert!(bright > 3000, "title ink missing: {bright}");
        let center = (min_x + max_x) as f32 * 0.5;
        assert!(
            (center - 640.0).abs() < 18.0,
            "title not centred: {min_x}..{max_x} (centre {center})"
        );
        assert!(min_x > 120 && max_x < 1160, "title is clipped: {min_x}..{max_x}");
    }

    #[test]
    fn transparent_plate_has_alpha_background_and_foreground() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        let canvas = render_canvas(&comp, &fonts, 110, true).unwrap();
        let (lit, _mean, max, transparent) = stats(&canvas);
        let total = 1280 * 720;
        assert!(
            transparent > total / 2,
            "plate background should be transparent, {transparent}/{total} transparent"
        );
        assert!(max > 150.0, "plate foreground too dim: {max}");
        assert!(lit > 4000, "plate foreground too sparse: {lit}");
        // Corner must stay fully transparent (no backdrop in plate mode).
        assert_eq!(canvas.data()[3], 0, "plate corner should be transparent");
    }

    #[test]
    fn phases_progress_over_time() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        // Frame 0 should be mostly dark backdrop with a scattered emblem.
        let early = stats(&render_canvas(&comp, &fonts, 0, false).unwrap());
        // Frame 100 (3.3s) is mid-hold: bright title + emblem.
        let mid = stats(&render_canvas(&comp, &fonts, 100, false).unwrap());
        // Frame 165 (5.5s) is fading out.
        let late = stats(&render_canvas(&comp, &fonts, 165, false).unwrap());
        assert!(
            mid.1 > early.1,
            "hold should be brighter than the intro: early={} mid={}",
            early.1,
            mid.1
        );
        assert!(
            late.1 < mid.1,
            "outro should darken: mid={} late={}",
            mid.1,
            late.1
        );
    }

    #[test]
    fn demo_frames_are_byte_deterministic() {
        let comp = AiConglomerate::new();
        let fonts = fonts();
        for frame in [0u32, 60, 120] {
            let a = render_frame_png(&comp, &fonts, frame, false).unwrap();
            let b = render_frame_png(&comp, &fonts, frame, false).unwrap();
            assert_eq!(a, b, "demo frame {frame} is not deterministic");
        }
        for frame in [60u32, 120] {
            let a = render_frame_png(&comp, &fonts, frame, true).unwrap();
            let b = render_frame_png(&comp, &fonts, frame, true).unwrap();
            assert_eq!(a, b, "transparent plate {frame} is not deterministic");
        }
    }
}
