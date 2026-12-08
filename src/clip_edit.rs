use crate::kinematics::{axis, range, vec3, weight};
use crate::{R, fail, json::*, math::*, model::*, timeline::smoothstep, tracks::rate};
use std::path::Path;

fn blend(a: Tr, b: Tr, w: f64) -> Tr {
    Tr {
        q: a.q.slerp(b.q, w),
        t: a.t.lerp(b.t, w),
        s: a.s.lerp(b.s, w),
    }
}
fn opposite(name: &str) -> Option<String> {
    for (l, r) in [(".L", ".R"), ("_L", "_R"), (".l", ".r"), ("_l", "_r")] {
        for (a, b) in [(l, r), (r, l)] {
            if let Some(base) = name.strip_suffix(a) {
                return Some(format!("{base}{b}"));
            }
        }
    }
    for (a, b) in [
        ("Left", "Right"),
        ("Right", "Left"),
        ("left", "right"),
        ("right", "left"),
    ] {
        if name.contains(a) {
            return Some(name.replacen(a, b, 1));
        }
    }
    None
}

/// Resample pose sequence according to piecewise-linear `[source_frame, output_frame]` pairs.
fn retime_poses(m: &Model, poses: &[Vec<Tr>], spec: &J) -> R<Vec<Vec<Tr>>> {
    let n = poses.len();
    let mut keys: Vec<[f64; 2]> = Vec::new();
    for item in spec.items()? {
        let p = item.numbers::<2>()?;
        if !p[0].is_finite() || !p[1].is_finite() || p[0] < 0.0 || p[1] < 0.0 {
            return fail("retime frames must be non-negative");
        }
        if p[0] > (n.saturating_sub(1)) as f64 + 1e-6 {
            return fail("retime source frame outside clip range");
        }
        if let Some(prev) = keys.last()
            && (p[0] <= prev[0] || p[1] <= prev[1])
        {
            return fail("retime pairs must strictly increase");
        }
        keys.push(p);
    }
    if keys.len() < 2 {
        return fail("retime requires at least two [source, output] pairs");
    }
    if keys[0][1] > 0.0 && keys[0][0] > 0.0 {
        keys.insert(0, [0.0, 0.0]);
    }
    let last_out = keys.last().unwrap()[1].round() as usize;
    let new_n = last_out + 1;
    if new_n < 2 || new_n > 36001 || new_n.saturating_mul(m.rest.len()) > 1_000_000 {
        return fail("retimed clip exceeds pose budget");
    }
    let mut out = Vec::with_capacity(new_n);
    for f in 0..new_n {
        let of = f as f64;
        let src_f = if of <= keys[0][1] {
            keys[0][0]
        } else if of >= keys.last().unwrap()[1] {
            keys.last().unwrap()[0]
        } else {
            let idx = keys
                .partition_point(|k| k[1] <= of)
                .clamp(1, keys.len() - 1);
            let (a, b) = (keys[idx - 1], keys[idx]);
            let u = ((of - a[1]) / (b[1] - a[1]).max(1e-9)).clamp(0.0, 1.0);
            a[0] + (b[0] - a[0]) * u
        };
        let lo = (src_f.floor() as usize).min(n - 1);
        let hi = (lo + 1).min(n - 1);
        let u = (src_f - lo as f64).clamp(0.0, 1.0);
        let mut frame = Vec::with_capacity(m.rest.len());
        for j in 0..m.rest.len() {
            frame.push(blend(poses[lo][j], poses[hi][j], u));
        }
        out.push(frame);
    }
    Ok(out)
}

