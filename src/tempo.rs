//! Pace review: locate long quiet passages and visual accents for an editorial
//! second pass.
//!
//! Ported idea from the Cinetic motion-design skill (MIT, (c) 2026 Leonxlnx,
//! github.com/Leonxlnx/cinetic) `tempo.py`: sample a rendered plate sequence
//! every 100 ms and compare each sample to the one 200 ms earlier. A pixel
//! counts as changed when any channel differs by more than 16 code values.
//! The differences say where to look, not whether a shot is good.

use crate::fx::Plate;

/// One 100 ms sample: frame index, previous reference frame, and the changed
/// area (all / centre half / outer ring) as fractions in `0..=1`.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoSample {
    pub t: f32,
    pub frame: u32,
    pub previous: u32,
    pub area: f32,
    pub center: f32,
    pub outside: f32,
}

fn measure(a: &Plate, b: &Plate) -> (f32, f32, f32) {
    let (w, h) = (a.width as usize, a.height as usize);
    let mut changed = vec![false; w * h];
    let mut total = 0usize;
    for i in 0..w * h {
        let o = i * 4;
        let mut diff = 0i32;
        for c in 0..3 {
            let d = (a.data[o + c] as i32 - b.data[o + c] as i32).abs();
            diff = diff.max(d);
        }
        if diff > 16 {
            changed[i] = true;
            total += 1;
        }
    }
    let (y0, y1) = (h / 4, h - h / 4);
    let (x0, x1) = (w / 4, w - w / 4);
    let mut inside = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if changed[y * w + x] {
                inside += 1;
            }
        }
    }
    let area = total as f32 / (w * h) as f32;
    let center = inside as f32 / ((y1 - y0) * (x1 - x0)) as f32;
    let outer_n = (w * h) - ((y1 - y0) * (x1 - x0));
    let outside = if outer_n > 0 {
        (total - inside) as f32 / outer_n as f32
    } else {
        0.0
    };
    (area, center, outside)
}

/// Samples a plate sequence at 10 instants per second.
///
/// `pictures` are in presentation order and `fps` is the playback rate, so
/// each 100 ms sample is compared with the sample 200 ms before it.
pub fn samples(pictures: &[Plate], fps: f32) -> Vec<TempoSample> {
    assert!(pictures.len() >= 2, "tempo needs at least two plates");
    assert!(fps > 0.0, "fps must be positive");
    let n = pictures.len();
    let duration = n as f32 / fps;
    let mut instants: Vec<f32> = Vec::new();
    let mut t = 0.0f32;
    while t < duration - 1e-8 {
        instants.push((t * 10.0).round() / 10.0);
        t += 0.10;
    }
    let take: Vec<usize> = instants
        .iter()
        .map(|&t| (((t * fps).round() as usize).min(n - 1)) as usize)
        .collect();
    let mut out = Vec::new();
    let mut history: Vec<usize> = Vec::new();
    let mut j = 0usize;
    for i in 0..n {
        while j < take.len() && take[j] == i {
            history.push(i);
            if history.len() > 3 {
                history.remove(0);
            }
            if history.len() == 3 {
                let old = history[0];
                let (area, center, outside) = measure(&pictures[old], &pictures[i]);
                out.push(TempoSample {
                    t: instants[j],
                    frame: i as u32,
                    previous: old as u32,
                    area,
                    center,
                    outside,
                });
            }
            j += 1;
        }
    }
    out
}

/// A time window worth a look.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub start: f32,
    pub end: f32,
    pub first: u32,
    pub last: u32,
    pub mean_area: f32,
    pub peak_area: f32,
}

/// Summary of a pace review. `quiet_runs` are sustained lulls (sparse motion
/// in the middle of the frame); `inspect` are the weakest windows and
/// `strongest` the busiest.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoReport {
    pub median_area: f32,
    pub median_center: f32,
    pub median_outside: f32,
    pub localized_fraction: f32,
    pub broad_fraction: f32,
    pub quiet_runs: Vec<Passage>,
    pub inspect: Vec<Passage>,
    pub strongest: Passage,
}

