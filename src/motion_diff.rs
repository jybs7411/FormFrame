use crate::{
    R,
    dynamics::kinetics::{convex_hull_xz, nearest_point_on_hull_xz, pick_balance_target},
    dynamics::mass::{MassPreset, estimate, is_weapon_or_prop_name},
    json::*,
    math::V,
    model::{Model, World, side},
};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct WorldBasis {
    pub forward: V,
    pub right: V,
    pub up: V,
}

impl WorldBasis {
    pub fn resolve(m: &Model, rest_world: &World, j: &J) -> Self {
        let up = V::Y;
        let forward = crate::model::facing(m, rest_world, j)
            .unwrap_or(V(0.0, 0.0, 1.0))
            .unit();
        let mut right = forward.cross(up).unit();
        let left_sample = m
            .names
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                side(n) == Some(true) && *i < rest_world.len() && {
                    let lo = n.to_ascii_lowercase();
                    lo.contains("hand")
                        || lo.contains("foot")
                        || lo.contains("shoulder")
                        || lo.contains("arm")
                        || lo.contains("leg")
                }
            })
            .map(|(i, _)| rest_world[i].1)
            .next();
        let right_sample = m
            .names
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                side(n) == Some(false) && *i < rest_world.len() && {
                    let lo = n.to_ascii_lowercase();
                    lo.contains("hand")
                        || lo.contains("foot")
                        || lo.contains("shoulder")
                        || lo.contains("arm")
                        || lo.contains("leg")
                }
            })
            .map(|(i, _)| rest_world[i].1)
            .next();
        if let (Some(lp), Some(rp)) = (left_sample, right_sample)
            && (rp - lp).dot(right) < -1e-4
        {
            right = -right;
        }
        Self { forward, right, up }
    }

    pub fn project_delta(&self, d: V) -> [f64; 3] {
        [
            round2(d.dot(self.forward)),
            round2(d.dot(self.right)),
            round2(d.dot(self.up)),
        ]
    }
}

#[derive(Clone, Debug)]
pub struct MarkerPoint {
    pub label: String,
    pub node: usize,
    pub offset: V,
    pub is_end_effector: bool,
}

#[derive(Clone, Debug)]
pub struct RedMarker {
    pub frame: usize,
    pub pos: V,
}

pub struct MotionAnalysis {
    pub basis: WorldBasis,
    pub floor_y: f64,
    pub frame_count: usize,
    pub sampled_frames: Vec<usize>,
    pub after_worlds: Vec<World>,
    pub com_positions: Vec<V>,
    pub support_polys: Vec<Vec<(f64, f64)>>,
    pub markers: Vec<RedMarker>,
    pub warnings: Vec<J>,
    pub diff_json: J,
}

pub fn round2(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        let r = (x * 100.0).round() / 100.0;
        if r == 0.0 { 0.0 } else { r }
    }
}

pub fn round4(x: f64) -> f64 {
    if !x.is_finite() {
        0.0
    } else {
        let r = (x * 10_000.0).round() / 10_000.0;
        if r == 0.0 { 0.0 } else { r }
    }
}

pub fn seg_seg_dist(a0: V, a1: V, b0: V, b1: V) -> f64 {
    let u = a1 - a0;
    let v = b1 - b0;
    let w = a0 - b0;
    let a = u.dot(u);
    let b = u.dot(v);
    let c = v.dot(v);
    let d = u.dot(w);
    let e = v.dot(w);
    let big_d = a * c - b * b;
    let (mut s_n, mut s_d) = (0.0, 1.0);
    let (mut t_n, mut t_d);
    if big_d < 1e-12 {
        t_n = e;
        t_d = c;
    } else {
        s_n = b * e - c * d;
        s_d = big_d;
        t_n = a * e - b * d;
        t_d = big_d;
        if s_n < 0.0 {
            s_n = 0.0;
            t_n = e;
            t_d = c;
        } else if s_n > s_d {
            s_n = s_d;
            t_n = e + b;
            t_d = c;
        }
    }
    if t_n < 0.0 {
        t_n = 0.0;
        if -d < 0.0 {
            s_n = 0.0;
        } else if -d > a {
            s_n = s_d;
        } else {
            s_n = -d;
            s_d = a;
        }
    } else if t_n > t_d {
        t_n = t_d;
        if (-d + b) < 0.0 {
            s_n = 0.0;
        } else if (-d + b) > a {
            s_n = s_d;
        } else {
            s_n = -d + b;
            s_d = a;
        }
    }
    let sc = if s_n.abs() < 1e-12 { 0.0 } else { s_n / s_d };
    let tc = if t_n.abs() < 1e-12 { 0.0 } else { t_n / t_d };
    (w + u * sc - v * tc).len()
}

