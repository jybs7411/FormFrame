use super::mask::{Reference, moments};
use crate::math::*;

pub(super) struct Hull {
    origin: V,
    cell: f64,
    res: usize,
    bits: Vec<u64>,
    pub centroid: V,
}
impl Hull {
    pub fn build(
        r: &Reference,
        masks: &[&[u64]],
        weights: &[f64],
        center: V,
        span: f64,
        res: usize,
    ) -> Option<Self> {
        if r.panels.len() < 2 {
            return None;
        }
        let outlier = weights
            .iter()
            .enumerate()
            .filter(|(_, w)| **w < 0.5)
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(k, _)| k);
        let panels: Vec<_> = r
            .panels
            .iter()
            .enumerate()
            .filter(|(k, _)| r.panels.len() < 3 || Some(*k) != outlier)
            .map(|(k, p)| (p, masks[k]))
            .collect();
        let observations = panels
            .iter()
            .filter_map(|(p, b)| {
                let xy = moments(b, r.size)?.0;
                Some((p.p, Some((xy[0], xy[1], 1.))))
            })
            .collect::<Vec<_>>();
        let center = crate::multiview::solve(&observations).map_or(center, |v| v.0);
        let mut h = Self {
            origin: center - V(1., 1., 1.) * (span * 0.5),
            cell: span / res as f64,
            res,
            bits: vec![0; (res * res * res).div_ceil(64)],
            centroid: V::default(),
        };
        let mut count = 0;
        for i in 0..res * res * res {
            let v = h.point(i);
            if panels.iter().all(|(p, bits)| {
                projected(&p.p, v).is_some_and(|(x, y, _)| {
                    let [x0, y0, x1, y1] = p.viewport;
                    if x < x0 as f64 || x >= x1 as f64 || y < y0 as f64 || y >= y1 as f64 {
                        return false;
                    }
                    let k = y as usize * r.size + x as usize;
                    bits[k / 64] & (1 << (k % 64)) != 0
                })
            }) {
                h.bits[i / 64] |= 1 << (i % 64);
                h.centroid = h.centroid + v;
                count += 1;
            }
        }
        if count == 0 {
            return None;
        }
        h.centroid = h.centroid * (1. / count as f64);
        Some(h)
    }
    fn point(&self, i: usize) -> V {
        let r = self.res;
        self.origin
            + V(
                (i % r) as f64 + 0.5,
                ((i / r) % r) as f64 + 0.5,
                (i / r / r) as f64 + 0.5,
            ) * self.cell
    }
    pub fn targets(
        &self,
        verts: &[Vec<V>],
        base: V,
        tip: V,
        reach: f64,
        side: V,
        missing: impl Fn(V) -> usize,
    ) -> Vec<V> {
        let r = self.res as isize;
        let mut explained = vec![0u64; self.bits.len()];
        for &v in verts.iter().flatten() {
            let [x, y, z] = ((v - self.origin) * (1. / self.cell))
                .a()
                .map(|a| a.floor() as isize);
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (x, y, z) = (x + dx, y + dy, z + dz);
                        if [x, y, z].iter().all(|a| (0..r).contains(a)) {
                            let i = (x + r * (y + r * z)) as usize;
                            explained[i / 64] |= 1 << (i % 64);
                        }
                    }
                }
            }
        }
        let mut points = vec![];
        for (j, (&bits, used)) in self.bits.iter().zip(explained).enumerate() {
            let mut word = bits & !used;
            while word != 0 {
                let i = j * 64 + word.trailing_zeros() as usize;
                word &= word - 1;
                let p = self.point(i);
                let d = p - base;
                let len = d.len();
                if len > reach * 1.05 || len < reach * 0.45 || d.dot(side) < -reach * 0.4 {
                    continue;
                }
                let unseen = missing(p);
                if unseen == 0 {
                    continue;
                }
                let priority = 0.45 * reach * unseen as f64
                    + len
                    + 0.25 * d.dot(side)
                    + 0.15 * (p - tip).len();
                points.push((priority, p))
            }
        }
        points.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let mut centers = vec![];
        for &(_, p) in &points {
            if centers.iter().any(|&q| (p - q).len() < reach * 0.42) {
                continue;
            }
            let mut sum = V::default();
            let mut n = 0;
            for &(_, q) in &points {
                if (p - q).len() < self.cell * 2.5 {
                    sum = sum + q;
                    n += 1
                }
            }
            centers.push(sum * (1. / n as f64));
            if centers.len() == 8 {
                break;
            }
        }
        centers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::silhouette::mask::{Panel, packed};
    #[test]
    fn visual_hull_recovers_3d_centroid_and_extremity() {
        let mut panels = vec![];
        // Three orthographic views of a cube with a narrow extension on +X.
        for (horizontal, vertical) in [(0, 1), (2, 1), (0, 2)] {
            let mut p = [[0.; 4]; 3];
            p[0][horizontal] = 24.;
            p[1][vertical] = 24.;
            p[0][3] = 32.;
            p[1][3] = 32.;
            p[2][3] = 1.;
            let mut mask = vec![0; 64 * 64];
            for y in 0..64 {
                for x in 0..64 {
                    let u = (x as f64 + 0.5 - 32.) / 24.;
                    let v = (y as f64 + 0.5 - 32.) / 24.;
                    if (u.abs() < 0.5 && v.abs() < 0.5)
                        || (horizontal == 0 && (0.5..1.1).contains(&u) && v.abs() < 0.17)
                    {
                        mask[y * 64 + x] = 1
                    }
                }
            }
            panels.push(Panel {
                name: String::new(),
                p,
                viewport: [0, 0, 64, 64],
                scale: (1., 1.),
                frames: vec![packed(&mask)],
            });
        }
        let r = Reference {
            panels,
            map: vec![0],
            size: 64,
            sources: vec![0],
        };
        let masks = r
            .panels
            .iter()
            .map(|p| p.frames[0].as_slice())
            .collect::<Vec<_>>();
        let h = Hull::build(&r, &masks, &[1.; 3], V::default(), 2.6, 48).unwrap();
        assert!((h.centroid - V(0.05, 0., 0.)).len() < 0.06);
        let goals = h.targets(
            &[vec![V(0.5, 0., 0.)]],
            V(0.45, 0., 0.),
            V(0.45, -0.5, 0.),
            0.65,
            V(1., 0., 0.),
            |_| 1,
        );
        assert!(goals.iter().any(|p| (*p - V(1.05, 0., 0.)).len() < 0.16));
    }
}
