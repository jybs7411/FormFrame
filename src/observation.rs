use crate::{R, fail, json::*, math::*, timeline::median, tracks::Tracks};

fn lengths(tracks: &Tracks) -> Vec<(&[V], &[V], f64)> {
    let mut pairs = vec![];
    for side in ["L", "R"] {
        for (a, b) in [
            ("shoulder", "elbow"),
            ("elbow", "wrist"),
            ("hip", "knee"),
            ("knee", "ankle"),
            ("shoulder", "hip"),
        ] {
            pairs.push((format!("{a}.{side}"), format!("{b}.{side}")))
        }
    }
    for end in ["front", "back"] {
        for side in ["left", "right"] {
            for (a, b) in [("thai", "knee"), ("knee", "paw")] {
                pairs.push((format!("{end}_{side}_{a}"), format!("{end}_{side}_{b}")))
            }
        }
    }
    pairs
        .into_iter()
        .filter_map(|(a, b)| {
            let a = tracks.get(&a)?;
            let b = tracks.get(&b)?;
            let typical = median(
                a.iter()
                    .zip(b)
                    .map(|(a, b)| (*a - *b).len())
                    .filter(|l| *l > 1e-8)
                    .collect(),
            )?;
            Some((a.as_slice(), b.as_slice(), typical))
        })
        .collect()
}
// Only trim bad leading/trailing observations. Internal gaps stay on the source clock.
pub fn reliable(tracks: &Tracks, n: usize, fps: f64) -> R<[usize; 2]> {
    let animal = tracks.contains_key("front_left_paw");
    let lengths = lengths(tracks);
    let ok: Vec<_> = (0..n)
        .map(|f| {
            let valid = tracks.values().filter(|v| v[f].len().is_finite()).count();
            let matches = lengths
                .iter()
                .filter(|(a, b, typ)| {
                    (((a[f] - b[f]).len() / typ) - 1.).abs() < if animal { 0.42 } else { 0.32 }
                })
                .count();
            valid * 2 >= tracks.len()
                && if animal {
                    matches * 2 >= lengths.len()
                } else {
                    matches * 3 >= lengths.len() * 2
                }
        })
        .collect();
    let span = ((fps * 0.16).round() as usize).clamp(1, n);
    let mut runs = ok
        .windows(span)
        .enumerate()
        .filter(|(_, k)| k.iter().all(|b| *b))
        .map(|(i, _)| i);
    let first = runs
        .next()
        .ok_or("no sustained reliable tracking; check cameras, joint schema and observations")?;
    Ok([first, runs.next_back().unwrap_or(first) + span - 1])
}
pub fn extent(tracks: &Tracks, axis: usize) -> Option<f64> {
    let n = tracks.values().next()?.len();
    median(
        (0..n)
            .map(|i| {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for v in tracks.values() {
                    let x = v[i].a()[axis];
                    if x.is_finite() {
                        lo = lo.min(x);
                        hi = hi.max(x)
                    }
                }
                hi - lo
            })
            .filter(|x| *x > 1e-8)
            .collect(),
    )
}
pub fn event(
    tracks: &Tracks,
    span: [usize; 2],
    fps: f64,
    j: &J,
    lead: usize,
) -> R<(usize, usize, J)> {
    let [a, b] = span;
    if b < a + 2 {
        return fail("game timing requires at least three reliable source frames");
    }
    let specified = j["event_joint"].s().ok();
    let mut candidates = vec![];
    let ankles = tracks
        .keys()
        .any(|k| k.contains("wrist") || k.ends_with("_paw"));
    let root = |f| {
        let mut sum = V::default();
        let mut n = 0;
        for k in ["hip.L", "hip.R", "back_left_thai", "back_right_thai"] {
            if let Some(p) = tracks.get(k) {
                sum = sum + p[f];
                n += 1
            }
        }
        if n > 0 { sum * (1. / n as f64) } else { sum }
    };
    for (name, p) in tracks {
        if specified.map_or(
            ankles
                && !(name.starts_with("wrist.")
                    || name.starts_with("ankle.")
                    || name.ends_with("_paw")),
            |s| s != name,
        ) {
            continue;
        }
        let rad = ((fps * 0.07).round() as usize).clamp(1, 4);
        let speed: Vec<_> = (a..=b)
            .map(|f| {
                let i = f.saturating_sub(rad).max(a);
                let k = (f + rad).min(b);
                ((p[k] - root(k)) - (p[i] - root(i))).len() * fps / (k - i).max(1) as f64
            })
            .collect();
        let Some((off, &peak)) = speed
            .iter()
            .enumerate()
            .skip(lead)
            .take((b - a).saturating_sub(lead))
            .filter(|(_, v)| v.is_finite())
            .max_by(|a, b| a.1.total_cmp(b.1))
        else {
            continue;
        };
        let baseline = median(speed.clone()).unwrap_or(0.);
        candidates.push((peak - baseline, peak, off, speed, name))
    }
    let Some((prominence, peak, k, speed, name)) =
        candidates.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))
    else {
        return fail("no observed event joint; supply event_joint or explicit retime");
    };
    if peak < 1e-8 {
        return fail("motion has no identifiable movement peak; supply explicit source timing");
    }
    let mut start = k;
    while start > 0 && speed[start - 1] > peak * 0.2 {
        start -= 1
    }
    let settle = ((fps * 0.12).round() as usize).max(1);
    let tell = a + start.saturating_sub(settle);
    Ok((
        tell.min(a + k - 1),
        a + k,
        obj([
            ("joint", st(name)),
            ("source_peak", num(a + k)),
            ("source_onset", num(tell)),
            (
                "peak_to_median_ratio",
                J::Num(peak / (peak - prominence).max(1e-9)),
            ),
        ]),
    ))
}
