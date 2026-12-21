//! Integration checks for the ported Cinetic effects and the tempo review.

use rustmotion::cinetic_demo::CineticDemo;
use rustmotion::fx::{
    bands, coarse_cut, matte, over, rack, spill, split, stamp, Axis, BandsOpt, CoarseCut, Front,
    Plate, RackOpt, StampOpt, Transfer,
};
use rustmotion::motion::{arrive, beat_frame, exchange, ridge, row, settle, travel, Polyline};
use rustmotion::tempo;
use rustmotion::timeline::Composition;

fn plate(w: u32, h: u32, seed: u8) -> Plate {
    let mut p = Plate::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            p.data[o] = ((x * 255 / w) as u8).wrapping_add(seed);
            p.data[o + 1] = (y * 255 / h) as u8;
            p.data[o + 2] = ((x * 3 + y * 5 + seed as u32) % 256) as u8;
            p.data[o + 3] = 255;
        }
    }
    p
}

fn circle(w: u32, h: u32, cx: f32, cy: f32, r: f32) -> Vec<f32> {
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
fn all_eight_effects_are_exact_at_endpoints_and_deterministic_midway() {
    let a = plate(64, 48, 0);
    let b = plate(64, 48, 77);

    // coarse_cut
    let cc = CoarseCut {
        cell: 12,
        origin: (17, 9),
        peak: 0.4,
    };
    assert_eq!(coarse_cut(&a, &b, 0.0, &cc), a);
    assert_eq!(coarse_cut(&a, &b, 1.0, &cc), b);
    assert_eq!(coarse_cut(&a, &b, 0.55, &cc), coarse_cut(&a, &b, 0.55, &cc));

    // advancing matte
    let mask = circle(64, 48, 32.0, 24.0, 14.0);
    let front = Front::from_mask(&mask, 64, 48, 3, 0.08, 5);
    assert_eq!(front.cut(&a, &b, 0.0, 0.02, 0.06, None), a);
    assert_eq!(front.cut(&a, &b, 1.0, 0.02, 0.06, None), b);
    assert_eq!(
        front.cut(&a, &b, 0.37, 0.02, 0.06, Some(&b)),
        front.cut(&a, &b, 0.37, 0.02, 0.06, Some(&b))
    );

    // split
    assert_eq!(split(&a, &b, 0.0, Axis::X, 0.5, 0.3, 0.4), a);
    assert_eq!(split(&a, &b, 1.0, Axis::X, 0.5, 0.3, 0.4), b);
    assert_eq!(
        split(&a, &b, 0.41, Axis::Y, 0.4, -0.3, 0.5),
        split(&a, &b, 0.41, Axis::Y, 0.4, -0.3, 0.5)
    );

    // bands
    let bo = BandsOpt {
        cuts: vec![16, 32],
        order: vec![0.0, 0.6, 1.0],
        lag: 0.5,
        direction: vec![1, -1, 1],
        axis: Axis::X,
        blur: 4.0,
    };
    assert_eq!(bands(&a, &b, 0.0, &bo), a);
    assert_eq!(bands(&a, &b, 1.0, &bo), b);
    assert_eq!(bands(&a, &b, 0.47, &bo), bands(&a, &b, 0.47, &bo));

    // ink transfer
    let src = circle(64, 48, 20.0, 24.0, 12.0);
    let dst = circle(64, 48, 44.0, 24.0, 8.0);
    let tr = Transfer::new(&src, &dst, 64, 48, 300, 9, 0.25, (6.0, -10.0), 1.5);
    assert_eq!(tr.at(0.0, 1.1, 1.2), src);
    assert_eq!(tr.at(1.0, 1.1, 1.2), dst);
    let tr2 = Transfer::new(&src, &dst, 64, 48, 300, 9, 0.25, (6.0, -10.0), 1.5);
    assert_eq!(tr.at(0.4, 1.1, 1.2), tr2.at(0.4, 1.1, 1.2));

    // rack
    let ro = RackOpt {
        shift: (8.0, -4.0),
        sigma: 3.0,
        shutter: 0.5,
        extend: false,
    };
    assert_eq!(rack(&a, 1.0, &ro), a);
    assert_eq!(rack(&a, 0.2, &ro), rack(&a, 0.2, &ro));
    assert_ne!(rack(&a, 0.2, &ro), a);

    // stamp
    let tile = plate(16, 16, 200);
    let so = StampOpt {
        scale: 1.3,
        angle: 12.0,
        opacity: 0.9,
        sigma: 1.5,
        travel: (6.0, 0.0),
        shutter: 0.4,
    };
    let s1 = stamp(&a, &tile, (32.0, 24.0), &so);
    assert_eq!(s1, stamp(&a, &tile, (32.0, 24.0), &so));
    assert_ne!(s1, a);
    let zero = StampOpt {
        opacity: 0.0,
        ..so.clone()
    };
    assert_eq!(stamp(&a, &tile, (32.0, 24.0), &zero), a);

    // spill
    let lit = spill(&a, &mask, (76, 182, 255), 18.0, 1.5);
    assert_eq!(lit, spill(&a, &mask, (76, 182, 255), 18.0, 1.5));
    assert_ne!(lit, a);
    assert_eq!(spill(&a, &mask, (76, 182, 255), 18.0, 0.0), a);

    // matte + over
    let cov: Vec<f32> = (0..64 * 48).map(|i| (i % 64) as f32 / 63.0).collect();
    assert_eq!(matte(&a, &b, &vec![0.0; 64 * 48]), a);
    assert_eq!(matte(&a, &b, &vec![1.0; 64 * 48]), b);
    let patch = plate(10, 10, 33);
    assert_eq!(over(&a, &patch, (-4, -4)).width, a.width);
    let _ = cov;
}

#[test]
fn motion_helpers_chain_into_a_short_beat() {
    // A two-word phrase swapping on a beat while a marker travels a loop.
    let bpm = 120.0;
    let fps = 30.0;
    let beat = beat_frame(2.0, bpm, fps, 0.0) as f32; // 30 frames at 30 fps = 1 s
    assert!((beat - 30.0).abs() < 1e-3);
    let ex = exchange(
        beat / fps,
        (0.0, 1.0, 1.4),
        180.0,
        120.0,
        12.0,
        Some(beat / fps),
    );
    assert!(ex.new);
    assert!((ex.width - 120.0).abs() < 1e-3 || ex.width >= 120.0);
    let phases = rustmotion::motion::sweep(0.5, &[(0.6, 0.3), (0.8, 0.3)], 0.5);
    assert!(phases[0] > phases[1], "the earlier arrival leads");
    let names = row(
        &[(0.0, 60.0), (0.0, 44.0), (0.0, 70.0)],
        320.0,
        &[10.0, 10.0],
    );
    assert_eq!(names.len(), 3);
    assert!(((names[0].left + names[2].right) / 2.0 - 320.0).abs() < 1e-3);
    let field: Vec<f32> = (0..12).map(|i| i as f32).collect();
    let (cov, band) = ridge(&field, 0.5, 1.0, 2.0);
    assert!(cov[1] > cov[10]);
    assert!(band.iter().any(|&v| v > 0.0));
    let path = Polyline::new(vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0)], false);
    let (x, y, ang) = path.pose(travel(0.5, 0.0, 1.0, 2.0) * path.length(), 8.0, 0.0);
    assert!(x >= 0.0 && y >= 0.0 && ang.is_finite());
    assert!(arrive(1.0, 0.0, 1.0) == 1.0);
    assert!((settle(1.0, 0.0, 1.0) - 1.0).abs() < 1e-4);
}

