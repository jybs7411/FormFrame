use super::{
    mask::*,
    parts::*,
    raster::{Partition, Subtree},
    report::reliability,
};
use crate::{R, math::*, model::*};
use std::collections::{BTreeMap, BTreeSet};
fn angle(q: Q) -> f64 {
    2. * q.1.abs().min(1.).acos()
}
pub(super) struct Symmetry {
    pub(super) pairs: Vec<(usize, usize, V)>,
    pub(super) torso: Vec<usize>,
    forward: V,
}
impl Symmetry {
    pub(super) fn new(m: &Model, joints: &BTreeSet<usize>, rest: &World, root: usize) -> Self {
        let mut named = BTreeMap::<String, [Option<usize>; 2]>::new();
        let mut torso = vec![root];
        for &i in joints {
            let name = m.names[i].to_ascii_lowercase();
            if i != root
                && ["spine", "torso", "chest", "back_middle"]
                    .iter()
                    .any(|s| name.contains(s))
            {
                torso.push(i)
            }
            if let Some(left) = side(&name) {
                let key = name
                    .replace("left", "@")
                    .replace("right", "@")
                    .split(|c: char| !c.is_alphanumeric() && c != '@')
                    .map(|t| match t {
                        "l" | "r" | "lf" | "rt" => "@",
                        _ => t,
                    })
                    .collect::<Vec<_>>()
                    .join(".");
                named.entry(key).or_default()[usize::from(!left)] = Some(i);
            }
        }
        let pairs: Vec<_> = named
            .values()
            .filter_map(|p| {
                let [Some(l), Some(r)] = *p else { return None };
                let d = rest[l].1 - rest[r].1;
                let axis = V(d.0, 0., d.2);
                (axis.len() > 1e-6).then(|| (l, r, rest[root].inv_dir(axis.unit()).unit()))
            })
            .collect();
        let forward = pairs
            .first()
            .map_or(V(0., 0., 1.), |p| rest[root].dir(p.2).cross(V::Y).unit());
        Self {
            pairs,
            torso,
            forward,
        }
    }
    pub(super) fn margins<'a>(
        &'a self,
        w: &'a World,
        root: usize,
    ) -> impl Iterator<Item = (usize, usize, f64)> + 'a {
        self.pairs
            .iter()
            .map(move |&(l, r, v)| (l, r, (w[l].1 - w[r].1).dot(w[root].dir(v).unit())))
    }
    pub(super) fn roll(&self, w: &World, rest: &World, i: usize) -> f64 {
        let q = w[i].decomp().q * rest[i].decomp().q.inv();
        2. * q.0.dot(self.forward).atan2(q.1)
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    Root,
    Pose,
    Combined,
    Tail,
}
pub(super) struct Solver<'a> {
    pub partitions: BTreeMap<usize, Partition>,
    pub direct: bool,
    pub hull_res: Option<usize>,
    pub hull_hits: &'a std::sync::atomic::AtomicUsize,
    pub(super) m: &'a Model,
    pub(super) c: &'a Clip,
    pub(super) reference: &'a Reference,
    pub(super) meshes: &'a [Mesh],
    pub(super) bones: Vec<usize>,
    pub(super) root: usize,
    pub(super) fit_root: bool,
    pub(super) stage: Stage,
    pub(super) tail: &'a [usize],
    pub(super) tail_smooth: f64,
    pub(super) anatomy: &'a Anatomy,
    pub(super) labels: Vec<Vec<u8>>,
    pub(super) affected: &'a [u16],
    pub(super) chains: &'a [[usize; 3]],
    pub(super) robust: bool,
    pub(super) symmetry: &'a Symmetry,
    pub(super) symmetry_weight: f64,
    pub(super) guidance: Option<&'a crate::quality::Fidelity>,
    pub(super) kp_weight: f64,
    pub(super) kp_min_conf: f64,
    pub(super) rest: &'a World,
    pub(super) step: f64,
    pub(super) max: f64,
    pub(super) regularize: f64,
    pub(super) limits: &'a [super::stabilize::Limit],
    pub(super) fps: f64,
}
impl Solver<'_> {
    fn hull_targets(
        &self,
        h: &super::hull::Hull,
        w: &World,
        chain: [usize; 3],
        reach: f64,
    ) -> Vec<V> {
        let [a, _, c] = chain;
        let size = self.reference.size;

        let verts = self.meshes.iter().map(|m| m.skin(w)).collect::<Vec<_>>();
        let lateral = w[a].1 - w[self.root].1;
        let side = V(lateral.0, 0., lateral.2).unit();
        let masks: Vec<_> = self
            .reference
            .panels
            .iter()
            .map(|p| raster(self.meshes, &verts, &p.p, size, p.viewport))
            .collect();
        let missing = |v| {
            self.reference
                .panels
                .iter()
                .zip(&masks)
                .filter(|(panel, mask)| {
                    projected(&panel.p, v).is_some_and(|(x, y, _)| {
                        x >= 0.
                            && y >= 0.
                            && x < size as f64
                            && y < size as f64
                            && mask[y as usize * size + x as usize] == 0
                    })
                })
                .count()
        };
        h.targets(&verts, w[a].1, w[c].1, reach, side, missing)
    }

    fn mask_score(
        &self,
        w: &World,
        affected: u16,
        cache: Option<&Subtree>,
        targets: &[Target],
        weights: &[f64],
        tail_windows: &[[usize; 4]],
    ) -> f64 {
        let size = self.reference.size;
        let verts: Vec<_> = cache.map_or_else(
            || self.meshes.iter().map(|m| m.skin(w)).collect(),
            |c| c.skin(self.meshes, w),
        );
        let mut score = 0.;
        for (k, ((panel, target), weight)) in self
            .reference
            .panels
            .iter()
            .zip(targets)
            .zip(weights)
            .enumerate()
        {
            let mut mask;
            let mut global_weight = 1.;
            let (mut local, mut total) = (0., 0.);
            if affected != 0 {
                mask = if let Some(c) = cache {
                    c.render(k, &verts, panel, size)
                } else {
                    raster_parts(self.meshes, &verts, &self.labels, panel, size)
                };
                let measures = metrics(&mask, target, size, panel.scale, affected);
                // Scale relative weights before summation, including very large user weights.
                let scale = measures
                    .iter()
                    .map(|(id, _)| self.anatomy.weights[*id])
                    .fold(1., f64::max);
                global_weight = 1. / scale;
                for (id, v) in measures {
                    let w = self.anatomy.weights[id] / scale;
                    local += w * (0.8 * v[0] + 0.2 * v[1]) / 100.;
                    total += w;
                }
                if self.direct {
                    local *= 0.12;
                    total *= 0.12;
                }
                for v in &mut mask {
                    *v = u8::from(*v != 0)
                }
            } else {
                mask = raster(self.meshes, &verts, &panel.p, size, panel.viewport)
            }
            let global = if let Some(&region) = tail_windows.get(k) {
                let dist = dist_map(&mask, size);
                // The fixed chain window keeps a curled or occluded tail anchored to its reference.
                local *= 0.08;
                total *= 0.08;
                0.65 * target.region_score(&mask, &dist, size, [0, 0, size, size])
                    + 0.35 * target.region_score(&mask, &dist, size, region)
            } else {
                target.score(&mask, size)
            };
            score += weight * (global * global_weight + local) / (global_weight + total);
        }
        score / weights.iter().sum::<f64>()
    }

    pub(super) fn sweep(
        &self,
        f: usize,
        pose: &mut [Tr],
        step: f64,
        neighbors: &[&[Tr]],
        seed: Option<&[Tr]>,
        velocity: Option<&[Tr]>,
    ) -> R<()> {
        let t = f as f64 / self.fps;
        let original = self.c.pose(self.m, t);
        let targets: Vec<_> = self
            .reference
            .panels
            .iter()
            .map(|p| Target::new(&p.frames[self.reference.map[f]], self.reference.size))
            .collect();
        let size = self.reference.size;
        let baseline = self
            .reference
            .masks(self.meshes, &self.c.world_pose(self.m, t, pose));
        let weights = reliability(
            &baseline
                .iter()
                .zip(&self.reference.panels)
                .map(|(mask, p)| iou(&packed(mask), &p.frames[self.reference.map[f]]))
                .collect::<Vec<_>>(),
            self.robust,
        );
        // Keep the tail search window fixed while comparing candidates in this sweep.
        let tail_windows = if self.stage == Stage::Tail {
            let w = self.c.world_pose(self.m, t, pose);
            self.reference
                .panels
                .iter()
                .map(|panel| {
                    let pad = (size / 10).max(4) as f64;
                    let mut region = [size, size, 0, 0];
                    for &i in self.tail {
                        if let Some((x, y, _)) = projected(&panel.p, w[i].1) {
                            region[0] = region[0].min((x - pad) as usize);
                            region[1] = region[1].min((y - pad) as usize);
                            region[2] = region[2].max(((x + pad) as usize).min(size));
                            region[3] = region[3].max(((y + pad) as usize).min(size));
                        }
                    }
                    region
                })
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        // Precompute torso-occlusion flags so occluded limbs retain strong 2D keypoint guidance.
        let mut occluded = vec![false; self.m.names.len()];
        if self.guidance.is_some() && self.kp_weight > 0. {
            let w0 = self.c.world_pose(self.m, t, pose);
            let torso_ids: Vec<usize> = self
                .m
                .order
                .iter()
                .copied()
                .filter(|&i| matches!(self.anatomy.bones[i], 1 | 2))
                .collect();
            let limb_ids: Vec<usize> = self
                .m
                .order
                .iter()
                .copied()
                .filter(|&i| (4..12).contains(&self.anatomy.bones[i]))
                .collect();
            let pad = (size as f64 * 0.06).max(3.0);
            for panel in &self.reference.panels {
                let mut x_lo = f64::INFINITY;
                let mut x_hi = f64::NEG_INFINITY;
                let mut y_lo = f64::INFINITY;
                let mut y_hi = f64::NEG_INFINITY;
                let mut has_torso = false;
                for &ti in &torso_ids {
                    if let Some((px, py, _)) = projected(&panel.p, w0[ti].1) {
                        x_lo = x_lo.min(px);
                        x_hi = x_hi.max(px);
                        y_lo = y_lo.min(py);
                        y_hi = y_hi.max(py);
                        has_torso = true;
                    }
                }
                if !has_torso {
                    continue;
                }
                x_lo -= pad;
                x_hi += pad;
                y_lo -= pad;
                y_hi += pad;
                for &li in &limb_ids {
                    if let Some((px, py, _)) = projected(&panel.p, w0[li].1)
                        && px >= x_lo
                        && px <= x_hi
                        && py >= y_lo
                        && py <= y_hi
                    {
                        occluded[li] = true;
                    }
                }
            }
        }
        let eval = |p: &[Tr], affected: u16, cache: Option<&Subtree>| -> R<f64> {
            let w = self.c.world_pose(self.m, t, p);
            let mut score = self.mask_score(&w, affected, cache, &targets, &weights, &tail_windows);
            let trans = (p[self.root].t - original[self.root].t) * (1. / self.step);
            let mut cost = if self.direct { 0. } else { trans.dot(trans) };
            for &i in &self.bones {
                let d = original[i].q.inv() * p[i].q;
                if !self.direct {
                    cost += angle(d).powi(2);
                }
                for other in neighbors {
                    cost += 0.25 * angle(other[i].q.inv() * d).powi(2);
                }
            }
            for other in neighbors {
                let jump = trans - other[self.root].t * (1. / self.step);
                cost += 0.25 * jump.dot(jump);
            }
            score -= self.regularize * cost;
            if let Some(g) = self.guidance
                && self.kp_weight > 0.
            {
                score -= self.kp_weight
                    * g.soft_anchor_loss(f, &w, Some(&occluded), self.kp_min_conf)?;
            }
            if self.symmetry_weight > 0. {
                let mut penalty = self
                    .symmetry
                    .margins(&w, self.root)
                    .map(|(_, _, d)| (-d / self.step).max(0.))
                    .sum::<f64>();
                for &i in &self.symmetry.torso {
                    let roll = self.symmetry.roll(&w, self.rest, i);
                    penalty += (roll.sin().atan2(roll.cos()).abs() - 60_f64.to_radians()).max(0.)
                }
                score -= self.symmetry_weight * penalty;
            }
            if self.stage == Stage::Tail {
                for &i in self.tail {
                    if let Some(k) = self.m.parent[i]
                        && self.tail.contains(&k)
                    {
                        let a = original[k].q.inv() * p[k].q;
                        let b = original[i].q.inv() * p[i].q;
                        score -=
                            self.tail_smooth * angle(a.inv() * b).powi(2) / self.tail.len() as f64;
                    }
                }
            }
            Ok(score)
        };
        let mut best = eval(pose, 0, None)?;
        for seed in seed.into_iter().chain(velocity) {
            let blend = if self.direct { 1. } else { 0.7 };
            let mut candidate = pose.to_vec();
            for &i in &self.bones {
                if self.stage == Stage::Root && i != self.root
                    || self.stage == Stage::Pose && self.fit_root && i == self.root
                {
                    continue;
                }
                candidate[i].q = pose[i].q.slerp(original[i].q * seed[i].q, blend);
                if i == self.root
                    && self.fit_root
                    && matches!(self.stage, Stage::Root | Stage::Combined)
                {
                    candidate[i].t = pose[i].t.lerp(original[i].t + seed[i].t, blend)
                }
                if let Some(rule) = self.limits.iter().find(|r| r.bone == i) {
                    rule.apply(self.m, &mut candidate);
                }
                if angle(original[i].q.inv() * candidate[i].q) > self.max.to_radians() {
                    candidate[i] = pose[i]
                }
            }
            let score = eval(&candidate, 0, None)?;
            if score > best {
                best = score;
                pose.copy_from_slice(&candidate)
            }
        }
        let build_hull = |masks: &[&[u64]]| {
            self.hull_res.and_then(|res| {
                super::hull::Hull::build(
                    self.reference,
                    masks,
                    &weights,
                    self.m.world(pose)[self.root].1,
                    self.step * 1.5,
                    res,
                )
            })
        };
        let masks = self
            .reference
            .panels
            .iter()
            .map(|p| p.frames[self.reference.map[f]].as_slice())
            .collect::<Vec<_>>();
        let hull = build_hull(&masks);
        if self.fit_root
            && matches!(self.stage, Stage::Root | Stage::Combined)
            && let Some(h) = &hull
        {
            let w = self.c.world_pose(self.m, t, pose);
            let rendered = self
                .reference
                .masks(self.meshes, &w)
                .iter()
                .map(|m| packed(m))
                .collect::<Vec<_>>();
            let views = rendered.iter().map(Vec::as_slice).collect::<Vec<_>>();
            // Comparing the same volume estimator cancels the offset between the skeleton
            // root and the body's volume centroid, even on an asymmetric character.
            if let Some(current) = build_hull(&views) {
                let shift = h.centroid - current.centroid;
                let mut trial = pose.to_vec();
                trial[self.root].t = trial[self.root].t
                    + self.m.parent[self.root].map_or(shift, |i| w[i].inv_dir(shift));
                let q = eval(&trial, 0, None)?;
                if q > best {
                    best = q;
                    pose.copy_from_slice(&trial)
                }
            }
        }
        if self.stage == Stage::Root {
            let w = self.c.world_pose(self.m, t, pose);
            let observations = self
                .reference
                .masks(self.meshes, &w)
                .iter()
                .zip(&self.reference.panels)
                .zip(&weights)
                .filter_map(|((mask, p), weight)| {
                    let mut matrix = p.p;
                    if matrix[2] != [0., 0., 0., 1.] {
                        return None;
                    }
                    let rendered = moments(&packed(mask), self.reference.size)?.0;
                    let target = moments(&p.frames[self.reference.map[f]], self.reference.size)?.0;
                    matrix[0][3] = 0.;
                    matrix[1][3] = 0.;
                    Some((
                        matrix,
                        Some((target[0] - rendered[0], target[1] - rendered[1], *weight)),
                    ))
                })
                .collect::<Vec<_>>();
            if let Some((shift, _)) = crate::multiview::solve(&observations) {
                let original = pose[self.root].t;
                pose[self.root].t =
                    original + self.m.parent[self.root].map_or(shift, |i| w[i].inv_dir(shift));
                let candidate = eval(pose, 0, None)?;
                if candidate > best {
                    best = candidate
                } else {
                    pose[self.root].t = original
                }
            }
        }
        let axes = [V(1., 0., 0.), V::Y, V(0., 0., 1.)];
        let mut moves = vec![];
        if self.fit_root && matches!(self.stage, Stage::Root | Stage::Combined) {
            moves.extend((0..6).map(|k| (self.root, k)))
        }
        if self.stage != Stage::Root {
            for &i in &self.bones {
                if self.fit_root && i == self.root {
                    continue;
                }
                let axes = if self.stage == Stage::Tail { 2 } else { 3 };
                moves.extend((0..axes).map(|k| (i, 6 + k)));
            }
        }
        let mut last_affected = 0;
        let mut cached = None;
        let mut transient;
        for (i, k) in moves {
            crate::system::check_canceled()?;
            let affected = if k < 6 { 0 } else { self.affected[i] };
            if k == 6 {
                let partition = if let Some(p) = self.partitions.get(&i) {
                    p
                } else {
                    transient =
                        Partition::new(&self.m.parent, &self.m.order, i, self.meshes, &self.labels);
                    &transient
                };
                cached = Some(partition.cache(
                    self.meshes,
                    &self.labels,
                    &self.c.world_pose(self.m, t, pose),
                    self.reference,
                ));
            }
            let cache = if affected != 0 { cached.as_ref() } else { None };
            if k == 6
                && let Some(&chain) = self.chains.iter().find(|c| c[0] == i)
            {
                let w = self.m.world(pose);
                let [a, b, c] = chain;
                let reach = (w[b].1 - w[a].1).len() + (w[c].1 - w[b].1).len();
                let mut winner = pose.to_vec();
                let mut score = eval(pose, affected, cache)?;
                let mut goals = vec![];
                if let Some(g) = self.guidance
                    && self.kp_weight > 0.
                    && let Some(kp_goal) = g.triangulated_target(f, c, w[c].1, self.kp_min_conf)?
                {
                    goals.push((kp_goal, V::Y, true));
                    goals.push((kp_goal, V(0., 0., 1.), true));
                    goals.push((kp_goal, V(1., 0., 0.), true));
                }
                if let Some(h) = &hull {
                    let world = self.c.world_pose(self.m, t, pose);
                    for goal in self.hull_targets(h, &world, chain, reach) {
                        goals.push((goal, V::Y, true));
                        goals.push((w[a].1 + (goal - w[a].1).unit() * reach, V::Y, true));
                    }
                }
                for axis in axes {
                    for sign in [-1., 1.] {
                        goals.push((
                            w[c].1 + axis * (reach * step.to_radians() * 0.5 * sign),
                            axis,
                            false,
                        ))
                    }
                }
                let mut hull_win = false;
                for (goal, axis, seeded) in goals {
                    let mut trial = pose.to_vec();
                    crate::kinematics::ik(self.m, &mut trial, chain, goal, axis, false);
                    trial[c] = pose[c];
                    for joint in [a, b] {
                        if let Some(rule) = self.limits.iter().find(|r| r.bone == joint) {
                            rule.apply(self.m, &mut trial);
                        }
                    }
                    if [a, b].iter().any(|&j| {
                        angle(original[j].q.inv() * trial[j].q) > self.max.to_radians() + 1e-8
                    }) {
                        continue;
                    }
                    let q = eval(&trial, affected, cache)?;
                    if q > score + 1e-10 {
                        score = q;
                        winner = trial;
                        hull_win = seeded;
                    }
                }
                if hull_win {
                    self.hull_hits
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                pose.copy_from_slice(&winner);
                best = score;
                last_affected = affected;
            }
            if last_affected != affected {
                last_affected = affected;
                best = eval(pose, affected, cache)?;
            }
            let start = pose[i];
            let mut winner = start;
            for sign in [-1., 1.] {
                pose[i] = start;
                if k < 3 {
                    let shift = axes[k] * (sign * self.step * step / 360.);
                    let local = self.m.parent[i]
                        .map_or(shift, |parent| self.m.world(pose)[parent].inv_dir(shift));
                    pose[i].t = start.t + local;
                } else {
                    let axis = if self.stage == Stage::Tail {
                        let dir = self
                            .m
                            .order
                            .iter()
                            .find(|&&child| self.m.parent[child] == Some(i))
                            .map(|&child| self.m.rest[child].t.unit())
                            .or_else(|| {
                                self.m.parent[i].map(|p| {
                                    self.rest[i].inv_dir(self.rest[i].1 - self.rest[p].1).unit()
                                })
                            })
                            .unwrap_or(V(0., 0., 1.));
                        let a = dir.perp();
                        if k == 6 { a } else { dir.cross(a).unit() }
                    } else if k < 6 {
                        axes[k - 3]
                    } else {
                        axes[k - 6]
                    };
                    if k < 6 {
                        let w = self.m.world(pose);
                        crate::kinematics::turn(
                            self.m,
                            pose,
                            &w,
                            i,
                            crate::kinematics::axis(axis, step.min(self.max) * sign),
                        );
                    } else {
                        pose[i].q = (start.q
                            * crate::kinematics::axis(axis, step.min(self.max) * sign))
                        .unit();
                    }
                    if let Some(rule) = self.limits.iter().find(|r| r.bone == i) {
                        rule.apply(self.m, pose);
                    }
                    if angle(original[i].q.inv() * pose[i].q) > self.max.to_radians() + 1e-8 {
                        continue;
                    }
                }
                let score = eval(pose, affected, cache)?;
                if score > best + 1e-10 {
                    best = score;
                    winner = pose[i];
                }
            }
            pose[i] = winner;
        }
        Ok(())
    }
}