pub fn collect_markers(m: &Model, rest_world: &World, j: &J) -> Vec<MarkerPoint> {
    let mut explicitly_edited = Vec::new();
    for entry in j["deltas"].list().unwrap_or(&[]) {
        if let Ok(b) = entry["bone"].s()
            && let Ok(id) = m.id(b)
        {
            explicitly_edited.push(id);
        }
    }
    for kp in j["keyposes"].list().unwrap_or(&[]) {
        if let Ok(rots) = kp["bone_rot_deg"].obj() {
            for k in rots.keys() {
                if let Ok(id) = m.id(k) {
                    explicitly_edited.push(id);
                }
            }
        }
        for ik in kp["ik"].list().unwrap_or(&[]) {
            if let Some(last) = ik["bones"].list().unwrap_or(&[]).last()
                && let Ok(b) = last.s()
                && let Ok(id) = m.id(b)
            {
                explicitly_edited.push(id);
            }
        }
    }

    let is_semantic = |name: &str| -> bool {
        let s = name.to_ascii_lowercase();
        let is_foot =
            s.contains("foot") || s.contains("ankle") || s.contains("toe") || s.contains("paw");
        is_foot
            || s.contains("hand")
            || s.contains("wrist")
            || s.contains("head")
            || s.contains("hips")
            || s.contains("pelvis")
            || s.contains("root")
    };

    let mut out = Vec::new();
    let mut seen_nodes = std::collections::BTreeSet::new();

    for mesh in &m.meshes {
        if mesh.binds.is_empty() && is_weapon_or_prop_name(&m.names[mesh.node]) {
            let bone = m.parent[mesh.node].unwrap_or(mesh.node);
            if !rest_world.is_empty() && !mesh.verts.is_empty() {
                let far = mesh
                    .verts
                    .iter()
                    .map(|&v| rest_world[mesh.node].pt(v))
                    .max_by(|a, b| {
                        (*a - rest_world[bone].1)
                            .len()
                            .total_cmp(&(*b - rest_world[bone].1).len())
                    });
                if let Some(tip) = far {
                    let off = rest_world[bone].inv_dir(tip - rest_world[bone].1);
                    out.push(MarkerPoint {
                        label: format!("{}:tip", m.names[mesh.node]),
                        node: bone,
                        offset: off,
                        is_end_effector: true,
                    });
                }
            }
        }
    }

    for id in explicitly_edited {
        if seen_nodes.insert(id) {
            let label = if m.names[id].is_empty() {
                format!("#{id}")
            } else {
                m.names[id].clone()
            };
            out.push(MarkerPoint {
                label,
                node: id,
                offset: V::default(),
                is_end_effector: true,
            });
        }
    }

    for (i, name) in m.names.iter().enumerate() {
        let eff = is_semantic(name);
        if eff && seen_nodes.insert(i) {
            out.push(MarkerPoint {
                label: if name.is_empty() {
                    format!("#{i}")
                } else {
                    name.clone()
                },
                node: i,
                offset: V::default(),
                is_end_effector: true,
            });
        }
    }

    if out.is_empty() {
        for &i in &m.order {
            if seen_nodes.insert(i) {
                out.push(MarkerPoint {
                    label: if m.names[i].is_empty() {
                        format!("#{i}")
                    } else {
                        m.names[i].clone()
                    },
                    node: i,
                    offset: V::default(),
                    is_end_effector: true,
                });
            }
        }
    }
    out
}

