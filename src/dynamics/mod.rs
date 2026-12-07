pub mod arc;
pub mod kinetics;
pub mod mass;

use crate::{
    R, fail,
    json::*,
    math::V,
    model::{Model, World},
};
use std::collections::BTreeMap;

pub struct DynamicsOutput {
    pub arc_metrics_json: J,
    pub dynamics_json: J,
    pub suggested_patches: Vec<J>,
}

pub fn parse_options(m: &Model, j: &J) -> R<(mass::MassPreset, BTreeMap<usize, f64>)> {
    let preset = mass::MassPreset::parse(&j["mass_preset"])?;
    let mut overrides = BTreeMap::new();
    if j["density_overrides"] != J::Null {
        for (name, val) in j["density_overrides"].obj()? {
            let v = val.f()?;
            if !v.is_finite() || v <= 0.0 {
                return fail("density_overrides values must be positive numbers");
            }
            overrides.insert(m.id(name)?, v);
        }
    }
    Ok((preset, overrides))
}

fn infer_primary_marker(
    m: &Model,
    worlds: &[World],
    mass_model: &mass::MassModel,
) -> Option<(String, usize, V)> {
    // Prefer rigid weapon/prop farthest vertex
    for mesh in &m.meshes {
        if mesh.binds.is_empty() && mass::is_weapon_or_prop_name(&m.names[mesh.node]) {
            let bone = m.parent[mesh.node].unwrap_or(mesh.node);
            if let Some(rest) = worlds.first() {
                let far = mesh
                    .verts
                    .iter()
                    .map(|&v| rest[mesh.node].pt(v))
                    .max_by(|a, b| {
                        (*a - rest[bone].1)
                            .len()
                            .total_cmp(&(*b - rest[bone].1).len())
                    });
                if let Some(tip) = far {
                    return Some((
                        format!("{}:tip", m.names[mesh.node]),
                        bone,
                        rest[bone].inv_dir(tip - rest[bone].1),
                    ));
                }
            }
        }
    }
    // Else pick tracked node with highest travel across the clip
    let mut best: Option<(f64, usize)> = None;
    let candidates: Vec<usize> = if !mass_model.bones.is_empty() {
        mass_model.bones.keys().copied().collect()
    } else {
        m.order.clone()
    };
    for b in candidates {
        let travel: f64 = worlds
            .windows(2)
            .map(|w| (w[1][b].1 - w[0][b].1).len())
            .sum();
        if best.is_none_or(|(t, _)| travel > t) {
            best = Some((travel, b));
        }
    }
    best.map(|(_, b)| (m.names[b].clone(), b, V::default()))
}

