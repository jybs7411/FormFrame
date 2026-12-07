use crate::{json::*, math::V};
use std::collections::BTreeSet;

#[derive(Clone, Debug)]
pub struct KinkEvent {
    pub frame: usize,
    pub time_s: f64,
    pub curvature: f64,
    pub turn_deg: f64,
    pub torsion_deg: f64,
}

#[derive(Clone, Debug)]
pub struct ArcMetrics {
    pub active_frames: usize,
    pub active_window_frames: Option<[usize; 2]>,
    pub total_arc_m: f64,
    pub peak_curvature: f64,
    pub median_curvature: f64,
    pub mean_torsion_deg: f64,
    pub kink_count: usize,
    pub kink_frames: Vec<KinkEvent>,
    pub planarity_rms_m: f64,
    pub planarity_ratio: f64,
    pub plane_normal: [f64; 3],
    pub peak_spacing_m: f64,
    pub median_spacing_m: f64,
    pub peak_to_median_spacing: f64,
    pub uniformity_index: f64,
    pub anticipation_spacing_m: f64,
    pub recovery_spacing_m: f64,
    pub robotic_linear: bool,
}

pub fn median_f64(mut xs: Vec<f64>) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(f64::total_cmp);
    let mid = xs.len() / 2;
    if xs.len() % 2 == 1 {
        xs[mid]
    } else {
        0.5 * (xs[mid - 1] + xs[mid])
    }
}

/// Deterministic cyclic Jacobi eigensolver for a 3x3 symmetric matrix.
/// Returns (eigenvalues descending, corresponding unit eigenvectors).
pub fn jacobi_eigen_3x3(mut a: [[f64; 3]; 3]) -> ([f64; 3], [V; 3]) {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..32 {
        for p in 0..3 {
            for q in (p + 1)..3 {
                let apq = a[p][q];
                if apq.abs() <= 1e-15 {
                    continue;
                }
                let tau = (a[q][q] - a[p][p]) / (2.0 * apq);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;

                let app = a[p][p] - t * apq;
                let aqq = a[q][q] + t * apq;
                a[p][p] = app;
                a[q][q] = aqq;
                a[p][q] = 0.0;
                a[q][p] = 0.0;
                for r in 0..3 {
                    if r != p && r != q {
                        let arp = a[r][p];
                        let arq = a[r][q];
                        a[r][p] = c * arp - s * arq;
                        a[p][r] = a[r][p];
                        a[r][q] = s * arp + c * arq;
                        a[q][r] = a[r][q];
                    }
                    let vrp = v[r][p];
                    let vrq = v[r][q];
                    v[r][p] = c * vrp - s * vrq;
                    v[r][q] = s * vrp + c * vrq;
                }
            }
        }
    }

    let mut pairs = [
        (a[0][0], V(v[0][0], v[1][0], v[2][0]).unit()),
        (a[1][1], V(v[0][1], v[1][1], v[2][1]).unit()),
        (a[2][2], V(v[0][2], v[1][2], v[2][2]).unit()),
    ];
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    (
        [pairs[0].0, pairs[1].0, pairs[2].0],
        [pairs[0].1, pairs[1].1, pairs[2].1],
    )
}