#[test]
fn cinetic_demo_is_a_valid_deterministic_composition() {
    let demo = CineticDemo::new();
    let cfg = demo.config();
    assert_eq!((cfg.width, cfg.height), (640, 360));
    assert_eq!(cfg.fps, 30);
    assert_eq!(cfg.duration_frames, 240);

    let fonts = rustmotion::text::FontSet::system_default().unwrap();
    let f0 = demo.render_to_canvas(fonts.clone(), 0, false);
    let f1 = demo.render_to_canvas(fonts.clone(), 0, false);
    assert_eq!(f0.data(), f1.data(), "same frame renders byte-identically");

    // Every shot has real picture content, and adjacent shots differ.
    let mut prev: Option<Vec<u8>> = None;
    for shot in 0..8u32 {
        let c = demo.render_to_canvas(fonts.clone(), shot * 30 + 14, false);
        let mean = c
            .data()
            .chunks_exact(4)
            .map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64)
            .sum::<u64>()
            / (640 * 360 * 3) as u64;
        assert!(
            mean > 10 && mean < 250,
            "shot {shot} looks empty or blown out: {mean}"
        );
        if let Some(p) = prev {
            assert_ne!(p, c.data(), "shot {shot} is identical to the previous shot");
        }
        prev = Some(c.data().to_vec());
    }
}

#[test]
fn tempo_review_finds_a_still_passage() {
    // 1 s busy (dot changes every 2 plates) + 2 s still, at 10 fps.
    let mut plates = Vec::new();
    let mut p = Plate::filled(64, 36, rustmotion::canvas::Rgba::rgb(12, 14, 20));
    for i in 0..30usize {
        if i < 10 && i % 2 == 0 {
            let x = 10 + i * 3;
            for yy in 16..20 {
                for xx in x..x + 4 {
                    let o = (yy * 64 + xx) * 4;
                    p.data[o..o + 4].copy_from_slice(&[240, 220, 90, 255]);
                }
            }
        }
        plates.push(p.clone());
    }
    let rows = tempo::samples(&plates, 10.0);
    assert!(rows.len() >= 28);
    let report = tempo::summarize(&rows, 3.0, 0.0, 0.6);
    assert!(
        !report.quiet_runs.is_empty(),
        "the still tail should be a quiet run"
    );
    assert!(report.strongest.peak_area > 0.0);
    let json = report.to_json();
    assert!(json.contains("\"inspect\"") && json.contains("\"median_area\""));
}