pub fn analyze(
    m: &Model,
    j: &J,
    cfg: &J,
    worlds: &[World],
    fps: f64,
    markers: &[(String, usize, V)],
) -> R<DynamicsOutput> {
    let (preset, overrides) = parse_options(m, j)?;
    let rest = m.world(&m.rest);
    let mass_model = mass::estimate(m, &rest, preset, &overrides);
    let exempt = kinetics::build_exempt_frames(j, cfg, worlds.len(), fps)?;
    let kin = kinetics::analyze_kinetics(m, cfg, worlds, fps, &mass_model, &exempt)?;

    let mut effective_markers = markers.to_vec();
    if effective_markers.is_empty()
        && let Some(auto) = infer_primary_marker(m, worlds, &mass_model)
    {
        effective_markers.push(auto);
    }

    let mut marker_reports = obj([]);
    let mut primary_arc: Option<(String, usize, arc::ArcMetrics)> = None;
    for (label, bone, offset) in &effective_markers {
        let pts: Vec<V> = worlds.iter().map(|w| w[*bone].pt(*offset)).collect();
        let metrics = arc::analyze_trajectory(&pts, fps, &exempt);
        marker_reports[label] = metrics.to_json();
        if primary_arc
            .as_ref()
            .is_none_or(|(_, _, prev)| metrics.total_arc_m > prev.total_arc_m)
        {
            primary_arc = Some((label.clone(), *bone, metrics));
        }
    }

    let arc_metrics_json = if let Some((label, _, primary)) = &primary_arc {
        let mut root = primary.to_json();
        root["primary_marker"] = st(label);
        if effective_markers.len() > 1 {
            root["markers"] = marker_reports;
        }
        root
    } else {
        obj([("active_frames", num(0)), ("markers", marker_reports)])
    };

    let mut patches = Vec::new();
    let n = worlds.len();
    let total_s = (n.saturating_sub(1) as f64 / fps.max(1.0)).max(3.0 / fps.max(1.0));

    if let Some((label, bone, primary)) = &primary_arc {
        let bone_name = &m.names[*bone];
        if primary.robotic_linear {
            let [lo, hi] = primary
                .active_window_frames
                .unwrap_or([0, n.saturating_sub(1)]);
            let mid = ((lo + hi) / 2).clamp(1.min(n.saturating_sub(1)), n.saturating_sub(1));
            patches.push(obj([
                ("op", st("game-timing")),
                (
                    "patch",
                    obj([
                        ("source_tell", num(lo)),
                        ("source_hit", num(mid)),
                        ("source_end", num(hi.max(mid))),
                        (
                            "timing",
                            obj([
                                ("tell_s", J::Num(total_s * 0.30)),
                                ("hit_s", J::Num(total_s * 0.25)),
                                ("recovery_s", J::Num(total_s * 0.45)),
                            ]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Robotic uniform spacing on '{label}' (uniformity={:.2}, peak/median={:.2}); remap timing with anticipation and follow-through.",
                        primary.uniformity_index, primary.peak_to_median_spacing
                    )),
                ),
            ]));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([
                        ("interpolation", st("bezier")),
                        (
                            "deltas",
                            arr([obj([
                                ("bone", st(bone_name)),
                                ("from_frame", num(lo)),
                                ("to_frame", num(mid)),
                                ("rot_deg", nums([0.0, 0.0, 0.0])),
                                ("ease_in_f", num(3)),
                                ("ease_out_f", num(4)),
                            ])]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Add anticipation curve and bezier easing to uniform linear arc on '{label}'."
                    )),
                ),
            ]));
        }

        if let Some(kink) = primary.kink_frames.first() {
            let from_f = kink.frame.saturating_sub(2);
            let to_f = (kink.frame + 2).min(n.saturating_sub(1));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([
                        ("compress_tol_deg", J::Num(0.6)),
                        (
                            "deltas",
                            arr([obj([
                                ("bone", st(bone_name)),
                                ("from_frame", num(from_f)),
                                ("to_frame", num(to_f)),
                                ("rot_deg", nums([0.0, 0.0, 0.0])),
                                ("ease_in_f", num(2)),
                                ("ease_out_f", num(2)),
                            ])]),
                        ),
                    ]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Trajectory kink detected on '{label}' at frame {} (turn={:.1} deg, kappa={:.2}); smooth window [{from_f}..{to_f}].",
                        kink.frame, kink.turn_deg, kink.curvature
                    )),
                ),
            ]));
        }
    }

    if let Some(spike) = kin.jerk_spikes.first() {
        let from_f = spike.frame.saturating_sub(2);
        let to_f = (spike.frame + 2).min(n.saturating_sub(1));
        patches.push(obj([
            ("op", st("clip-edit")),
            (
                "patch",
                obj([
                    ("compress_tol_deg", J::Num(0.8)),
                    (
                        "deltas",
                        arr([obj([
                            ("bone", st(&spike.bone)),
                            ("from_frame", num(from_f)),
                            ("to_frame", num(to_f)),
                            ("rot_deg", nums([0.0, 0.0, 0.0])),
                            ("ease_in_f", num(2)),
                            ("ease_out_f", num(2)),
                        ])]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Non-exempt jerk spike on '{}' at frame {} ({:.1} m/s^3); smooth or key-compress window.",
                    spike.bone, spike.frame, spike.linear_jerk_m_s3
                )),
            ),
        ]));
        patches.push(obj([
            ("op", st("retarget")),
            (
                "patch",
                obj([
                    ("rotation_sigma", J::Num(1.4)),
                    ("hit_frame", num(kin.peak_momentum_frame)),
                    ("hit_protect", num(2)),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Filter high-frequency popping near frame {} while protecting impact peak frame {}.",
                    spike.frame, kin.peak_momentum_frame
                )),
            ),
        ]));
    }

    if kin.style_hint == "heavy_follow_through_deficit" {
        let extra_s = ((kin.expected_follow_through_ms - kin.follow_through_ms) / 1000.0).max(0.15);
        let hit_t = (kin.peak_momentum_frame as f64 / fps.max(1.0)).clamp(1.0 / fps, total_s);
        let tell_s = (hit_t * 0.6).max(0.05);
        let hit_s = (hit_t - tell_s).max(0.05);
        let rec_s = ((total_s - hit_t) + extra_s).max(kin.expected_follow_through_ms / 1000.0);
        let end_f = n.saturating_sub(1);
        patches.push(obj([
            ("op", st("game-timing")),
            (
                "patch",
                obj([
                    ("source_tell", num((tell_s * fps).round() as usize)),
                    ("source_hit", num(kin.peak_momentum_frame)),
                    ("source_end", num(end_f)),
                    (
                        "timing",
                        obj([
                            ("tell_s", J::Num(tell_s)),
                            ("hit_s", J::Num(hit_s)),
                            ("recovery_s", J::Num(rec_s)),
                        ]),
                    ),
                ]),
            ),
            (
                "reason",
                st(&format!(
                    "Heavy momentum follow-through deficit (ratio={:.2}, braking_torque={:.0} Nm); extend recovery duration for weighty deceleration.",
                    kin.follow_through_ratio, kin.braking_torque_nm
                )),
            ),
        ]));
        if let Some(bone) = &kin.peak_distal_bone {
            let from_f = kin.peak_momentum_frame;
            let to_f = (from_f + ((extra_s * fps).ceil() as usize).max(4)).min(end_f.max(from_f));
            patches.push(obj([
                ("op", st("clip-edit")),
                (
                    "patch",
                    obj([(
                        "deltas",
                        arr([obj([
                            ("bone", st(bone)),
                            ("from_frame", num(from_f)),
                            ("to_frame", num(to_f)),
                            ("rot_deg", nums([0.0, 0.0, 0.0])),
                            ("ease_in_f", num(1)),
                            ("ease_out_f", num(5)),
                        ])]),
                    )]),
                ),
                (
                    "reason",
                    st(&format!(
                        "Extend heavy follow-through arc on '{bone}' over frames [{from_f}..{to_f}] instead of abrupt stop."
                    )),
                ),
            ]));
        }
    }

    if let Some(chain) = kin
        .kinetic_chains
        .iter()
        .find(|c| matches!(c.pattern, "simultaneous_stiff" | "reversed"))
        && chain.bones.len() >= 3
    {
        let mut weights = obj([]);
        let last_idx = chain.bones.len() - 1;
        for (idx, name) in chain.bones.iter().enumerate() {
            let w = 1.0 - 0.25 * (idx as f64 / last_idx as f64);
            weights[name] = J::Num(w);
        }
        patches.push(obj([
            ("op", st("retarget")),
            ("patch", obj([("bone_weights", weights)])),
            (
                "reason",
                st(&format!(
                    "Kinetic chain '{}' has {} timing (total lag {:.1} ms); stagger proximal-to-distal follow weights.",
                    chain.name, chain.pattern, chain.total_delay_ms
                )),
            ),
        ]));
    }

    if !kin.tipping_frames.is_empty() || !kin.floating_frames.is_empty() {
        let pelvis = m
            .names
            .iter()
            .find(|n| {
                let l = n.to_ascii_lowercase();
                l.contains("pelvis") || l.contains("hips")
            })
            .map(String::as_str)
            .unwrap_or_else(|| &m.names[0]);
        let bad_f = kin
            .tipping_frames
            .first()
            .map(|x| x.0)
            .or_else(|| kin.floating_frames.first().copied())
            .unwrap_or(0);
        patches.push(obj([
            ("op", st("clip-edit")),
            (
                "patch",
                obj([(
                    "deltas",
                    arr([obj([
                        ("bone", st(pelvis)),
                        ("from_frame", num(bad_f.saturating_sub(2))),
                        ("to_frame", num((bad_f + 2).min(n.saturating_sub(1)))),
                        (
                            "trans",
                            nums(if !kin.floating_frames.is_empty() {
                                [0.0, -0.05, 0.0]
                            } else {
                                [0.0, 0.0, 0.0]
                            }),
                        ),
                        ("ease_in_f", num(2)),
                        ("ease_out_f", num(2)),
                    ])]),
                )]),
            ),
            (
                "reason",
                st(&format!(
                    "CoM support-polygon / floor contact anomaly around frame {bad_f}; adjust pelvis balance."
                )),
            ),
        ]));
    }

    let dynamics_json = kin.to_json(mass_model.summary_json(m));
    Ok(DynamicsOutput {
        arc_metrics_json,
        dynamics_json,
        suggested_patches: patches,
    })
}
