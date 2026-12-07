use super::{mask::*, parts::*};
use crate::{json::*, model::*};
use std::collections::BTreeMap;

pub(super) fn reliability(scores: &[f64], enabled: bool) -> Vec<f64> {
    if !enabled || scores.len() < 3 {
        return vec![1.; scores.len()];
    }
    let mut sorted = scores.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = (sorted[(sorted.len() - 1) / 2] + sorted[sorted.len() / 2]) * 0.5;
    scores
        .iter()
        .map(|s| 1. - 0.75 * ((median - s - 0.12) / 0.23).clamp(0., 1.))
        .collect()
}
#[derive(Default)]
struct Stats {
    n: usize,
    sum: [f64; 6],
    min: Option<(f64, usize)>,
    max: Option<(f64, usize)>,
}
impl Stats {
    fn add(&mut self, v: [f64; 6], f: usize) {
        self.n += 1;
        for (s, x) in self.sum.iter_mut().zip(v) {
            *s += x
        }
        if self.min.is_none_or(|(x, _)| v[0] < x) {
            self.min = Some((v[0], f))
        }
        if self.max.is_none_or(|(x, _)| v[5] > x) {
            self.max = Some((v[5], f))
        }
    }
    fn summary(&self, compact: bool) -> J {
        let [iou, coverage, bound, dx, dy, shift] = self.sum.map(|v| v / self.n as f64);
        if compact {
            return obj([
                ("mean_local_iou_pct", J::Num(iou)),
                ("mean_coverage_pct", J::Num(coverage)),
                ("mean_shift_px", J::Num(shift)),
            ]);
        }
        obj([
            ("local_iou_pct", J::Num(iou)),
            ("coverage_pct", J::Num(coverage)),
            ("boundary_err_px", J::Num(bound)),
            ("shift_xy_px", nums([dx, dy])),
            ("shift_px", J::Num(shift)),
        ])
    }
}
#[derive(Default)]
pub struct Report {
    parts: BTreeMap<usize, (Stats, BTreeMap<String, Stats>)>,
    weights: BTreeMap<String, (f64, usize)>,
}
impl Report {
    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        r: &Reference,
        m: &Model,
        w: &World,
        f: usize,
        labels: &[Vec<u8>],
        robust: bool,
        frame_detail: bool,
    ) -> (Vec<(f64, [f64; 2])>, J) {
        let verts: Vec<_> = m.meshes.iter().map(|mesh| mesh.skin(w)).collect();
        let mut panels = vec![];
        let mut frame = BTreeMap::<usize, Stats>::new();
        for p in &r.panels {
            let bits = &p.frames[r.map[f]];
            let mut ids = raster_parts(&m.meshes, &verts, labels, p, r.size);
            for (id, v) in metrics(&ids, &Target::new(bits, r.size), r.size, p.scale, u16::MAX) {
                let (global, per) = self.parts.entry(id).or_default();
                global.add(v, f);
                per.entry(p.name.clone()).or_default().add(v, f);
                if frame_detail {
                    frame.entry(id).or_default().add(v, f)
                }
            }
            for i in &mut ids {
                *i = u8::from(*i != 0)
            }
            let a = packed(&ids);
            panels.push((100. * iou(&a, bits), shift(&a, bits, r.size, p.scale)));
        }
        let weights = reliability(
            &panels.iter().map(|x| x.0 / 100.).collect::<Vec<_>>(),
            robust,
        );
        for (p, w) in r.names().zip(weights) {
            let (s, n) = self.weights.entry(p.into()).or_default();
            *s += w;
            *n += 1;
        }
        let mut summary = obj([]);
        for (id, s) in frame {
            summary[NAMES[id]] = s.summary(false)
        }
        (panels, summary)
    }
    pub fn parts(&self, compact: bool) -> J {
        let mut out = obj([]);
        for (&id, (s, panels)) in &self.parts {
            let mut row = s.summary(true);
            if !compact {
                let (min, f) = s.min.unwrap();
                let (max, k) = s.max.unwrap();
                row["min_local_iou_pct"] = J::Num(min);
                row["min_frame"] = num(f);
                row["max_shift_px"] = J::Num(max);
                row["max_shift_frame"] = num(k);
                row["mean_boundary_err_px"] = J::Num(s.sum[2] / s.n as f64);
                let mut per = obj([]);
                for (p, v) in panels {
                    per[p] = v.summary(true)
                }
                row["per_panel"] = per;
            }
            out[NAMES[id]] = row;
        }
        out
    }
    pub fn reliability(&self) -> J {
        let mut weights = obj([]);
        let mut flagged = vec![];
        for (p, (s, n)) in &self.weights {
            let w = s / *n as f64;
            weights[p] = J::Num(w);
            if w < 0.85 {
                flagged.push(st(p))
            }
        }
        obj([
            ("mean_weights", weights),
            ("low_reliability_panels", arr(flagged)),
        ])
    }
}