/// Apply Gaussian quaternion smoothing over targeted frame spans and bones while protecting impact frames.
fn apply_smooth_spans(m: &Model, poses: &mut [Vec<Tr>], spans: &J) -> R<()> {
    use std::collections::BTreeSet;
    let n = poses.len();
    for sp in spans.list()? {
        let (from, to) = range(sp, n)?;
        let sigma = sp["sigma"].opt_f(1.4)?;
        if !(0.1..=12.0).contains(&sigma) {
            return fail("smooth_spans sigma must be within 0.1..=12.0");
        }
        let margin = sp["hit_protect_margin"].opt_u(1)?;
        if margin > 10 {
            return fail("hit_protect_margin must be 0..=10");
        }
        let mut protected = BTreeSet::new();
        for hf in sp["hit_protect_frames"].list()? {
            let f = hf.u()?;
            if f < n {
                for k in f.saturating_sub(margin)..=(f + margin).min(n - 1) {
                    protected.insert(k);
                }
            }
        }
        let targets: Vec<usize> = if let Ok(bname) = sp["bone"].s() {
            vec![m.id(bname)?]
        } else {
            (0..m.rest.len()).collect()
        };
        let radius = (sigma * 3.0).ceil() as usize;
        let span_len = to - from;
        for id in targets {
            let input: Vec<Q> = poses.iter().map(|p| p[id].q).collect();
            let mut filtered = Vec::with_capacity(n);
            for i in 0..n {
                let mut xyz = V::default();
                let mut w = 0.0;
                for k in i.saturating_sub(radius)..=(i + radius).min(n - 1) {
                    let sign = if input[i].dot(input[k]) < 0.0 {
                        -1.0
                    } else {
                        1.0
                    };
                    let weight = sign * (-0.5 * (k.abs_diff(i) as f64 / sigma).powi(2)).exp();
                    xyz = xyz + input[k].0 * weight;
                    w += input[k].1 * weight;
                }
                filtered.push(Q(xyz, w).unit());
            }
            for i in from..=to {
                if protected.contains(&i) {
                    continue;
                }
                let mut q = filtered[i];
                if let Some(&anchor) = protected.iter().min_by_key(|&&p| i.abs_diff(p)) {
                    let dist = i.abs_diff(anchor) as f64;
                    let weight = (-0.5 * (dist / sigma).powi(2)).exp();
                    q = (Q::default().slerp(input[anchor] * filtered[anchor].inv(), weight) * q)
                        .unit();
                }
                let edge_w = if span_len >= 4 {
                    let edge = (i.abs_diff(from).min(i.abs_diff(to)) + 1) as f64;
                    (edge / 2.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                poses[i][id].q = input[i].slerp(q, edge_w).unit();
            }
        }
    }
    Ok(())
}

pub(crate) fn metadata(src: &J, clip: &Clip, n: usize, fps: f64) -> R<(J, J)> {
    let mut events = src["extras"]["formframe_events"].clone();
    let mut qa = clip.qa.clone();
    if let J::Obj(_) = &events {
        let old = rate(&events["fps"], fps)?;
        let frame = |i: usize| num(((i as f64 * fps / old).round() as usize).min(n - 1));
        for k in ["tell_end_frame", "hit_frame"] {
            if let Ok(i) = events[k].u() {
                events[k] = frame(i);
            }
        }
        if let Ok(i) = events["hit_frame"].u() {
            events["hit_s"] = J::Num(i as f64 / fps);
        }
        if let J::Obj(feet) = &mut events["foot_contacts"] {
            for spans in feet.values_mut() {
                let mut remapped = vec![];
                for span in spans.items()? {
                    let [a, b] = crate::timeline::pair(span)?;
                    // Match the nearest source frame used by contact-mask resampling.
                    let boundary =
                        |f: usize| (((f as f64 - 0.5) * fps / old).ceil() as usize).min(n);
                    let lo = boundary(a);
                    let hi = boundary(b.saturating_add(1));
                    if lo < hi {
                        remapped.push(arr([num(lo), num(hi - 1)]));
                    }
                }
                *spans = arr(remapped);
            }
        }
        events["fps"] = J::Num(fps);
        events["duration_s"] = J::Num((n - 1) as f64 / fps);
    }
    if let Ok(old) = qa["fps"].f()
        && old != fps
    {
        for k in ["hit_frame", "tell_frames"] {
            if let Ok(i) = qa[k].u() {
                qa[k] = num(((i as f64 * fps / old).round() as usize).min(n - 1));
            }
        }
        if let J::Arr(feet) = &mut qa["feet"] {
            for foot in feet {
                for k in ["contacts", "contact_ids"] {
                    if let J::Arr(values) = &foot[k]
                        && !values.is_empty()
                    {
                        foot[k] = arr((0..n).map(|i| {
                            values[((i as f64 * old / fps).round() as usize).min(values.len() - 1)]
                                .clone()
                        }));
                    }
                }
            }
        }
        qa["fps"] = J::Num(fps);
    }
    Ok((events, qa))
}

pub fn edit(m: &Model, j: &J) -> R<J> {
    if m.rest.is_empty() {
        return fail("clip-edit needs at least one node");
    }
    let has_source = j["source_clip"] != J::Null;
    let has_keyposes = j["keyposes"] != J::Null;
    if !has_source && !has_keyposes {
        return fail("clip-edit requires source_clip or keyposes");
    }
    let fps = rate(&j["fps"], 30.)?;
    let mut max_morph_f = 0usize;
    for entry in j["morph_keys"].list()? {
        for key in entry["keys"].items()? {
            max_morph_f = max_morph_f.max(key.items()?.first().ok_or("empty morph key")?.u()?);
        }
    }

    let (src_clip, src_anim) = if has_source {
        let source = j["source_clip"].s()?;
        let clip = m.clip(source)?;
        let anim = if source == "@rest" {
            None
        } else {
            Some(m.animation(source)?)
        };
        (Some(clip), anim)
    } else {
        (None, None)
    };

    let mut applied = vec![];
    let mut poses = if has_keyposes {
        let base_poses = if let Some(ref clip) = src_clip {
            let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
            if let Ok(req_n) = j["frames"].u() {
                last = last.max(req_n.saturating_sub(1) as f64);
            }
            if last > 36000. || ((last as usize) + 1).saturating_mul(m.rest.len()) > 1_000_000 {
                return fail("clip exceeds pose budget");
            }
            let bn = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
            Some(
                (0..bn)
                    .map(|i| {
                        clip.pose(
                            m,
                            if i + 1 == bn && clip.duration > 0.0 {
                                clip.duration
                            } else {
                                i as f64 / fps
                            },
                        )
                    })
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        let (syn, sn) = crate::pose_synth::synthesize(m, base_poses.as_deref(), j, fps)?;
        if max_morph_f >= sn {
            return fail("morph_keys exceed synthesized keyposes frame range");
        }
        applied.push(st("keyposes"));
        syn
    } else {
        let clip = src_clip.as_ref().unwrap();
        let mut last = (clip.duration * fps).round().max(max_morph_f as f64);
        if let Ok(req_n) = j["frames"].u() {
            last = last.max(req_n.saturating_sub(1) as f64);
        }
        if last > 36000. || ((last as usize) + 1).saturating_mul(m.rest.len()) > 1_000_000 {
            return fail("clip exceeds pose budget");
        }
        let n = (last as usize).max(usize::from(clip.duration > 0.)) + 1;
        (0..n)
            .map(|i| {
                clip.pose(
                    m,
                    if i + 1 == n && clip.duration > 0.0 {
                        clip.duration
                    } else {
                        i as f64 / fps
                    },
                )
            })
            .collect()
    };
    if j["retime"] != J::Null {
        poses = retime_poses(m, &poses, &j["retime"])?;
        applied.push(st("retime"));
    }
    let n = poses.len();
    let mut warnings = vec![];
    let layer = &j["layer"];
    if *layer != J::Null {
        let external = layer["model"]
            .s()
            .ok()
            .map(|p| Model::rig(Path::new(p)))
            .transpose()?;
        let other = external.as_ref().unwrap_or(m);
        let overlay = other.clip(layer["clip"].s()?)?;
        let same_layout =
            external.is_none() || (other.names == m.names && other.parent == m.parent);
        let mut mapped = vec![None; m.rest.len()];
        for k in layer["bones"].items()? {
            let name = k.s()?;
            mapped[m.id(name)?] = Some(other.id(name)?);
        }
        if layer["include_children"] == J::Bool(true) {
            for &i in &m.order {
                if mapped[i].is_none() && m.parent[i].is_some_and(|p| mapped[p].is_some()) {
                    mapped[i] = Some(if same_layout {
                        i
                    } else {
                        other.id(&m.names[i])?
                    });
                }
            }
        }
        let w = weight(&layer["weight"])?;
        for (f, pose) in poses.iter_mut().enumerate() {
            let p = overlay.pose(other, f as f64 / fps);
            for (i, k) in mapped.iter().enumerate() {
                if let Some(k) = k {
                    pose[i] = blend(pose[i], p[*k], w)
                }
            }
        }
        applied.push(st("layer"));
    }
    for d in j["deltas"].list()? {
        let i = m.id(d["bone"].s()?)?;
        let (a, b) = range(d, n)?;
        if d["rot_deg"] == J::Null && d["trans"] == J::Null {
            return fail("delta needs rot_deg or trans");
        }
        let r = vec3(&d["rot_deg"])?;
        let q = axis(V(0., 0., 1.), r.2) * axis(V::Y, r.1) * axis(V(1., 0., 0.), r.0);
        let t = vec3(&d["trans"])?;
        let ease = |f: usize, k: usize| {
            if k == 0 {
                1.
            } else {
                smoothstep(f as f64 / k as f64)
            }
        };
        let (ein, eout) = (d["ease_in_f"].opt_u(0)?, d["ease_out_f"].opt_u(0)?);
        for (f, p) in poses[a..=b].iter_mut().enumerate() {
            let w = ease(f, ein).min(ease(b - a - f, eout));
            p[i].q = (p[i].q * Q::default().slerp(q, w)).unit();
            p[i].t = p[i].t + t * w;
        }
        applied.push(st("delta"));
    }
    for hand in j["hand_poses"].list()? {
        let left = hand["side"].s()? == "L";
        let preset = hand["preset"].s()?;
        let w = weight(&hand["strength"])?;
        let (a, b) = range(hand, n)?;
        let mut found = false;
        for (i, name) in m.names.iter().enumerate() {
            let s = name.to_lowercase();
            if crate::model::side(name) != Some(left)
                || ![
                    "index", "middle", "ring", "pinky", "little", "thumb", "finger",
                ]
                .iter()
                .any(|k| s.contains(k))
            {
                continue;
            }
            let deg = if preset == "open" || (preset == "point" && s.contains("index")) {
                0.
            } else if s.contains("thumb") {
                30.
            } else if preset == "grip" {
                45.
            } else {
                70.
            };
            let curl = axis(
                if s.contains("thumb") {
                    V::Y
                } else {
                    V(1., 0., 0.)
                },
                deg,
            );
            for p in &mut poses[a..=b] {
                p[i].q = p[i].q.slerp(m.rest[i].q * curl, w)
            }
            found = true;
        }
        if found {
            applied.push(st("hand_pose"))
        } else {
            warnings.push(st(&format!(
                "no finger bones for side {}",
                hand["side"].s()?
            )))
        }
    }
    if j["breathing"] != J::Null || j["idle_sway"] != J::Null || j["look_at"] != J::Null {
        let roles = crate::pose_synth::RigRoles::resolve(m);
        if crate::micro_motion::apply_breathing(m, &roles, &mut poses, fps, &j["breathing"])? {
            applied.push(st("breathing"));
        }
        if crate::micro_motion::apply_idle_sway(m, &roles, &mut poses, fps, &j["idle_sway"])? {
            applied.push(st("idle_sway"));
        }
        if crate::micro_motion::apply_look_at(m, &roles, &mut poses, fps, &j["look_at"])? {
            applied.push(st("look_at"));
        }
    }
    if !j["smooth_spans"].list()?.is_empty() {
        apply_smooth_spans(m, &mut poses, &j["smooth_spans"])?;
        applied.push(st("smooth_spans"));
    }
    let (mut events, mut qa) = match (&src_clip, src_anim) {
        (Some(clip), Some(src)) => metadata(src, clip, n, fps)?,
        _ => (J::Null, J::Null),
    };
    if j["mirror"] == J::Bool(true) {
        let mut ids = std::collections::BTreeMap::new();
        for (i, name) in m.names.iter().enumerate() {
            ids.entry(name.as_str())
                .and_modify(|id| *id = None)
                .or_insert(Some(i));
        }
        let pairs = m
            .names
            .iter()
            .enumerate()
            .map(
                |(i, name)| match opposite(name).and_then(|key| ids.get(key.as_str()).copied()) {
                    None => Ok(i),
                    Some(Some(other)) => Ok(other),
                    Some(None) => fail("ambiguous mirrored bone name"),
                },
            )
            .collect::<R<Vec<_>>>()?;
        let mirror_name = |name: &str| -> R<J> { Ok(st(&format!("#{}", pairs[m.id(name)?]))) };
        if let J::Obj(feet) = &events["foot_contacts"] {
            let mut swapped = obj([]);
            for (name, v) in feet {
                swapped[mirror_name(name)?.s()?] = v.clone();
            }
            events["foot_contacts"] = swapped;
        }
        if let J::Obj(_) = &qa {
            if let J::Arr(feet) = &mut qa["feet"] {
                for foot in feet {
                    foot["bone"] = mirror_name(foot["bone"].s()?)?;
                }
            }
            if let Ok(name) = qa["event_marker"].s() {
                qa["event_marker"] = mirror_name(name)?;
            }
        }
        for pose in &mut poses {
            let src = pose.clone();
            for (p, &k) in pose.iter_mut().zip(&pairs) {
                *p = src[k];
                p.t.0 = -p.t.0;
                p.q.0.1 = -p.q.0.1;
                p.q.0.2 = -p.q.0.2;
            }
        }
        applied.push(st("mirror"));
    }
    let ik_report = apply_ik_targets(m, &mut poses, &j["ik_targets"])?;
    if ik_report.is_some() {
        applied.push(st("ik_targets"));
    }
    if j["loop_blend_frames"] != J::Null {
        let count = j["loop_blend_frames"].u()?.min(n.saturating_sub(1));
        if j["loop_blend_frames"].u()? == 0 {
            return fail("loop_blend_frames must be positive");
        }
        let first = poses[0].clone();
        for (k, pose) in poses[n - count..].iter_mut().enumerate() {
            let w = smoothstep((k + 1) as f64 / count as f64);
            for (p, &start) in pose.iter_mut().zip(&first) {
                *p = blend(*p, start, w)
            }
        }
        applied.push(st("loop_blend"));
    }
    let mut physics_baked = None;
    if j["bake_physics"] != J::Null {
        let (report, phys_warn) =
            crate::physics::bake_clip(m, &mut poses, fps, &j["bake_physics"])?;
        applied.push(st("bake_physics"));
        for w in phys_warn {
            warnings.push(st(&w));
        }
        physics_baked = Some(report);
    }
    let tolerance = if j["compress_tol_deg"] != J::Null {
        let deg = j["compress_tol_deg"].f()?;
        let meters = j["compress_tol_m"].opt_f(0.001)?;
        let units = crate::quality::params(j)?["meters_per_unit"]
            .opt_f(qa["meters_per_unit"].opt_f(1.)?)?;
        if deg < 0. || meters < 0. || units <= 0. {
            return fail("invalid compression tolerance or units");
        }
        applied.push(st("compress"));
        Some((deg, meters / units))
    } else {
        None
    };
    let mut morph = std::collections::BTreeMap::new();
    let mut authored = std::collections::BTreeSet::new();
    for entry in j["morph_keys"].list()? {
        let node = m.id(entry["node"].s()?)?;
        let target = entry["target"].u()?;
        let defaults = m.morph_defaults(node)?;
        let width = defaults.len();
        if target >= width || !authored.insert((node, target)) {
            return fail("duplicate or invalid morph target");
        }
        if width.saturating_mul(n) > 4000000 {
            return fail("morph clip exceeds sample budget");
        }
        let values = morph.entry(node).or_insert_with(|| {
            (0..n)
                .flat_map(|f| {
                    if let Some(ref clip) = src_clip {
                        clip.weights(node, f as f64 / fps, &defaults)
                    } else {
                        defaults.clone()
                    }
                    .into_iter()
                    .map(|v| v as f32)
                })
                .collect::<Vec<_>>()
        });
        let keys = entry["keys"]
            .items()?
            .iter()
            .map(|k| k.numbers::<2>())
            .collect::<R<Vec<_>>>()?;
        if keys.is_empty() || keys.windows(2).any(|s| s[0][0] >= s[1][0]) {
            return fail("morph frames must increase");
        }
        for (f, row) in values.chunks_exact_mut(width).enumerate() {
            let hi = keys
                .partition_point(|k| k[0] < (f as f64))
                .min(keys.len() - 1);
            let a = keys[hi.saturating_sub(1)];
            let b = keys[hi];
            let u = if b[0] > a[0] {
                ((f as f64 - a[0]) / (b[0] - a[0])).clamp(0., 1.)
            } else {
                0.
            };
            row[target] =
                (a[1] + (b[1] - a[1]) * crate::timeline::ease(&entry["curve"], u)?) as f32;
        }
    }
    if !morph.is_empty() {
        applied.push(st("morph_keys"))
    }
    let (before, after) = export_animation(
        m,
        j["clip"].s()?,
        fps,
        &poses,
        j["interpolation"].s().ok() == Some("bezier"),
        Path::new(j["output"].s()?),
        AnimationOptions {
            keep_static_bones: j["keep_static_bones"] == J::Bool(true),
            qa: (qa != J::Null).then_some(&qa),
            events: (events != J::Null).then_some(&events),
            tolerance,
            source: src_anim,
            morph,
        },
    )?;
    let mut res = obj([
        ("frames", num(n)),
        ("fps", J::Num(fps)),
        ("keyframes_before", num(before)),
        ("keyframes_after", num(after)),
        ("warnings", arr(warnings)),
        ("applied_edits", arr(applied)),
    ]);
    if let Some(pb) = physics_baked {
        res["physics_baked"] = pb;
    }
    if let Some(r) = ik_report {
        res["ik_report"] = r;
    }
    Ok(res)
}

/// World-target two-bone IK over a frame window (`ik_targets`), shared solver `kinematics::ik`.
/// Targets are clip/model space: `target_pos` + `target_offset`, or `target_bone` (+ bone-local offset).
fn apply_ik_targets(m: &Model, poses: &mut [Vec<Tr>], spec: &J) -> R<Option<J>> {
    let goals = spec.list()?;
    if goals.is_empty() {
        return Ok(None);
    }
    let n = poses.len();
    let mut report = vec![];
    for (gi, g) in goals.iter().enumerate() {
        let what = format!("ik_targets[{gi}]");
        let bones = g["bones"].items()?;
        if bones.len() != 3 {
            return fail(&format!(
                "{what}.bones needs [upper, lower, end] bone names"
            ));
        }
        let mut ids = [0; 3];
        for (k, b) in bones.iter().enumerate() {
            ids[k] = m.id(b.s()?)?;
        }
        if g["target_actor"] != J::Null {
            return fail(&format!(
                "{what}: clip-edit targets use target_pos or target_bone (target_actor is shot-only)"
            ));
        }
        let has_pos = g["target_pos"] != J::Null;
        let target_bone = g["target_bone"].s().ok().map(|b| m.id(b)).transpose()?;
        if has_pos == target_bone.is_some() {
            return fail(&format!(
                "{what} needs exactly one of target_pos or target_bone"
            ));
        }
        let offset = vec3(&g["target_offset"])?;
        let fixed = if has_pos {
            Some(V::from(g["target_pos"].numbers::<3>()?) + offset)
        } else {
            None
        };
        let pole: Option<V> = if g["pole"] == J::Null {
            None
        } else {
            Some(g["pole"].numbers::<3>()?.into())
        };
        let w = weight(&g["weight"])?;
        let (a, b) = range(g, n)?;
        let (ein, eout) = (g["ease_in_f"].opt_u(0)?, g["ease_out_f"].opt_u(0)?);
        let ease = |d: usize, k: usize| {
            if k == 0 {
                1.
            } else {
                smoothstep(d as f64 / k as f64)
            }
        };
        let (mut checked, mut max_err, mut sum) = (0usize, 0f64, 0f64);
        for (f, pose) in poses.iter_mut().enumerate().take(b + 1).skip(a) {
            let env = w * ease(f - a, ein).min(ease(b - f, eout));
            if env <= 0. {
                continue;
            }
            let goal = fixed.unwrap_or_else(|| {
                let world = m.world(pose);
                world[target_bone.unwrap()].pt(offset)
            });
            let mut solved = pose.clone();
            crate::kinematics::ik(
                m,
                &mut solved,
                ids,
                goal,
                pole.unwrap_or(V(0., 0., 1.)),
                pole.is_some(),
            );
            for &i in &ids {
                pose[i].q = if env >= 1. - 1e-9 {
                    solved[i].q
                } else {
                    pose[i].q.slerp(solved[i].q, env).unit()
                };
            }
            if env >= 0.999 {
                let err = (m.world(pose)[ids[2]].1 - goal).len();
                checked += 1;
                max_err = max_err.max(err);
                sum += err;
            }
        }
        report.push(obj([
            ("bones", arr(ids.iter().map(|&i| st(&m.names[i])))),
            ("frames", arr([num(a), num(b)])),
            ("frames_checked", num(checked)),
            ("max_error_m", J::Num(max_err)),
            (
                "mean_error_m",
                J::Num(if checked > 0 {
                    sum / checked as f64
                } else {
                    0.
                }),
            ),
        ]));
    }
    Ok(Some(arr(report)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn curve_reduction_and_loop_endpoints() {
        let mut keys = [[0.; 4]; 5];
        for (i, k) in keys.iter_mut().enumerate() {
            k[0] = i as f64;
        }
        for cubic in [false, true] {
            assert_eq!(reduce(&keys, "translation", cubic, 0.), [0, 4]);
        }
        keys[2][1] = 3.;
        assert!(reduce(&keys, "translation", false, 0.01).contains(&2));
        let a = Tr::default();
        let b = Tr {
            t: V(4., 0., 0.),
            ..a
        };
        for (u, x) in [(-1., 0.), (0., 0.), (0.5, 2.), (1., 4.), (2., 4.)] {
            assert_eq!(blend(a, b, smoothstep(u)).t.0, x);
        }
    }
}