pub fn analyze_clip(
    before_m: Option<&Model>,
    before_clip: Option<&str>,
    after_m: &Model,
    clip_name: &str,
    fps: f64,
    j: &J,
) -> R<MotionAnalysis> {
    let fps = fps.max(1.0);
    let rest_world = after_m.world(&after_m.rest);
    let basis = WorldBasis::resolve(after_m, &rest_world, j);
    let floor_y = j["floor_y"].opt_f(0.0)?;

    let after_clip = after_m.clip(clip_name)?;
    let total_frames = ((after_clip.duration * fps).round() as usize).max(1) + 1;
    let stride = (total_frames / 300).max(1);
    let eff_fps = fps / stride as f64;
    let frame_indices: Vec<usize> = (0..total_frames).step_by(stride).collect();
    let n = frame_indices.len();

    let mut after_poses = Vec::with_capacity(n);
    let mut after_worlds = Vec::with_capacity(n);
    for &f in &frame_indices {
        let t = (f as f64 / fps).min(after_clip.duration);
        let p = after_clip.pose(after_m, t);
        let w = after_m.world(&p);
        after_poses.push(p);
        after_worlds.push(w);
    }

    let before_worlds: Vec<World> = if let (Some(bm), Some(bclip_name)) = (before_m, before_clip)
        && bclip_name != "@rest"
        && let Ok(bclip) = bm.clip(bclip_name)
    {
        frame_indices
            .iter()
            .map(|&f| {
                let t = (f as f64 / fps).min(bclip.duration);
                bm.world(&bclip.pose(bm, t))
            })
            .collect()
    } else {
        let rw = before_m.map_or_else(|| rest_world.clone(), |bm| bm.world(&bm.rest));
        vec![rw; n]
    };

    let mut markers = collect_markers(after_m, &rest_world, j);
    let max_m = after_m.rest.len();
    markers.retain(|mk| mk.node < max_m);

    struct BoneStat {
        label: String,
        node: usize,
        peak_f: usize,
        delta: [f64; 3],
        delta_mag: f64,
        arc_m: f64,
        peak_vel_mps: f64,
        peak_vel_f: usize,
        peak_acc_mps2: f64,
        jerk_spike: Option<(usize, f64)>,
        is_end_effector: bool,
    }

    let mut stats = Vec::new();
    let mut red_markers = Vec::new();

    for mk in &markers {
        let mut pts = Vec::with_capacity(n);
        for w in &after_worlds {
            pts.push(w[mk.node].pt(mk.offset));
        }
        let mut peak_f = 0usize;
        let mut max_delta = 0.0;
        let mut best_d = V::default();
        for (fi, &orig_f) in frame_indices.iter().enumerate() {
            let bp = before_worlds
                .get(fi)
                .and_then(|bw| bw.get(mk.node).copied())
                .map_or(rest_world[mk.node].pt(mk.offset), |xf| xf.pt(mk.offset));
            let d = pts[fi] - bp;
            let len = d.len();
            if len > max_delta {
                max_delta = len;
                peak_f = orig_f;
                best_d = d;
            }
        }

        let mut arc_m = 0.0;
        let mut vels = Vec::with_capacity(n.saturating_sub(1));
        let mut accs = Vec::with_capacity(n.saturating_sub(1));
        let mut peak_vel = 0.0;
        let mut peak_vel_f = frame_indices[0];
        for i in 1..n {
            let ds = (pts[i] - pts[i - 1]).len();
            arc_m += ds;
            let vel = (pts[i] - pts[i - 1]) * eff_fps;
            let sp = vel.len();
            if sp > peak_vel {
                peak_vel = sp;
                peak_vel_f = frame_indices[i];
            }
            vels.push(vel);
        }
        let mut peak_acc = 0.0;
        for i in 1..vels.len() {
            let acc = (vels[i] - vels[i - 1]) * eff_fps;
            let mag = acc.len();
            if mag > peak_acc {
                peak_acc = mag;
            }
            accs.push(acc);
        }
        let mut jerks = Vec::with_capacity(accs.len().saturating_sub(1));
        let mut max_jerk = 0.0;
        let mut max_jerk_f = frame_indices[0];
        for i in 1..accs.len() {
            let jmag = (accs[i] - accs[i - 1]).len() * eff_fps;
            if jmag > max_jerk {
                max_jerk = jmag;
                max_jerk_f = frame_indices[(i + 1).min(n - 1)];
            }
            jerks.push(jmag);
        }
        let jerk_spike = if !jerks.is_empty() {
            let mut sorted = jerks.clone();
            sorted.sort_by(f64::total_cmp);
            let med = sorted[sorted.len() / 2];
            if max_jerk > 250.0 && max_jerk > 5.0 * med.max(1.0) {
                if let Some(pos_idx) = frame_indices.iter().position(|&f| f == max_jerk_f) {
                    red_markers.push(RedMarker {
                        frame: max_jerk_f,
                        pos: pts[pos_idx],
                    });
                }
                Some((max_jerk_f, round2(max_jerk)))
            } else {
                None
            }
        } else {
            None
        };

        stats.push(BoneStat {
            label: mk.label.clone(),
            node: mk.node,
            peak_f,
            delta: basis.project_delta(best_d),
            delta_mag: max_delta,
            arc_m,
            peak_vel_mps: peak_vel,
            peak_vel_f,
            peak_acc_mps2: peak_acc,
            jerk_spike,
            is_end_effector: mk.is_end_effector,
        });
    }

    stats.sort_by(|a, b| {
        let sa = a.delta_mag + 0.25 * a.arc_m + if a.is_end_effector { 0.05 } else { 0.0 };
        let sb = b.delta_mag + 0.25 * b.arc_m + if b.is_end_effector { 0.05 } else { 0.0 };
        sb.total_cmp(&sa).then(a.node.cmp(&b.node))
    });
    let mut kept_bones: Vec<&BoneStat> = stats
        .iter()
        .filter(|s| s.delta_mag >= 0.005 || s.arc_m >= 0.005)
        .take(6)
        .collect();
    if kept_bones.is_empty() && !stats.is_empty() {
        kept_bones.push(&stats[0]);
    }

    let mut warnings = Vec::new();

    // 1. ground_penetration
    let mut best_pen: Option<(usize, String, f64, usize, usize, V)> = None;
    for b in 0..after_m.rest.len() {
        let mut worst_depth = 0.0;
        let mut first_f = usize::MAX;
        let mut last_f = 0usize;
        let mut worst_pos = V::default();
        for (fi, &orig_f) in frame_indices.iter().enumerate() {
            let p = after_worlds[fi][b].1;
            let depth = floor_y - p.1;
            if depth > 0.01 {
                first_f = first_f.min(orig_f);
                last_f = last_f.max(orig_f);
                if depth > worst_depth {
                    worst_depth = depth;
                    worst_pos = p;
                }
            }
        }
        if worst_depth > 0.01
            && best_pen
                .as_ref()
                .is_none_or(|(_, _, d, _, _, _)| worst_depth > *d)
        {
            let name = if after_m.names[b].is_empty() {
                format!("#{b}")
            } else {
                after_m.names[b].clone()
            };
            best_pen = Some((b, name, worst_depth, first_f, last_f, worst_pos));
        }
    }
    if let Some((_, name, depth, start_f, end_f, pos)) = best_pen {
        red_markers.push(RedMarker {
            frame: start_f,
            pos,
        });
        warnings.push(obj([
            ("type", st("ground_penetration")),
            ("bone", st(&name)),
            ("max_depth_m", J::Num(round2(depth))),
            ("frames", arr([num(start_f), num(end_f)])),
        ]));
    }

    // Estimate character height and rest foot clearance
    let (mut min_ry, mut max_ry) = (f64::INFINITY, f64::NEG_INFINITY);
    for mxf in rest_world.iter() {
        min_ry = min_ry.min(mxf.1.1);
        max_ry = max_ry.max(mxf.1.1);
    }
    let char_height = if min_ry.is_finite() {
        (max_ry - min_ry).max(0.5)
    } else {
        1.7
    };

    // 2. foot_sliding
    let foot_nodes: Vec<usize> = after_m
        .names
        .iter()
        .enumerate()
        .filter(|(_, nm)| {
            let lo = nm.to_ascii_lowercase();
            lo.contains("foot") || lo.contains("ankle") || lo.contains("toe") || lo.contains("paw")
        })
        .map(|(i, _)| i)
        .collect();

    let mut foot_grounded_per_frame = vec![Vec::<usize>::new(); n];
    let mut worst_slide: Option<(String, f64, usize, usize)> = None;
    let ground_thresh = (0.04 * char_height).clamp(0.03, 0.08);
    for &b in &foot_nodes {
        let clearance = (rest_world[b].1.1 - min_ry).clamp(0.0, 0.15);
        let mut grounded = vec![false; n];
        for (fi, g) in grounded.iter_mut().enumerate() {
            let h = after_worlds[fi][b].1.1 - clearance - floor_y;
            if h <= ground_thresh {
                *g = true;
                foot_grounded_per_frame[fi].push(b);
            }
        }
        let mut cur_dist = 0.0;
        let mut cur_start = None;
        let mut best_span: Option<(f64, usize, usize)> = None;
        for fi in 1..n {
            if grounded[fi - 1] && grounded[fi] {
                let p0 = after_worlds[fi - 1][b].1;
                let p1 = after_worlds[fi][b].1;
                let horiz = (p1.0 - p0.0).hypot(p1.2 - p0.2);
                let h_speed = horiz * eff_fps;
                if h_speed > 0.35 {
                    cur_dist += horiz;
                    let s = *cur_start.get_or_insert(frame_indices[fi - 1]);
                    let e = frame_indices[fi];
                    if best_span.is_none_or(|(bd, _, _)| cur_dist > bd) {
                        best_span = Some((cur_dist, s, e));
                    }
                } else {
                    cur_dist = 0.0;
                    cur_start = None;
                }
            } else {
                cur_dist = 0.0;
                cur_start = None;
            }
        }
        if let Some((dist, sf, ef)) = best_span
            && dist > 0.02
            && worst_slide.as_ref().is_none_or(|(_, bd, _, _)| dist > *bd)
        {
            let name = if after_m.names[b].is_empty() {
                format!("#{b}")
            } else {
                after_m.names[b].clone()
            };
            worst_slide = Some((name, dist, sf, ef));
        }
    }
    if let Some((bone, dist, sf, ef)) = worst_slide {
        warnings.push(obj([
            ("type", st("foot_sliding")),
            ("bone", st(&bone)),
            ("slide_m", J::Num(round2(dist))),
            ("frames", arr([num(sf), num(ef)])),
        ]));
    }

    // 3. balance_instability (CoM projection vs grounded support polygon)
    let mass_model = estimate(after_m, &rest_world, MassPreset::Unarmed, &BTreeMap::new());
    let mut com_positions = Vec::with_capacity(n);
    for w in &after_worlds {
        let com = if mass_model.total_mass_kg > 1e-6 && !mass_model.bones.is_empty() {
            let mut sum = V::default();
            for (&node, bm) in &mass_model.bones {
                if node < w.len() {
                    sum = sum + w[node].pt(bm.local_com) * bm.mass_kg;
                }
            }
            sum * (1.0 / mass_model.total_mass_kg)
        } else {
            let mut sum = V::default();
            let cnt = w.len().max(1) as f64;
            for xf in w.iter() {
                sum = sum + xf.1;
            }
            sum * (1.0 / cnt)
        };
        com_positions.push(com);
    }

    let (balance_id, balance_name, mass_shift_gain) =
        pick_balance_target(after_m, &mass_model, &after_m.order, &foot_nodes);

    let pad_r = (0.06 * char_height).clamp(0.05, 0.12);
    let mut support_polys = Vec::with_capacity(n);
    let mut worst_bal: Option<(f64, usize, [f64; 3], bool, [f64; 3])> = None;
    for fi in 0..n {
        let mut pts_xz = Vec::new();
        for &fb in &foot_grounded_per_frame[fi] {
            let p = after_worlds[fi][fb].1;
            for (dx, dz) in [(pad_r, 0.0), (-pad_r, 0.0), (0.0, pad_r), (0.0, -pad_r)] {
                pts_xz.push((p.0 + dx, p.2 + dz));
            }
        }
        let hull = if pts_xz.is_empty() {
            vec![]
        } else {
            convex_hull_xz(pts_xz)
        };
        if !hull.is_empty() {
            let com_xz = (com_positions[fi].0, com_positions[fi].2);
            let (near_x, near_z, dist) = nearest_point_on_hull_xz(com_xz, &hull);
            if dist > 0.12 {
                let mut cx = 0.0;
                let mut cz = 0.0;
                for &(hx, hz) in &hull {
                    cx += hx;
                    cz += hz;
                }
                let inv = 1.0 / hull.len() as f64;
                let lean = basis.project_delta(V(com_xz.0 - cx * inv, 0.0, com_xz.1 - cz * inv));
                let com_speed = if fi > 0 {
                    (com_positions[fi] - com_positions[fi - 1]).len() * eff_fps
                } else {
                    0.0
                };
                if worst_bal.is_none_or(|(bd, _, _, _, _)| dist > bd) {
                    let inward = V(cx * inv - com_xz.0, 0.0, cz * inv - com_xz.1);
                    let nudge = if inward.len() > 1e-6 {
                        inward.unit() * 0.02
                    } else {
                        V::default()
                    };
                    let shift_w =
                        (V(near_x - com_xz.0, 0.0, near_z - com_xz.1) + nudge) * mass_shift_gain;
                    let shift_local = after_m
                        .parent
                        .get(balance_id)
                        .and_then(|p| *p)
                        .map_or(shift_w, |par| after_worlds[fi][par].inv_dir(shift_w));
                    worst_bal = Some((
                        dist,
                        frame_indices[fi],
                        lean,
                        com_speed < 0.5,
                        shift_local.a().map(round4),
                    ));
                }
            }
        }
        support_polys.push(hull);
    }
    let mut suggested_patches = Vec::new();
    let last_frame = total_frames.saturating_sub(1);
    if let Some((offset_m, f, lean, is_static, trans_local)) = worst_bal {
        warnings.push(obj([
            ("type", st("balance_instability")),
            ("offset_m", J::Num(round2(offset_m))),
            ("frame", num(f)),
            (
                "lean_m",
                obj([("fwd", J::Num(lean[0])), ("right", J::Num(lean[1]))]),
            ),
            (
                "phase_hint",
                st(if is_static {
                    "static_stance"
                } else {
                    "dynamic_leap_or_dash"
                }),
            ),
        ]));
        suggested_patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("com_support_drift")),
            ("frame", num(f)),
            (
                "patch",
                obj([(
                    "deltas",
                    arr([obj([
                        ("bone", st(&balance_name)),
                        ("from_frame", num(f.saturating_sub(2))),
                        ("to_frame", num((f + 2).min(last_frame))),
                        ("trans", nums(trans_local)),
                        ("ease_in_f", num(2)),
                        ("ease_out_f", num(2)),
                    ])]),
                )]),
            ),
            (
                "reason",
                st(&format!(
                    "CoM outside foot support by {:.2}m at frame {f}; shift '{balance_name}'.",
                    offset_m
                )),
            ),
        ]));
    }

    // 4. self_collision_or_hyperextension (<1 ms bone-capsule distance + quat flip/snap)
    let m_nodes = after_m.rest.len();
    let mut adj = vec![Vec::<usize>::new(); m_nodes];
    let mut capsules = Vec::new();
    for c in 0..m_nodes {
        if let Some(p) = after_m.parent[c]
            && p < m_nodes
        {
            adj[p].push(c);
            adj[c].push(p);
            let len = (rest_world[c].1 - rest_world[p].1).len();
            if len > 0.04 {
                capsules.push((p, c, (0.14 * len).clamp(0.02, 0.10)));
            }
        }
    }
    let mut gdist = vec![vec![usize::MAX; m_nodes]; m_nodes];
    for (s, row) in gdist.iter_mut().enumerate() {
        row[s] = 0;
        let mut q = VecDeque::new();
        q.push_back(s);
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if row[v] == usize::MAX {
                    row[v] = row[u] + 1;
                    q.push_back(v);
                }
            }
        }
    }

    let mut worst_col: Option<(String, String, f64, usize)> = None;
    for i in 0..capsules.len() {
        let (a0, a1, ra) = capsules[i];
        for &(b0, b1, rb) in &capsules[i + 1..] {
            let hop = gdist[a0][b0]
                .min(gdist[a0][b1])
                .min(gdist[a1][b0])
                .min(gdist[a1][b1]);
            if hop < 3 {
                continue;
            }
            for (fi, &orig_f) in frame_indices.iter().enumerate() {
                let d = seg_seg_dist(
                    after_worlds[fi][a0].1,
                    after_worlds[fi][a1].1,
                    after_worlds[fi][b0].1,
                    after_worlds[fi][b1].1,
                );
                let pen = (ra + rb) - d;
                if pen > 0.03 && worst_col.as_ref().is_none_or(|(_, _, bp, _)| pen > *bp) {
                    let na = if after_m.names[a1].is_empty() {
                        format!("#{a1}")
                    } else {
                        after_m.names[a1].clone()
                    };
                    let nb = if after_m.names[b1].is_empty() {
                        format!("#{b1}")
                    } else {
                        after_m.names[b1].clone()
                    };
                    worst_col = Some((na, nb, pen, orig_f));
                }
            }
        }
    }

    let mut worst_snap: Option<(usize, String, f64, usize, bool)> = None;
    for fi in 1..n {
        for b in 0..m_nodes {
            let q0 = after_poses[fi - 1][b].q;
            let q1 = after_poses[fi][b].q;
            let raw_dot = q0.dot(q1);
            let deg = 2.0 * raw_dot.abs().min(1.0).acos().to_degrees();
            if (raw_dot < -0.1 && deg > 60.0) || deg > 115.0 {
                let name = if after_m.names[b].is_empty() {
                    format!("#{b}")
                } else {
                    after_m.names[b].clone()
                };
                if worst_snap.as_ref().is_none_or(|(_, _, bd, _, _)| deg > *bd) {
                    worst_snap = Some((b, name, deg, frame_indices[fi], raw_dot < -0.1));
                }
            }
        }
    }

    if let Some((b_id, name, deg, f, is_flip)) = worst_snap {
        red_markers.push(RedMarker {
            frame: f,
            pos: after_worlds[frame_indices.iter().position(|&x| x == f).unwrap_or(0)][b_id].1,
        });
        warnings.push(obj([
            ("type", st("self_collision_or_hyperextension")),
            (
                "kind",
                st(if is_flip {
                    "quaternion_flip"
                } else {
                    "hyperextension_snap"
                }),
            ),
            ("bone", st(&name)),
            ("jump_deg", J::Num(round2(deg))),
            ("frame", num(f)),
        ]));
        suggested_patches.push(obj([
            ("op", st("clip-edit")),
            ("issue", st("non_hit_angular_pop")),
            ("frame", num(f)),
            (
                "patch",
                obj([
                    ("interpolation", st("bezier")),
                    (
                        "smooth_spans",
                        arr([obj([
                            ("bone", st(&name)),
                            ("from_frame", num(f.saturating_sub(2))),
                            ("to_frame", num((f + 2).min(last_frame))),
                            ("sigma", J::Num(1.4)),
                        ])]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Quaternion/angular snap ({deg:.1} deg) on '{name}' at frame {f}; smooth span."
                )),
            ),
        ]));
    } else if let Some((ba, bb, pen, f)) = worst_col {
        warnings.push(obj([
            ("type", st("self_collision_or_hyperextension")),
            ("kind", st("capsule_penetration")),
            ("bones", arr([st(&ba), st(&bb)])),
            ("penetration_m", J::Num(round2(pen))),
            ("frame", num(f)),
        ]));
    }

    warnings.truncate(6);

    let bones_json = arr(kept_bones.iter().map(|b| {
        let mut entry = obj([
            ("bone", st(&b.label)),
            ("peak_f", num(b.peak_f)),
            (
                "delta_m",
                obj([
                    ("fwd", J::Num(b.delta[0])),
                    ("right", J::Num(b.delta[1])),
                    ("up", J::Num(b.delta[2])),
                ]),
            ),
            ("arc_m", J::Num(round2(b.arc_m))),
            ("peak_vel_mps", J::Num(round2(b.peak_vel_mps))),
            ("peak_vel_f", num(b.peak_vel_f)),
            ("peak_acc_mps2", J::Num(round2(b.peak_acc_mps2))),
        ]);
        if let Some((jf, jm)) = b.jerk_spike {
            entry["jerk_spike"] = obj([("f", num(jf)), ("mps3", J::Num(jm))]);
        }
        entry
    }));

    let head_summary = if let Some(b) = kept_bones.first() {
        format!(
            "{} {:+.2}m Fwd {:+.2}m Right {:+.2}m Up (arc {:.2}m, vmax {:.2}m/s@f{})",
            b.label,
            b.delta[0],
            b.delta[1],
            b.delta[2],
            round2(b.arc_m),
            round2(b.peak_vel_mps),
            b.peak_vel_f
        )
    } else {
        "No significant bone displacement".to_string()
    };
    let summary = if warnings.is_empty() {
        head_summary
    } else {
        let kinds: Vec<_> = warnings.iter().filter_map(|w| w["type"].s().ok()).collect();
        format!(
            "{head_summary}; {} warning(s): {}",
            warnings.len(),
            kinds.join(", ")
        )
    };

    let mut diff_json = obj([
        ("summary", st(&summary)),
        (
            "basis",
            obj([
                ("forward", nums(basis.forward.a().map(round4))),
                ("right", nums(basis.right.a().map(round4))),
                ("up", nums(basis.up.a().map(round4))),
            ]),
        ),
        ("bones", bones_json),
    ]);
    if !warnings.is_empty() {
        diff_json["warnings"] = arr(warnings.clone());
    }
    if !suggested_patches.is_empty() {
        suggested_patches.truncate(3);
        diff_json["suggested_patches"] = arr(suggested_patches);
    }

    Ok(MotionAnalysis {
        basis,
        floor_y,
        frame_count: total_frames,
        sampled_frames: frame_indices,
        after_worlds,
        com_positions,
        support_polys,
        markers: red_markers,
        warnings,
        diff_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{M, Q, Tr};

    #[test]
    fn seg_seg_dist_handles_crossing_and_parallel_segments() {
        // Orthogonal skew crossing in XZ separated by 0.25 along Y
        let d = seg_seg_dist(
            V(-1.0, 0.0, 0.0),
            V(1.0, 0.0, 0.0),
            V(0.0, 0.25, -1.0),
            V(0.0, 0.25, 1.0),
        );
        assert!((d - 0.25).abs() < 1e-6);

        // Intersecting segments at origin
        let d0 = seg_seg_dist(
            V(-1.0, 0.0, 0.0),
            V(1.0, 0.0, 0.0),
            V(0.0, -1.0, 0.0),
            V(0.0, 1.0, 0.0),
        );
        assert!(d0 < 1e-9);
    }

    #[test]
    fn character_basis_maps_world_forward_right_up() {
        let rest_w = World {
            nodes: vec![
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0., 1.0, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0., 1.7, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(0.3, 1.2, 0.),
                ),
                M(
                    [V(1., 0., 0.), V(0., 1., 0.), V(0., 0., 1.)],
                    V(-0.3, 1.2, 0.),
                ),
            ],
            morph: BTreeMap::new(),
        };
        let m = Model {
            deps: vec![],
            doc: obj([("asset", obj([("version", st("2.0"))]))]),
            bin: vec![],
            names: vec![
                "Hips".into(),
                "Head".into(),
                "LeftHand".into(),
                "RightHand".into(),
            ],
            parent: vec![None, Some(0), Some(0), Some(0)],
            order: vec![0, 1, 2, 3],
            rest: vec![Tr::default(); 4],
            meshes: vec![],
        };
        let basis = WorldBasis::resolve(&m, &rest_w, &J::Null);
        assert!((basis.forward.2 - 1.0).abs() < 1e-6);
        assert!((basis.right.0 - (-1.0)).abs() < 1e-6);
        let d = basis.project_delta(V(-0.4, 0.5, 0.6));
        assert_eq!(d, [0.6, 0.4, 0.5]);
        let _ = Q::default();
    }
}
