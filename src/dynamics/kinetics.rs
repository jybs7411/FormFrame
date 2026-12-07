use crate::{
    R,
    dynamics::mass::{MassModel, MassPreset, is_weapon_or_prop_name},
    fail,
    json::*,
    math::*,
    model::{Model, World, side},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub struct JerkSpike {
    pub frame: usize,
    pub time_s: f64,
    pub bone: String,
    pub linear_jerk_m_s3: f64,
    pub angular_accel_deg_s2: f64,
}

#[derive(Clone, Debug)]
pub struct KineticChainReport {
    pub name: String,
    pub bones: Vec<String>,
    pub peak_times_s: Vec<f64>,
    pub step_delays_ms: Vec<f64>,
    pub total_delay_ms: f64,
    pub pattern: &'static str,
}

#[derive(Clone, Debug)]
pub struct KineticsReport {
    pub exempt_count: usize,
    pub max_linear_speed_m_s: f64,
    pub max_linear_accel_m_s2: f64,
    pub max_angular_speed_deg_s: f64,
    pub max_linear_jerk_m_s3: f64,
    pub max_non_exempt_jerk_m_s3: f64,
    pub jerk_spikes: Vec<JerkSpike>,
    pub floating_frames: Vec<usize>,
    pub tipping_frames: Vec<(usize, f64)>,
    pub dash_lean_active_frames: usize,
    pub dash_expected_lean_deg: f64,
    pub dash_actual_lean_deg: f64,
    pub dash_alignment_error_deg: f64,
    pub kinetic_chains: Vec<KineticChainReport>,
    pub peak_linear_momentum_kg_m_s: f64,
    pub peak_angular_momentum_kg_m2_s: f64,
    pub peak_distal_momentum_kg_m2_s: f64,
    pub peak_momentum_frame: usize,
    pub peak_distal_bone: Option<String>,
    pub peak_distal_speed_m_s: f64,
    pub follow_through_ms: f64,
    pub expected_follow_through_ms: f64,
    pub follow_through_ratio: f64,
    pub braking_torque_nm: f64,
    pub style_hint: &'static str,
}

pub fn build_exempt_frames(j: &J, cfg: &J, n: usize, fps: f64) -> R<BTreeSet<usize>> {
    let mut out = BTreeSet::new();
    if n == 0 {
        return Ok(out);
    }
    let margin = j["impact_margin_frames"].opt_u(2)?;
    if margin > 10 {
        return fail("impact_margin_frames must be 0..=10");
    }

    if j["hitstops"] != J::Null {
        for hs in j["hitstops"].items()? {
            let t0 = hs["t"].f()?;
            let dur = hs["duration_s"].f()?;
            if t0 < 0.0 || dur <= 0.0 {
                return fail("invalid hitstop interval");
            }
            let lo = ((t0 - 1.5 / fps) * fps).floor().max(0.0) as usize;
            let hi = ((t0 + dur + 1.5 / fps) * fps).ceil().max(0.0) as usize;
            for f in lo..=hi.min(n - 1) {
                out.insert(f);
            }
        }
    }

    let mut impacts = Vec::new();
    if j["impact_frames"] != J::Null {
        for v in j["impact_frames"].items()? {
            impacts.push(v.u()?);
        }
    }
    for src in [j, cfg] {
        if let Ok(hf) = src["hit_frame"].u() {
            impacts.push(hf);
        }
    }
    for fi in impacts {
        if fi < n {
            for f in fi.saturating_sub(margin)..=(fi + margin).min(n - 1) {
                out.insert(f);
            }
        }
    }
    Ok(out)
}

pub(crate) fn convex_hull_xz(mut pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    if pts.len() <= 2 {
        return pts;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn dist_to_segment_2d(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-14 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let qx = a.0 + t * dx;
    let qy = a.1 + t * dy;
    (p.0 - qx).hypot(p.1 - qy)
}

pub(crate) fn point_to_hull_xz(p: (f64, f64), hull: &[(f64, f64)]) -> f64 {
    match hull.len() {
        0 => f64::INFINITY,
        1 => (p.0 - hull[0].0).hypot(p.1 - hull[0].1),
        2 => dist_to_segment_2d(p, hull[0], hull[1]),
        _ => {
            let mut inside = true;
            let mut min_d = f64::INFINITY;
            for i in 0..hull.len() {
                let a = hull[i];
                let b = hull[(i + 1) % hull.len()];
                let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
                if cross < -1e-9 {
                    inside = false;
                }
                min_d = min_d.min(dist_to_segment_2d(p, a, b));
            }
            if inside { 0.0 } else { min_d }
        }
    }
}

fn sub_frame_peak(v: &[f64]) -> Option<(usize, f64)> {
    let mut best_i = None;
    let mut best_v = 0.0;
    for (i, &x) in v.iter().enumerate() {
        if x > best_v {
            best_v = x;
            best_i = Some(i);
        }
    }
    let f = best_i?;
    if f > 0 && f + 1 < v.len() {
        let y0 = v[f - 1];
        let y1 = v[f];
        let y2 = v[f + 1];
        let denom = 2.0 * (y0 - 2.0 * y1 + y2);
        if denom.abs() > 1e-9 {
            let shift = ((y0 - y2) / denom).clamp(-0.5, 0.5);
            return Some((f, f as f64 + shift));
        }
    }
    Some((f, f as f64))
}

fn discover_chains(m: &Model, tracked: &[usize]) -> Vec<(String, Vec<usize>)> {
    let tracked_set: BTreeSet<usize> = tracked.iter().copied().collect();
    let find_bone = |terms: &[&str], lr: Option<bool>| -> Option<usize> {
        tracked.iter().copied().find(|&id| {
            let name = &m.names[id];
            let low = name.to_ascii_lowercase();
            side(name) == lr && terms.iter().any(|t| low.contains(t))
        })
    };

    let pelvis = find_bone(&["pelvis", "hips", "root"], None).or_else(|| tracked.first().copied());
    let chest = find_bone(&["chest", "upperchest", "spine2", "spine1", "spine"], None);

    let mut out = Vec::new();
    for (label, lr) in [("L", Some(true)), ("R", Some(false))] {
        let mut arm = Vec::new();
        if let Some(p) = pelvis {
            arm.push(p);
        }
        if let Some(c) = chest
            && !arm.contains(&c)
        {
            arm.push(c);
        }
        for terms in [
            &["upper_arm", "upperarm", "shoulder"][..],
            &["forearm", "lower_arm", "elbow"][..],
            &["hand", "wrist"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !arm.contains(&b)
            {
                arm.push(b);
            }
        }
        if let Some(&last) = arm.last()
            && let Some(&prop) = tracked
                .iter()
                .find(|&&id| m.parent[id] == Some(last) && is_weapon_or_prop_name(&m.names[id]))
        {
            arm.push(prop);
        }
        if arm.len() >= 3 {
            out.push((format!("arm.{label}"), arm));
        }

        let mut leg = Vec::new();
        if let Some(p) = pelvis {
            leg.push(p);
        }
        for terms in [
            &["thigh", "upleg", "upper_leg", "hip"][..],
            &["shin", "calf", "lower_leg", "knee"][..],
            &["foot", "ankle"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !leg.contains(&b)
            {
                leg.push(b);
            }
        }
        if leg.len() >= 3 {
            out.push((format!("leg.{label}"), leg));
        }

        let mut quad_front = Vec::new();
        if let Some(p) = pelvis {
            quad_front.push(p);
        }
        if let Some(c) = chest
            && !quad_front.contains(&c)
        {
            quad_front.push(c);
        }
        for terms in [
            &[
                "front_left_thai",
                "front_right_thai",
                "foreleg",
                "front_upper",
            ][..],
            &["front_left_knee", "front_right_knee", "front_lower"][..],
            &["front_left_paw", "front_right_paw", "front_paw"][..],
        ] {
            if let Some(b) = find_bone(terms, lr)
                && !quad_front.contains(&b)
            {
                quad_front.push(b);
            }
        }
        if quad_front.len() >= 3 {
            out.push((format!("front.{label}"), quad_front));
        }
    }

    if out.is_empty() {
        let mut best_chain: Vec<usize> = Vec::new();
        for &id in tracked {
            let mut chain: Vec<usize> = std::iter::successors(Some(id), |&x| m.parent[x])
                .filter(|x| tracked_set.contains(x))
                .collect();
            chain.reverse();
            if chain.len() > best_chain.len() {
                best_chain = chain;
            }
        }
        if best_chain.len() >= 3 {
            out.push(("primary_chain".into(), best_chain));
        }
    }
    out
}

pub fn analyze_kinetics(
    m: &Model,
    cfg: &J,
    worlds: &[World],
    fps: f64,
    mass_model: &MassModel,
    exempt: &BTreeSet<usize>,
) -> R<KineticsReport> {
    let n = worlds.len();
    let dt = 1.0 / fps.max(1.0);

    let tracked: Vec<usize> = if !mass_model.bones.is_empty() {
        mass_model.bones.keys().copied().collect()
    } else {
        m.order.clone()
    };

    let mut pos: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut vel: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut acc: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut jerk: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut omega: BTreeMap<usize, Vec<V>> = BTreeMap::new();
    let mut alpha: BTreeMap<usize, Vec<V>> = BTreeMap::new();

    for &b in &tracked {
        let mut ps = Vec::with_capacity(n);
        let mut qs = Vec::with_capacity(n);
        let mut prev_q: Option<Q> = None;
        for w in worlds {
            let dc = w[b].decomp();
            let q = if let Some(pq) = prev_q
                && dc.q.dot(pq) < 0.0
            {
                Q(-dc.q.0, -dc.q.1)
            } else {
                dc.q
            };
            prev_q = Some(q);
            ps.push(w[b].1);
            qs.push(q);
        }

        let mut vs = vec![V::default(); n];
        let mut ws = vec![V::default(); n];
        for f in 0..n {
            if n >= 2 {
                if f == 0 {
                    vs[f] = (ps[1] - ps[0]) * fps;
                } else if f + 1 == n {
                    vs[f] = (ps[n - 1] - ps[n - 2]) * fps;
                } else {
                    vs[f] = (ps[f + 1] - ps[f - 1]) * (0.5 * fps);
                }
            }
            if f > 0 {
                let dq = qs[f - 1].inv() * qs[f];
                let mut dq = if dq.1 < 0.0 { Q(-dq.0, -dq.1) } else { dq };
                dq = dq.unit();
                let sin_half = dq.0.len();
                let ang = 2.0 * sin_half.atan2(dq.1);
                if sin_half > 1e-10 {
                    ws[f] = dq.0 * (ang / (sin_half * dt));
                }
            }
        }
        if n >= 2 {
            ws[0] = ws[1];
        }

        let mut as_vec = vec![V::default(); n];
        let mut alphas = vec![V::default(); n];
        for f in 1..n.saturating_sub(1) {
            as_vec[f] = (ps[f + 1] - ps[f] * 2.0 + ps[f - 1]) * (fps * fps);
            alphas[f] = (ws[f + 1] - ws[f - 1]) * (0.5 * fps);
        }

        let mut js = vec![V::default(); n];
        for f in 2..n.saturating_sub(2) {
            js[f] = (as_vec[f + 1] - as_vec[f - 1]) * (0.5 * fps);
        }

        pos.insert(b, ps);
        vel.insert(b, vs);
        acc.insert(b, as_vec);
        jerk.insert(b, js);
        omega.insert(b, ws);
        alpha.insert(b, alphas);
    }

    let mut max_lin_speed = 0.0f64;
    let mut max_lin_accel = 0.0f64;
    let mut max_ang_speed = 0.0f64;
    let mut max_lin_jerk = 0.0f64;
    let mut max_non_exempt_jerk = 0.0f64;

    let mut active_jerks = Vec::new();
    let mut active_alphas = Vec::new();
    for &b in &tracked {
        for f in 0..n {
            let sp = vel[&b][f].len();
            let ac = acc[&b][f].len();
            let om = omega[&b][f].len().to_degrees();
            let jk = jerk[&b][f].len();
            let al = alpha[&b][f].len().to_degrees();
            max_lin_speed = max_lin_speed.max(sp);
            max_lin_accel = max_lin_accel.max(ac);
            max_ang_speed = max_ang_speed.max(om);
            max_lin_jerk = max_lin_jerk.max(jk);
            if !exempt.contains(&f) {
                max_non_exempt_jerk = max_non_exempt_jerk.max(jk);
                if sp > 0.1 {
                    active_jerks.push(jk);
                    active_alphas.push(al);
                }
            }
        }
    }

    let p25 = |mut xs: Vec<f64>| -> f64 {
        if xs.is_empty() {
            return 0.0;
        }
        xs.sort_by(f64::total_cmp);
        xs[xs.len() / 4]
    };
    let jerk_thresh = 250.0f64.max(4.0 * p25(active_jerks)).min(2000.0);
    let alpha_thresh = 8000.0f64.max(4.0 * p25(active_alphas)).min(45000.0);
    let mut spike_by_frame: BTreeMap<usize, JerkSpike> = BTreeMap::new();
    for f in 2..n.saturating_sub(2) {
        if exempt.contains(&f) {
            continue;
        }
        for &b in &tracked {
            let jk = jerk[&b][f].len();
            let al = alpha[&b][f].len().to_degrees();
            if jk > jerk_thresh || al > alpha_thresh {
                let score = jk / jerk_thresh + al / alpha_thresh;
                let replace = spike_by_frame.get(&f).is_none_or(|old| {
                    let old_score = old.linear_jerk_m_s3 / jerk_thresh
                        + old.angular_accel_deg_s2 / alpha_thresh;
                    score > old_score
                });
                if replace {
                    spike_by_frame.insert(
                        f,
                        JerkSpike {
                            frame: f,
                            time_s: f as f64 / fps,
                            bone: m.names[b].clone(),
                            linear_jerk_m_s3: jk,
                            angular_accel_deg_s2: al,
                        },
                    );
                }
            }
        }
    }
    let mut jerk_spikes: Vec<JerkSpike> = spike_by_frame.into_values().collect();
    jerk_spikes.sort_by(|a, b| {
        b.linear_jerk_m_s3
            .total_cmp(&a.linear_jerk_m_s3)
            .then(a.frame.cmp(&b.frame))
    });
    jerk_spikes.truncate(8);

    // CoM trajectory, support polygon, floating/tipping & dash lean
    let total_m = mass_model.total_mass_kg.max(1e-6);
    let mut coms = Vec::with_capacity(n);
    for (f, w) in worlds.iter().enumerate() {
        let mut sum = V::default();
        for (&b, bm) in &mass_model.bones {
            sum = sum + w[b].pt(bm.local_com) * bm.mass_kg;
        }
        let c = if !mass_model.bones.is_empty() {
            sum * (1.0 / total_m)
        } else {
            let mut avg = V::default();
            for &b in &tracked {
                avg = avg + pos[&b][f];
            }
            avg * (1.0 / tracked.len().max(1) as f64)
        };
        coms.push(c);
    }

    let mut com_vel = vec![V::default(); n];
    let mut com_acc = vec![V::default(); n];
    for f in 0..n {
        if n >= 2 {
            com_vel[f] = if f == 0 {
                (coms[1] - coms[0]) * fps
            } else if f + 1 == n {
                (coms[n - 1] - coms[n - 2]) * fps
            } else {
                (coms[f + 1] - coms[f - 1]) * (0.5 * fps)
            };
        }
        if f > 0 && f + 1 < n {
            com_acc[f] = (coms[f + 1] - coms[f] * 2.0 + coms[f - 1]) * (fps * fps);
        }
    }

    let mut y_lo = f64::INFINITY;
    let mut y_hi = f64::NEG_INFINITY;
    for w in worlds {
        for &b in &tracked {
            y_lo = y_lo.min(w[b].1.1);
            y_hi = y_hi.max(w[b].1.1);
        }
    }
    let height = (y_hi - y_lo).max(0.5);
    let floor_y = cfg["floor_y"].opt_f(y_lo)?;

    // Collect explicit contact masks from cfg["feet"] or auto-detect foot bones
    let mut foot_masks: Vec<(usize, Vec<bool>)> = Vec::new();
    for foot in cfg["feet"].list()? {
        if let Ok(name) = foot["bone"].s()
            && let Ok(id) = m.id(name)
            && foot["contacts"] != J::Null
        {
            let flags: Vec<bool> = foot["contacts"]
                .items()?
                .iter()
                .map(J::flag)
                .collect::<R<_>>()?;
            if flags.len() == n {
                foot_masks.push((id, flags));
            }
        }
    }
    let foot_candidates: Vec<usize> = if foot_masks.is_empty() {
        tracked
            .iter()
            .copied()
            .filter(|&id| {
                let s = m.names[id].to_ascii_lowercase();
                ["foot", "ankle", "toe", "paw"]
                    .iter()
                    .any(|t| s.contains(t))
            })
            .collect()
    } else {
        vec![]
    };

    let pelvis_node = tracked
        .iter()
        .copied()
        .find(|&b| {
            let s = m.names[b].to_ascii_lowercase();
            s.contains("pelvis") || s.contains("hips")
        })
        .or_else(|| tracked.first().copied());
    let upper_node = tracked
        .iter()
        .copied()
        .find(|&b| {
            let s = m.names[b].to_ascii_lowercase();
            s.contains("chest") || s.contains("head") || s.contains("spine2")
        })
        .or_else(|| tracked.last().copied());

    let mut floating_frames = Vec::new();
    let mut tipping_frames = Vec::new();
    let mut dash_lean_active_frames = 0usize;
    let mut sum_expected_lean = 0.0;
    let mut sum_actual_lean = 0.0;
    let mut sum_align_err = 0.0;

    for (f, w) in worlds.iter().enumerate() {
        let mut contacts = Vec::new();
        let mut lowest_y = f64::INFINITY;
        for &b in &tracked {
            lowest_y = lowest_y.min(w[b].1.1);
        }
        if !foot_masks.is_empty() {
            for (id, mask) in &foot_masks {
                if mask[f] {
                    contacts.push((w[*id].1.0, w[*id].1.2));
                }
            }
        } else {
            for &id in &foot_candidates {
                let p = w[id].1;
                let sp = vel.get(&id).map_or(0.0, |v| v[f].len());
                if (p.1 - floor_y) <= 0.08 * height && sp <= 0.55 {
                    contacts.push((p.0, p.2));
                }
            }
        }

        let a_horiz = V(com_acc[f].0, 0.0, com_acc[f].2);
        let a_horiz_mag = a_horiz.len();
        let is_slow = com_vel[f].len() < 0.35 && a_horiz_mag < 1.5;

        if !exempt.contains(&f)
            && is_slow
            && (!foot_masks.is_empty() || !foot_candidates.is_empty())
        {
            if contacts.is_empty() {
                if (lowest_y - floor_y) > 0.08 * height && floating_frames.len() < 8 {
                    floating_frames.push(f);
                }
            } else {
                let hull = convex_hull_xz(contacts.clone());
                let raw_dist = point_to_hull_xz((coms[f].0, coms[f].2), &hull);
                let pad = if hull.len() == 1 {
                    0.08 * height
                } else {
                    0.04 * height
                };
                let margin = (raw_dist - pad).max(0.0);
                if margin > 0.12 * height {
                    tipping_frames.push((f, margin));
                }
            }
        }

        if !exempt.contains(&f) && a_horiz_mag > 2.5 {
            let expected_lean = (a_horiz_mag / 9.81).atan().to_degrees();
            let lean_vec = match (pelvis_node, upper_node) {
                (Some(p), Some(u)) if p != u => w[u].1 - w[p].1,
                _ => {
                    if !contacts.is_empty() {
                        let cx = contacts.iter().map(|c| c.0).sum::<f64>() / contacts.len() as f64;
                        let cz = contacts.iter().map(|c| c.1).sum::<f64>() / contacts.len() as f64;
                        coms[f] - V(cx, floor_y, cz)
                    } else {
                        V::Y
                    }
                }
            };
            let forward_comp = V(lean_vec.0, 0.0, lean_vec.2).dot(a_horiz.unit());
            let actual_lean = forward_comp.atan2(lean_vec.1.max(0.05)).to_degrees();
            dash_lean_active_frames += 1;
            sum_expected_lean += expected_lean;
            sum_actual_lean += actual_lean;
            sum_align_err += (expected_lean - actual_lean).abs();
        }
    }
    tipping_frames.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    tipping_frames.truncate(8);

    // Kinetic chain delay analysis
    let mut kinetic_chains = Vec::new();
    for (cname, c_bones) in discover_chains(m, &tracked) {
        let distal = *c_bones.last().unwrap();
        let distal_speeds: Vec<f64> = vel[&distal].iter().map(|v| v.len()).collect();
        let distal_peak = distal_speeds.iter().copied().fold(0.0f64, f64::max);
        if distal_peak <= 0.5 {
            continue;
        }
        let min_link_speed = (0.03 * distal_peak).max(0.05);
        let mut peak_times = Vec::with_capacity(c_bones.len());
        let mut bone_names = Vec::with_capacity(c_bones.len());
        for &b in &c_bones {
            let sp: Vec<f64> = vel[&b].iter().map(|v| v.len()).collect();
            let b_peak = sp.iter().copied().fold(0.0f64, f64::max);
            if b_peak < min_link_speed {
                continue;
            }
            bone_names.push(m.names[b].clone());
            let t = sub_frame_peak(&sp).map_or(0.0, |(_, ff)| ff / fps);
            peak_times.push(t);
        }
        if bone_names.len() < 2 {
            continue;
        }
        let step_delays_ms: Vec<f64> = peak_times
            .windows(2)
            .map(|w| (w[1] - w[0]) * 1000.0)
            .collect();
        let total_delay_ms = (peak_times.last().unwrap() - peak_times.first().unwrap()) * 1000.0;
        let max_abs_step = step_delays_ms
            .iter()
            .map(|d| d.abs())
            .fold(0.0f64, f64::max);
        let non_neg_steps = step_delays_ms.iter().filter(|&&d| d >= -5.0).count();
        let pattern = if total_delay_ms.abs() < 15.0 && max_abs_step < 15.0 {
            "simultaneous_stiff"
        } else if total_delay_ms <= -15.0 {
            "reversed"
        } else if total_delay_ms >= 15.0 && non_neg_steps * 2 >= step_delays_ms.len() {
            "sequential"
        } else {
            "mixed"
        };
        kinetic_chains.push(KineticChainReport {
            name: cname,
            bones: bone_names,
            peak_times_s: peak_times,
            step_delays_ms,
            total_delay_ms,
            pattern,
        });
    }

    // Whole-body & distal momentum vs follow-through duration
    let mut peak_lin_mom = 0.0f64;
    let mut peak_ang_mom = 0.0f64;
    for f in 0..n {
        let mut p_sum = V::default();
        let mut l_sum = V::default();
        for (&b, bm) in &mass_model.bones {
            let vb = vel[&b][f];
            p_sum = p_sum + vb * bm.mass_kg;
            let r = worlds[f][b].pt(bm.local_com) - coms[f];
            l_sum = l_sum + r.cross(vb * bm.mass_kg) + omega[&b][f] * (bm.mass_kg * bm.gyration_sq);
        }
        peak_lin_mom = peak_lin_mom.max(p_sum.len());
        peak_ang_mom = peak_ang_mom.max(l_sum.len());
    }

    // Select primary distal / weapon node by max peak angular/linear momentum
    let mut primary_node = None;
    let mut peak_distal_mom = 0.0f64;
    let mut peak_distal_frame = 0usize;
    let mut peak_distal_speed = 0.0f64;
    for &b in &tracked {
        let bm = mass_model.bones.get(&b);
        let mass_kg = bm.map_or(2.0, |x| x.mass_kg);
        let inertia = bm.map_or(0.25, |x| x.inertia_pivot);
        let eff_lever = bm.map_or(0.3, |x| x.local_com.len().max(0.25));
        for f in 0..n {
            let sp = vel[&b][f].len();
            let om = omega[&b][f].len();
            let l_est = inertia * om + mass_kg * eff_lever * sp * 0.35;
            if l_est > peak_distal_mom || (primary_node.is_none() && sp > peak_distal_speed) {
                peak_distal_mom = l_est;
                peak_distal_frame = f;
                peak_distal_speed = sp;
                primary_node = Some(b);
            }
        }
    }
    if let Some(b) = primary_node {
        peak_distal_speed = vel[&b][peak_distal_frame].len();
    }

    let (follow_through_ms, braking_torque_nm) = if let Some(b) = primary_node {
        let vs: Vec<f64> = vel[&b].iter().map(|v| v.len()).collect();
        let target_speed = 0.25 * peak_distal_speed;
        let mut non_exempt_steps = 0usize;
        let mut prev_v = peak_distal_speed;
        for (f, &cur_v) in vs.iter().enumerate().take(n).skip(peak_distal_frame + 1) {
            if !exempt.contains(&f) {
                non_exempt_steps += 1;
            }
            if cur_v <= target_speed {
                break;
            }
            if f > peak_distal_frame + 2 && cur_v > prev_v + 0.05 && cur_v < 0.7 * peak_distal_speed
            {
                break;
            }
            prev_v = cur_v;
        }
        let follow_s = non_exempt_steps as f64 * dt;
        let bm = mass_model.bones.get(&b);
        let inertia = bm.map_or(0.25, |x| x.inertia_pivot);
        let peak_decel_alpha = ((peak_distal_frame + 1)..n.min(peak_distal_frame + 6))
            .map(|f| alpha[&b][f].len())
            .fold(0.0f64, f64::max);
        let tau = (inertia * peak_decel_alpha).max(peak_distal_mom / follow_s.max(dt));
        (follow_s * 1000.0, tau)
    } else {
        (0.0, 0.0)
    };

    let mut expected_s = (peak_distal_mom / 80.0).clamp(0.08, 0.65);
    if mass_model.preset == MassPreset::HeavyWeapon || mass_model.prop_mass_kg >= 2.5 {
        expected_s = expected_s.max(0.18);
    }
    let expected_follow_through_ms = expected_s * 1000.0;
    let follow_through_ratio = (follow_through_ms / 1000.0) / expected_s;

    let heavy_context = mass_model.preset == MassPreset::HeavyWeapon
        || mass_model.prop_mass_kg >= 3.0
        || peak_distal_mom >= 12.0
        || braking_torque_nm >= 180.0;
    let style_hint = if peak_distal_speed > 1.5
        && heavy_context
        && (follow_through_ratio < 0.65 || follow_through_ms < 120.0)
    {
        "heavy_follow_through_deficit"
    } else if peak_distal_speed > 1.0 && peak_distal_mom < 6.0 && follow_through_ms < 130.0 {
        "snappy_light"
    } else {
        "balanced"
    };

    Ok(KineticsReport {
        exempt_count: exempt.len(),
        max_linear_speed_m_s: max_lin_speed,
        max_linear_accel_m_s2: max_lin_accel,
        max_angular_speed_deg_s: max_ang_speed,
        max_linear_jerk_m_s3: max_lin_jerk,
        max_non_exempt_jerk_m_s3: max_non_exempt_jerk,
        jerk_spikes,
        floating_frames,
        tipping_frames,
        dash_lean_active_frames,
        dash_expected_lean_deg: if dash_lean_active_frames > 0 {
            sum_expected_lean / dash_lean_active_frames as f64
        } else {
            0.0
        },
        dash_actual_lean_deg: if dash_lean_active_frames > 0 {
            sum_actual_lean / dash_lean_active_frames as f64
        } else {
            0.0
        },
        dash_alignment_error_deg: if dash_lean_active_frames > 0 {
            sum_align_err / dash_lean_active_frames as f64
        } else {
            0.0
        },
        kinetic_chains,
        peak_linear_momentum_kg_m_s: peak_lin_mom,
        peak_angular_momentum_kg_m2_s: peak_ang_mom,
        peak_distal_momentum_kg_m2_s: peak_distal_mom,
        peak_momentum_frame: peak_distal_frame,
        peak_distal_bone: primary_node.map(|b| m.names[b].clone()),
        peak_distal_speed_m_s: peak_distal_speed,
        follow_through_ms,
        expected_follow_through_ms,
        follow_through_ratio,
        braking_torque_nm,
        style_hint,
    })
}

impl KineticsReport {
    pub fn to_json(&self, mass_json: J) -> J {
        let mut kin = obj([
            ("exempt_frames_count", num(self.exempt_count)),
            ("max_linear_speed_m_s", J::Num(self.max_linear_speed_m_s)),
            ("max_linear_accel_m_s2", J::Num(self.max_linear_accel_m_s2)),
            (
                "max_angular_speed_deg_s",
                J::Num(self.max_angular_speed_deg_s),
            ),
            ("max_linear_jerk_m_s3", J::Num(self.max_linear_jerk_m_s3)),
            (
                "max_non_exempt_jerk_m_s3",
                J::Num(self.max_non_exempt_jerk_m_s3),
            ),
            ("jerk_spike_count", num(self.jerk_spikes.len())),
        ]);
        if !self.jerk_spikes.is_empty() {
            kin["jerk_spikes"] = arr(self.jerk_spikes.iter().map(|s| {
                obj([
                    ("frame", num(s.frame)),
                    ("time_s", J::Num(s.time_s)),
                    ("bone", st(&s.bone)),
                    ("linear_jerk_m_s3", J::Num(s.linear_jerk_m_s3)),
                    ("angular_accel_deg_s2", J::Num(s.angular_accel_deg_s2)),
                ])
            }));
        }

        let mut com = obj([
            ("floating_count", num(self.floating_frames.len())),
            ("tipping_count", num(self.tipping_frames.len())),
        ]);
        if !self.floating_frames.is_empty() {
            com["floating_frames"] = arr(self.floating_frames.iter().copied().map(num));
        }
        if !self.tipping_frames.is_empty() {
            com["tipping_frames"] = arr(self
                .tipping_frames
                .iter()
                .map(|&(f, d)| obj([("frame", num(f)), ("support_margin_m", J::Num(d))])));
        }
        if self.dash_lean_active_frames > 0 {
            com["dash_lean"] = obj([
                ("active_frames", num(self.dash_lean_active_frames)),
                (
                    "mean_expected_lean_deg",
                    J::Num(self.dash_expected_lean_deg),
                ),
                ("mean_actual_lean_deg", J::Num(self.dash_actual_lean_deg)),
                (
                    "mean_alignment_error_deg",
                    J::Num(self.dash_alignment_error_deg),
                ),
            ]);
        }

        let chains = arr(self.kinetic_chains.iter().map(|c| {
            obj([
                ("name", st(&c.name)),
                ("bones", arr(c.bones.iter().map(|s| st(s)))),
                (
                    "peak_times_s",
                    arr(c.peak_times_s.iter().map(|&t| J::Num(t))),
                ),
                (
                    "step_delays_ms",
                    arr(c.step_delays_ms.iter().map(|&d| J::Num(d))),
                ),
                ("total_delay_ms", J::Num(c.total_delay_ms)),
                ("pattern", st(c.pattern)),
            ])
        }));

        let momentum = obj([
            (
                "peak_linear_kg_m_s",
                J::Num(self.peak_linear_momentum_kg_m_s),
            ),
            (
                "peak_angular_kg_m2_s",
                J::Num(self.peak_angular_momentum_kg_m2_s),
            ),
            (
                "peak_distal_angular_kg_m2_s",
                J::Num(self.peak_distal_momentum_kg_m2_s),
            ),
            ("peak_frame", num(self.peak_momentum_frame)),
            (
                "primary_bone",
                self.peak_distal_bone.as_deref().map_or(J::Null, st),
            ),
            ("peak_speed_m_s", J::Num(self.peak_distal_speed_m_s)),
            ("follow_through_ms", J::Num(self.follow_through_ms)),
            (
                "expected_follow_through_ms",
                J::Num(self.expected_follow_through_ms),
            ),
            ("follow_through_ratio", J::Num(self.follow_through_ratio)),
            ("braking_torque_nm", J::Num(self.braking_torque_nm)),
            ("style_hint", st(self.style_hint)),
        ]);

        obj([
            ("mass_summary", mass_json),
            ("kinematics", kin),
            ("com_support", com),
            ("kinetic_chains", chains),
            ("momentum", momentum),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mesh, Model};

    fn arm_chain_model(with_weapon: bool) -> Model {
        let mut names = vec![
            "pelvis".into(),
            "chest".into(),
            "upper_arm.R".into(),
            "forearm.R".into(),
            "hand.R".into(),
        ];
        let mut parent = vec![None, Some(0), Some(1), Some(2), Some(3)];
        let mut order = vec![0, 1, 2, 3, 4];
        let mut rest = vec![
            Tr {
                t: V(0., 0.9, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(0., 0.4, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.2, 0.1, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.3, 0.0, 0.),
                ..Tr::default()
            },
            Tr {
                t: V(-0.25, 0.0, 0.),
                ..Tr::default()
            },
        ];
        let mut meshes = vec![];
        if with_weapon {
            names.push("heavy_greatsword".into());
            parent.push(Some(4));
            order.push(5);
            rest.push(Tr {
                t: V(-0.6, 0., 0.),
                ..Tr::default()
            });
            // Closed box 0.2 x 0.2 x 1.0 => volume 0.04 m^3 => steel ~312 kg or ~31 kg for 0.1x0.1x0.4
            let (hx, hy, hz) = (0.05, 0.05, 0.4);
            let verts = vec![
                V(-hx, -hy, -hz),
                V(hx, -hy, -hz),
                V(hx, hy, -hz),
                V(-hx, hy, -hz),
                V(-hx, -hy, hz),
                V(hx, -hy, hz),
                V(hx, hy, hz),
                V(-hx, hy, hz),
            ];
            let tris = vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [2, 3, 7],
                [2, 7, 6],
                [0, 4, 7],
                [0, 7, 3],
                [1, 2, 6],
                [1, 6, 5],
            ];
            meshes.push(Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 5,
                verts,
                normals: vec![],
                triangles: tris,
                weights: vec![],
                binds: vec![],
            });
        }
        Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names,
            parent,
            order,
            rest,
            meshes,
        }
    }

    fn world_from_angles(m: &Model, angles: &[f64]) -> World {
        let mut pose = m.rest.clone();
        for (i, &deg) in angles.iter().enumerate() {
            let (s, c) = (deg.to_radians() * 0.5).sin_cos();
            pose[i].q = pose[i].q * Q(V::Y * s, c);
        }
        m.world(&pose)
    }

    #[test]
    fn hitstop_and_impact_frames_exempt_jerk_spikes() {
        let m = arm_chain_model(false);
        let fps = 30.0;
        let worlds: Vec<World> = (0..30)
            .map(|f| {
                let a = if f < 15 { 0.0 } else { 120.0 };
                world_from_angles(&m, &[0.0, 0.0, a, 0.0, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let mm = crate::dynamics::mass::estimate(&m, &rest, MassPreset::Unarmed, &BTreeMap::new());
        let rep = analyze_kinetics(&m, &J::Null, &worlds, fps, &mm, &BTreeSet::new()).unwrap();
        assert!(!rep.jerk_spikes.is_empty());

        let job = parse(br#"{"impact_frames":[15],"impact_margin_frames":2}"#).unwrap();
        let exempt = build_exempt_frames(&job, &J::Null, 30, fps).unwrap();
        let ex_rep = analyze_kinetics(&m, &J::Null, &worlds, fps, &mm, &exempt).unwrap();
        assert!(ex_rep.jerk_spikes.is_empty());
    }

    #[test]
    fn heavy_weapon_sudden_stop_triggers_follow_through_deficit() {
        let m = arm_chain_model(true);
        let fps = 30.0;
        // Wind up, fast slash peak at f=14..15, dead stop at f=16
        let worlds: Vec<World> = (0..30)
            .map(|f| {
                let deg = if f <= 10 {
                    0.0
                } else if f <= 16 {
                    let u = (f - 10) as f64 / 6.0;
                    u * u * 160.0
                } else {
                    160.0
                };
                world_from_angles(&m, &[0.0, deg * 0.2, deg * 0.5, deg * 0.3, 0.0, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let mm =
            crate::dynamics::mass::estimate(&m, &rest, MassPreset::HeavyWeapon, &BTreeMap::new());
        let rep = analyze_kinetics(&m, &J::Null, &worlds, fps, &mm, &BTreeSet::new()).unwrap();
        assert_eq!(rep.style_hint, "heavy_follow_through_deficit");
    }

    #[test]
    fn kinetic_chain_distinguishes_sequential_vs_stiff() {
        let m = arm_chain_model(false);
        let fps = 30.0;
        let gauss = |f: usize, center: f64| (-0.5 * ((f as f64 - center) / 2.0).powi(2)).exp();
        let stiff_worlds: Vec<World> = (0..30)
            .map(|f| {
                let s: f64 = (0..=f).map(|k| gauss(k, 15.0)).sum::<f64>() * 15.0;
                world_from_angles(&m, &[0.0, s * 0.3, s * 0.4, s * 0.3, 0.0])
            })
            .collect();
        let seq_worlds: Vec<World> = (0..30)
            .map(|f| {
                let c1: f64 = (0..=f).map(|k| gauss(k, 8.0)).sum::<f64>() * 6.0;
                let c2: f64 = (0..=f).map(|k| gauss(k, 14.0)).sum::<f64>() * 22.0;
                let c3: f64 = (0..=f).map(|k| gauss(k, 20.0)).sum::<f64>() * 60.0;
                world_from_angles(&m, &[0.0, c1, c2, c3, 0.0])
            })
            .collect();
        let rest = m.world(&m.rest);
        let mm = crate::dynamics::mass::estimate(&m, &rest, MassPreset::Unarmed, &BTreeMap::new());
        let stiff =
            analyze_kinetics(&m, &J::Null, &stiff_worlds, fps, &mm, &BTreeSet::new()).unwrap();
        let seq = analyze_kinetics(&m, &J::Null, &seq_worlds, fps, &mm, &BTreeSet::new()).unwrap();
        assert_eq!(stiff.kinetic_chains[0].pattern, "simultaneous_stiff");
        assert_eq!(seq.kinetic_chains[0].pattern, "sequential");
        assert!(
            seq.kinetic_chains[0].total_delay_ms > 50.0,
            "total_delay_ms={}",
            seq.kinetic_chains[0].total_delay_ms
        );
    }
}