pub fn analyze_trajectory(pts: &[V], fps: f64, exempt: &BTreeSet<usize>) -> ArcMetrics {
    if pts.len() < 2 {
        return ArcMetrics {
            active_frames: 0,
            active_window_frames: None,
            total_arc_m: 0.0,
            peak_curvature: 0.0,
            median_curvature: 0.0,
            mean_torsion_deg: 0.0,
            kink_count: 0,
            kink_frames: vec![],
            planarity_rms_m: 0.0,
            planarity_ratio: 0.0,
            plane_normal: [0.0, 1.0, 0.0],
            peak_spacing_m: 0.0,
            median_spacing_m: 0.0,
            peak_to_median_spacing: 1.0,
            uniformity_index: 1.0,
            anticipation_spacing_m: 0.0,
            recovery_spacing_m: 0.0,
            robotic_linear: false,
        };
    }

    let steps: Vec<f64> = pts.windows(2).map(|w| (w[1] - w[0]).len()).collect();
    let total_arc_m: f64 = steps.iter().sum();
    let mut peak_step_idx = 0usize;
    let mut peak_step = 0.0f64;
    for (k, &ds) in steps.iter().enumerate() {
        if ds > peak_step {
            peak_step = ds;
            peak_step_idx = k;
        }
    }

    let thresh = (0.15 * peak_step).max(0.05 / fps.max(1.0));
    let mut active_lo = peak_step_idx;
    let mut active_hi = peak_step_idx;
    if peak_step > 1e-6 {
        while active_lo > 0 && steps[active_lo - 1] >= thresh {
            active_lo -= 1;
        }
        while active_hi + 1 < steps.len() && steps[active_hi + 1] >= thresh {
            active_hi += 1;
        }
    }
    let active_window_frames = (peak_step > 1e-5).then_some([active_lo, active_hi + 1]);

    // Spacing span includes anticipation and follow-through motion (>= 1.5% of peak step)
    let move_thresh = (0.015 * peak_step).max(1e-4);
    let mut move_lo = peak_step_idx;
    let mut move_hi = peak_step_idx;
    if peak_step > 1e-6 {
        while move_lo > 0 && steps[move_lo - 1] >= move_thresh {
            move_lo -= 1;
        }
        while move_hi + 1 < steps.len() && steps[move_hi + 1] >= move_thresh {
            move_hi += 1;
        }
    }
    let active_steps: Vec<f64> = if peak_step > 1e-5 {
        steps[move_lo..=move_hi].to_vec()
    } else {
        vec![]
    };
    let active_frames = if peak_step > 1e-5 {
        active_hi - active_lo + 2
    } else {
        0
    };

    // Spacing ratio
    let peak_spacing_m = active_steps.iter().copied().fold(0.0f64, f64::max);
    let median_spacing_m = median_f64(active_steps.clone());
    let peak_to_median_spacing = if median_spacing_m > 1e-9 {
        peak_spacing_m / median_spacing_m
    } else {
        1.0
    };
    let uniformity_index = if active_steps.len() >= 2 {
        let mean_s = active_steps.iter().sum::<f64>() / active_steps.len() as f64;
        let var_s = active_steps
            .iter()
            .map(|&s| (s - mean_s).powi(2))
            .sum::<f64>()
            / active_steps.len() as f64;
        if mean_s > 1e-9 {
            (1.0 - var_s.sqrt() / mean_s).clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else {
        1.0
    };

    let rel_peak = peak_step_idx.saturating_sub(move_lo);
    let ant_slice = &active_steps[..rel_peak.max(1).min(active_steps.len())];
    let rec_slice = &active_steps[(rel_peak + 1).min(active_steps.len())..];
    let anticipation_spacing_m = if ant_slice.is_empty() {
        0.0
    } else {
        ant_slice.iter().sum::<f64>() / ant_slice.len() as f64
    };
    let recovery_spacing_m = if rec_slice.is_empty() {
        0.0
    } else {
        rec_slice.iter().sum::<f64>() / rec_slice.len() as f64
    };
    let robotic_linear = total_arc_m > 0.15
        && active_steps.len() >= 5
        && peak_to_median_spacing < 1.25
        && uniformity_index > 0.85;

    // Discrete curvature & torsion
    let mut kappas = vec![0.0; pts.len()];
    let mut turns = vec![0.0; pts.len()];
    let mut torsions = vec![0.0; pts.len()];
    let mut prev_binormal: Option<V> = None;
    let mut active_kappas = Vec::new();
    let mut active_turns = Vec::new();
    let mut torsion_sum = 0.0;
    let mut torsion_count = 0usize;

    for f in 1..pts.len().saturating_sub(1) {
        let u1 = pts[f] - pts[f - 1];
        let u2 = pts[f + 1] - pts[f];
        let l1 = u1.len();
        let l2 = u2.len();
        let l3 = (pts[f + 1] - pts[f - 1]).len();
        if l1 > 1e-4 && l2 > 1e-4 && l3 > 1e-4 {
            let cross = u1.cross(u2);
            let cl = cross.len();
            let kappa = (2.0 * cl) / (l1 * l2 * l3);
            let turn = (u1.unit().dot(u2.unit()))
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            kappas[f] = kappa;
            turns[f] = turn;
            if f >= active_lo && f <= active_hi + 1 {
                active_kappas.push(kappa);
                active_turns.push(turn);
            }
            if cl > 1e-7 * l1 * l2 {
                let b = cross * (1.0 / cl);
                if let Some(pb) = prev_binormal {
                    let tdeg = pb.dot(b).clamp(-1.0, 1.0).acos().to_degrees();
                    torsions[f] = tdeg;
                    if f >= active_lo && f <= active_hi + 1 {
                        torsion_sum += tdeg;
                        torsion_count += 1;
                    }
                }
                prev_binormal = Some(b);
            } else {
                prev_binormal = None;
            }
        } else {
            prev_binormal = None;
        }
    }

    let median_kappa = median_f64(active_kappas.clone());
    let median_turn = median_f64(active_turns);
    let peak_curvature = active_kappas
        .iter()
        .copied()
        .chain(kappas.iter().copied())
        .fold(0.0f64, f64::max);
    let mean_torsion_deg = if torsion_count > 0 {
        torsion_sum / torsion_count as f64
    } else {
        0.0
    };

    let mut kink_frames = Vec::new();
    for f in 1..pts.len().saturating_sub(1) {
        if exempt.contains(&f) {
            continue;
        }
        let l1 = steps[f - 1];
        let l2 = steps[f];
        if l1.min(l2) * fps <= 0.25 {
            continue;
        }
        let turn = turns[f];
        let kappa = kappas[f];
        let torsion = torsions[f];
        let is_kink = (turn > 35.0 && turn > 2.2 * median_turn.max(5.0))
            || (kappa > 3.5 * median_kappa.max(0.5) && turn > 20.0)
            || (torsion > 60.0 && turn > 18.0);
        if is_kink {
            kink_frames.push(KinkEvent {
                frame: f,
                time_s: f as f64 / fps,
                curvature: kappa,
                turn_deg: turn,
                torsion_deg: torsion,
            });
        }
    }
    let kink_count = kink_frames.len();
    kink_frames.sort_by(|a, b| {
        (b.turn_deg + b.curvature * 2.0)
            .total_cmp(&(a.turn_deg + a.curvature * 2.0))
            .then(a.frame.cmp(&b.frame))
    });
    kink_frames.truncate(8);

    // Swing planarity (PCA over active window)
    let pca_slice = if let Some([lo, hi]) = active_window_frames {
        if hi + 1 - lo >= 4 { &pts[lo..=hi] } else { pts }
    } else {
        pts
    };
    let (planarity_rms_m, planarity_ratio, plane_normal) = if pca_slice.len() >= 3 {
        let mut mean = V::default();
        for &p in pca_slice {
            mean = mean + p;
        }
        mean = mean * (1.0 / pca_slice.len() as f64);
        let mut cov = [[0.0; 3]; 3];
        for &p in pca_slice {
            let d = p - mean;
            let a = d.a();
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += a[r] * a[c];
                }
            }
        }
        let n_inv = 1.0 / pca_slice.len() as f64;
        for row in &mut cov {
            for cell in row {
                *cell *= n_inv;
            }
        }
        let (evals, evecs) = jacobi_eigen_3x3(cov);
        let rms = evals[2].max(0.0).sqrt();
        let major = evals[0].max(1e-12).sqrt();
        (rms, rms / major, evecs[2].a())
    } else {
        (0.0, 0.0, [0.0, 1.0, 0.0])
    };

    ArcMetrics {
        active_frames,
        active_window_frames,
        total_arc_m,
        peak_curvature,
        median_curvature: median_kappa,
        mean_torsion_deg,
        kink_count,
        kink_frames,
        planarity_rms_m,
        planarity_ratio,
        plane_normal,
        peak_spacing_m,
        median_spacing_m,
        peak_to_median_spacing,
        uniformity_index,
        anticipation_spacing_m,
        recovery_spacing_m,
        robotic_linear,
    }
}