fn median(v: &[f32]) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = s.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// Summarises samples into quiet runs, review windows and the strongest passage.
///
/// `duration` is the film length in seconds, `tail` excludes the final hold
/// from the statistics, `window` is the length of suggested review windows.
pub fn summarize(rows: &[TempoSample], duration: f32, tail: f32, window: f32) -> TempoReport {
    assert!(duration > 0.0 && tail >= 0.0 && tail < duration);
    assert!(
        (0.4..=30.0).contains(&window),
        "window must be 0.4..=30 seconds"
    );
    let body: Vec<&TempoSample> = rows
        .iter()
        .filter(|r| r.t < duration - tail - 1e-8)
        .collect();
    assert!(
        body.len() >= 2,
        "need more than 200 ms of picture after the tail"
    );
    let n = body.len();
    let area: Vec<f32> = body.iter().map(|r| r.area).collect();
    let center: Vec<f32> = body.iter().map(|r| r.center).collect();
    let outside: Vec<f32> = body.iter().map(|r| r.outside).collect();

    let passage = |lo: usize, hi: usize| -> Passage {
        let slice = &area[lo..hi];
        let mean = slice.iter().sum::<f32>() / slice.len() as f32;
        let peak = slice.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        Passage {
            start: ((body[lo].t - 0.2) * 10.0).round() / 10.0,
            end: body[hi - 1].t,
            first: body[lo].previous,
            last: body[hi - 1].frame,
            mean_area: (mean * 100000.0).round() / 100000.0,
            peak_area: (peak * 100000.0).round() / 100000.0,
        }
    };

    let mut quiet: Vec<bool> = (0..n)
        .map(|i| area[i] < 0.035 && center[i] < 0.085)
        .collect();
    if n > 4 {
        for i in 2..n - 2 {
            quiet[i] |= quiet[i - 2] && quiet[i + 2] && area[i] < 0.065;
        }
    }
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < n {
        if quiet[i] {
            let s = i;
            while i < n && quiet[i] {
                i += 1;
            }
            if i - s >= 9 {
                runs.push((s, i));
            }
        } else {
            i += 1;
        }
    }
    runs.sort_by_key(|a| a.0);
    let quiet_runs: Vec<Passage> = runs.into_iter().map(|(a, b)| passage(a, b)).collect();

    let width = ((10.0 * window).round() as usize)
        .saturating_sub(1)
        .clamp(1, n);
    let mut costs: Vec<f32> = Vec::new();
    if n >= width {
        for j in 0..=n - width {
            let mut sum = 0.0f32;
            for k in 0..width {
                sum += 0.72 * area[j + k] + 0.28 * center[j + k];
            }
            costs.push(sum / width as f32);
        }
    }
    let mut edits: Vec<usize> = Vec::new();
    if !costs.is_empty() {
        let mut idx: Vec<usize> = (0..costs.len()).collect();
        idx.sort_by(|&a, &b| costs[a].partial_cmp(&costs[b]).unwrap().then(a.cmp(&b)));
        for j in idx {
            if edits
                .iter()
                .all(|&k| (j as isize - k as isize).unsigned_abs() >= width + 1)
            {
                edits.push(j);
            }
            if edits.len() == 3 {
                break;
            }
        }
    }
    let inspect: Vec<Passage> = edits
        .iter()
        .map(|&j| passage(j, (j + width).min(n)))
        .collect();
    let (best, _) = costs
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap().then(b.0.cmp(&a.0)))
        .unwrap_or((0, &0.0));
    TempoReport {
        median_area: median(&area),
        median_center: median(&center),
        median_outside: median(&outside),
        localized_fraction: area.iter().filter(|&&a| a < 0.01).count() as f32 / n as f32,
        broad_fraction: area.iter().filter(|&&a| a >= 0.08).count() as f32 / n as f32,
        quiet_runs,
        inspect,
        strongest: passage(best, (best + width).min(n)),
    }
}

impl TempoReport {
    /// Pretty JSON for an `--out` file.
    pub fn to_json(&self) -> String {
        fn p(p: &Passage) -> String {
            format!(
                "{{\"start\": {}, \"end\": {}, \"first\": {}, \"last\": {}, \"mean_area\": {}, \"peak_area\": {}}}",
                p.start, p.end, p.first, p.last, p.mean_area, p.peak_area
            )
        }
        let list = |v: &[Passage]| v.iter().map(p).collect::<Vec<_>>().join(", ");
        format!(
            "{{\n  \"median_area\": {},\n  \"median_center\": {},\n  \"median_outside\": {},\n  \"localized_fraction\": {},\n  \"broad_fraction\": {},\n  \"quiet_runs\": [{}],\n  \"inspect\": [{}],\n  \"strongest\": {}\n}}\n",
            self.median_area,
            self.median_center,
            self.median_outside,
            self.localized_fraction,
            self.broad_fraction,
            list(&self.quiet_runs),
            list(&self.inspect),
            p(&self.strongest)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Rgba;

    fn seq(n: usize, moving_every: usize) -> Vec<Plate> {
        let mut out = Vec::new();
        let mut p = Plate::filled(64, 36, Rgba::rgb(10, 10, 12));
        for i in 0..n {
            if moving_every > 0 && i % moving_every == 0 && i > 0 {
                // A small bright moving dot in the centre.
                let x = 8 + (i * 3) % 48;
                for yy in 15..21 {
                    for xx in x..x + 4 {
                        let o = ((yy * 64 + xx) * 4) as usize;
                        p.data[o..o + 4].copy_from_slice(&[240, 220, 90, 255]);
                    }
                }
            }
            out.push(p.clone());
        }
        out
    }

    #[test]
    fn samples_are_tenths_of_a_second_and_bounded() {
        // 60 plates at 10 fps = 6 s -> ~60 samples, one per 100 ms.
        let plates = seq(60, 5);
        let rows = samples(&plates, 10.0);
        assert!(
            rows.len() >= 58,
            "one sample per 100 ms, got {}",
            rows.len()
        );
        for r in &rows {
            assert!((0.0..=1.0).contains(&r.area));
            assert!((0.0..=1.0).contains(&r.center));
            assert!((0.0..=1.0).contains(&r.outside));
        }
        // Deterministic.
        assert_eq!(rows, samples(&plates, 10.0));
    }

    #[test]
    fn quiet_runs_and_strongest_separate_still_from_busy() {
        // 6 s of repeated activity followed by 6 s of a still frame (10 fps).
        let mut plates = seq(120, 4);
        let still = Plate::filled(64, 36, Rgba::rgb(10, 10, 12));
        for p in plates.iter_mut().skip(60) {
            *p = still.clone();
        }
        let rows = samples(&plates, 10.0);
        let report = summarize(&rows, 12.0, 0.0, 1.0);
        assert!(
            !report.quiet_runs.is_empty(),
            "still tail should register as a quiet run"
        );
        assert!(report.strongest.peak_area > 0.0);
        assert!(report.median_area >= 0.0 && report.median_area <= 1.0);
        // JSON is parseable as a flat object with the expected keys.
        let json = report.to_json();
        assert!(json.contains("\"quiet_runs\"") && json.contains("\"strongest\""));
    }
}
