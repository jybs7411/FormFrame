use super::parts::Anatomy;
use crate::{R, fail, json::*, math::*, model::*};
use std::collections::BTreeSet;

pub fn feet(
    m: &Model,
    poses: &mut [Vec<Tr>],
    anatomy: &Anatomy,
    fps: f64,
    height: f64,
    floor: f64,
    qa: &J,
) -> R<usize> {
    let rest = m.world(&m.rest);
    let rest_floor = crate::motion::lowest(m, &rest);
    let mut locks = vec![Vec::new(); poses.len()];
    let explicit = qa["feet"]
        .list()?
        .iter()
        .filter(|f| f["contacts"].items().is_ok_and(|v| !v.is_empty()))
        .map(|f| m.id(f["bone"].s()?))
        .collect::<R<BTreeSet<_>>>()?;
    for &c in &m.order {
        if explicit.contains(&c) {
            continue;
        }
        let name = m.names[c].to_lowercase();
        if !(6..12).contains(&anatomy.bones[c])
            || !["foot", "paw", "ankle"].iter().any(|w| name.contains(w))
        {
            continue;
        }
        let Some(b) = m.parent[c] else { continue };
        let Some(a) = m.parent[b] else { continue };
        if anatomy.bones[a] != anatomy.bones[c] {
            continue;
        }
        let points: Vec<_> = poses.iter().map(|p| m.world(p)[c].1).collect();
        let sole = floor + (rest[c].1.1 - rest_floor).max(0.);
        let slow = |a: V, b: V| (a.0 - b.0).hypot(a.2 - b.2) * fps <= 0.45 * height;
        let grounded = |i: usize| {
            points[i].1 <= sole + 0.04 * height && (i == 0 || slow(points[i - 1], points[i]))
        };
        let mut i = 0;
        while i < points.len() {
            if !grounded(i) {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < points.len() && grounded(i) {
                i += 1
            }
            if i - start < 2 {
                continue;
            }
            let coord = |axis: usize| {
                let mut v: Vec<_> = points[start..i].iter().map(|v| v.a()[axis]).collect();
                v.sort_unstable_by(f64::total_cmp);
                (v[v.len() / 2] + v[(v.len() - 1) / 2]) * 0.5
            };
            let anchor = V(coord(0), coord(1).max(sole), coord(2));
            for f in start..i {
                let edge = (f == start && start > 0) || (f + 1 == i && i < points.len());
                locks[f].push((
                    [a, b, c],
                    if edge {
                        points[f].lerp(anchor, 0.5)
                    } else {
                        anchor
                    },
                ));
            }
        }
    }
    let mut count = 0;
    for (pose, goals) in poses.iter_mut().zip(locks) {
        if goals.is_empty() {
            continue;
        }
        let lift = (floor - crate::motion::lowest(m, &m.world(pose))).max(0.);
        for &i in &m.order {
            if m.parent[i].is_none() {
                pose[i].t.1 += lift
            }
        }
        for (chain, goal) in goals {
            crate::kinematics::ik(m, pose, chain, goal, V(0., 0., 1.), false);
            count += 1
        }
    }
    Ok(count)
}

pub(super) struct Limit {
    pub bone: usize,
    lo: f64,
    hi: f64,
    hinge: Option<V>,
}
impl Limit {
    pub fn apply(&self, m: &Model, pose: &mut [Tr]) {
        let i = self.bone;
        if let Some(axis) = self.hinge {
            let delta = m.rest[i].q.inv() * pose[i].q;
            let delta = if delta.1 < 0. {
                Q(-delta.0, -delta.1)
            } else {
                delta
            };
            let bend = (2. * delta.0.dot(axis).atan2(delta.1))
                .to_degrees()
                .clamp(self.lo, self.hi);
            pose[i].q = (m.rest[i].q * crate::kinematics::axis(axis, bend)).unit()
        } else {
            crate::constraints::limit(m, pose, i, self.lo, self.hi)
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn limits(
    m: &Model,
    j: &J,
    cfg: &J,
    c: &Clip,
    chosen: &BTreeSet<usize>,
    anatomy: &Anatomy,
    root: usize,
    rest: &World,
    direct: bool,
) -> R<Vec<Limit>> {
    let mut limits = Vec::new();
    let rules = if cfg["limits"] != J::Null {
        &cfg["limits"]
    } else {
        &c.qa["limits"]
    };
    for l in rules.list()? {
        let (lo, hi) = (l["min_deg"].opt_f(0.)?, l["max_deg"].f()?);
        if !(0. <= lo && lo <= hi && hi <= 180.) {
            return fail("invalid joint limits");
        }
        let bone = m.id(l["bone"].s()?)?;
        limits.push(Limit {
            bone,
            lo,
            hi,
            hinge: None,
        });
    }
    if rules == &J::Null
        && (j["auto_limits"] == J::Bool(true) || direct && j["auto_limits"] == J::Null)
    {
        for &i in chosen {
            if i == root {
                continue;
            }
            let name = m.names[i].to_ascii_lowercase();
            let angle = if [
                "elbow", "forearm", "knee", "calf", "shin", "lowerarm", "lowerleg",
            ]
            .iter()
            .any(|w| name.contains(w))
            {
                145.
            } else if ["wrist", "ankle", "foot", "paw", "hand"]
                .iter()
                .any(|w| name.contains(w))
            {
                70.
            } else if (4..12).contains(&anatomy.bones[i]) || name.contains("shoulder") {
                155.
            } else if (1..=3).contains(&anatomy.bones[i]) {
                75.
            } else {
                continue;
            };
            let hinge = if angle == 145. {
                m.parent[i]
                    .zip(m.order.iter().copied().find(|&k| m.parent[k] == Some(i)))
                    .and_then(|(a, c)| {
                        let upper = (rest[i].1 - rest[a].1).unit();
                        let lower = (rest[c].1 - rest[i].1).unit();
                        let mut axis = upper.cross(lower);
                        // On a straight bind chain the bend plane is ambiguous. Use the bilateral
                        // stance for knees and the torso forward direction for elbows.
                        if axis.len() < 0.05 {
                            let lateral = rest[a].1 - rest[root].1;
                            let outward = V(lateral.0, 0., lateral.2).unit();
                            let forward = if side(&name) == Some(false) {
                                -outward
                            } else {
                                outward
                            }
                            .cross(V::Y);
                            axis = lower.cross(if anatomy.bones[i] < 6 {
                                forward
                            } else {
                                -forward
                            });
                        }
                        (axis.len() > 1e-6).then(|| rest[i].inv_dir(axis).unit())
                    })
            } else {
                None
            };
            limits.push(Limit {
                bone: i,
                lo: 0.,
                hi: angle,
                hinge,
            });
        }
    }
    Ok(limits)
}