impl ArcMetrics {
    pub fn to_json(&self) -> J {
        let mut o = obj([
            ("active_frames", num(self.active_frames)),
            (
                "active_window_frames",
                self.active_window_frames
                    .map_or(J::Null, |[a, b]| arr([num(a), num(b)])),
            ),
            ("total_arc_m", J::Num(self.total_arc_m)),
            ("peak_curvature", J::Num(self.peak_curvature)),
            ("median_curvature", J::Num(self.median_curvature)),
            ("mean_torsion_deg", J::Num(self.mean_torsion_deg)),
            ("kink_count", num(self.kink_count)),
            ("planarity_rms_m", J::Num(self.planarity_rms_m)),
            ("planarity_ratio", J::Num(self.planarity_ratio)),
            ("plane_normal", nums(self.plane_normal)),
            ("peak_spacing_m", J::Num(self.peak_spacing_m)),
            ("median_spacing_m", J::Num(self.median_spacing_m)),
            (
                "peak_to_median_spacing",
                J::Num(self.peak_to_median_spacing),
            ),
            ("uniformity_index", J::Num(self.uniformity_index)),
            (
                "anticipation_spacing_m",
                J::Num(self.anticipation_spacing_m),
            ),
            ("recovery_spacing_m", J::Num(self.recovery_spacing_m)),
            ("robotic_linear", J::Bool(self.robotic_linear)),
        ]);
        if !self.kink_frames.is_empty() {
            o["kink_frames"] = arr(self.kink_frames.iter().map(|k| {
                obj([
                    ("frame", num(k.frame)),
                    ("time_s", J::Num(k.time_s)),
                    ("curvature", J::Num(k.curvature)),
                    ("turn_deg", J::Num(k.turn_deg)),
                    ("torsion_deg", J::Num(k.torsion_deg)),
                ])
            }));
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn planar_arc_has_zero_kinks_and_low_planarity_rms() {
        let fps = 30.0;
        let pts: Vec<V> = (0..=30)
            .map(|i| {
                let u = i as f64 / 30.0;
                // Smooth ease-in-out S-curve angle
                let s = 3.0 * u * u - 2.0 * u * u * u;
                let a = s * PI;
                V(a.cos(), 1.0, a.sin())
            })
            .collect();
        let m = analyze_trajectory(&pts, fps, &BTreeSet::new());
        assert!(m.planarity_rms_m < 1e-6, "rms={}", m.planarity_rms_m);
        assert_eq!(m.kink_count, 0);
        assert!(!m.robotic_linear);
        assert!(m.peak_to_median_spacing > 1.3);
    }

    #[test]
    fn kink_detection_and_hitstop_exemption() {
        let fps = 30.0;
        let mut pts: Vec<V> = (0..=20).map(|i| V(i as f64 * 0.08, 1.0, 0.0)).collect();
        // Abrupt 90-deg upward kink at frame 10
        for (i, pt) in pts.iter_mut().enumerate().skip(11) {
            *pt = V(10.0 * 0.08, 1.0 + (i - 10) as f64 * 0.08, 0.0);
        }
        let res = analyze_trajectory(&pts, fps, &BTreeSet::new());
        assert!(res.kink_count >= 1);
        assert!(res.kink_frames.iter().any(|k| k.frame == 10));

        let mut exempt = BTreeSet::new();
        exempt.insert(10);
        let ex_res = analyze_trajectory(&pts, fps, &exempt);
        assert!(!ex_res.kink_frames.iter().any(|k| k.frame == 10));
    }

    #[test]
    fn constant_speed_vs_easing_spacing() {
        let fps = 30.0;
        let robotic: Vec<V> = (0..=24)
            .map(|i| V(i as f64 / 24.0 * 2.0, 1.0, 0.0))
            .collect();
        let eased: Vec<V> = (0..=24)
            .map(|i| {
                let u = i as f64 / 24.0;
                let s = u * u * u * (u * (u * 6.0 - 15.0) + 10.0);
                V(s * 2.0, 1.0, 0.0)
            })
            .collect();
        let r = analyze_trajectory(&robotic, fps, &BTreeSet::new());
        let e = analyze_trajectory(&eased, fps, &BTreeSet::new());
        assert!(r.robotic_linear);
        assert!(r.uniformity_index > 0.95);
        assert!(r.peak_to_median_spacing < 1.1);
        assert!(!e.robotic_linear);
        assert!(
            e.peak_to_median_spacing > 1.45,
            "ratio={}",
            e.peak_to_median_spacing
        );
    }
}
