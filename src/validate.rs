use crate::{R, fail, json::*};
use std::{collections::BTreeSet, path::Path};
pub fn fields(v: &J, s: &J, defs: &J, name: &str) -> R<()> {
    if let Ok(key) = s["$ref"].s() {
        return fields(v, &defs[key.rsplit('/').next().unwrap_or("")], defs, name);
    }
    if v.s().is_ok_and(|v| v.starts_with('@')) {
        return Ok(());
    }
    if let Ok(options) = s["oneOf"].items() {
        if !options.iter().any(|a| fields(v, a, defs, name).is_ok()) {
            return fail(&format!(
                "{name}: value does not match any documented shape; see tool describe"
            ));
        }
    }
    let matches = match s["type"].s().unwrap_or("") {
        "string" => v.s().is_ok(),
        "integer" => v.u().is_ok(),
        "number" => v.f().is_ok(),
        "boolean" => matches!(v, J::Bool(_)),
        "array" => v.items().is_ok(),
        "object" => v.obj().is_ok(),
        _ => true,
    };
    if !matches {
        return fail(&format!(
            "{name}: expected {}; check tool describe",
            s["type"].s()?
        ));
    }
    if let Ok(n) = v.f()
        && (s["minimum"].f().is_ok_and(|m| n < m)
            || s["exclusiveMinimum"].f().is_ok_and(|m| n <= m)
            || s["maximum"].f().is_ok_and(|m| n > m))
    {
        return fail(&format!("{name}: value outside documented range"));
    }
    if let Ok(value) = v.s()
        && s["minLength"]
            .u()
            .is_ok_and(|min| value.chars().count() < min)
    {
        return fail(&format!("{name}: string too short"));
    }
    if let Ok(opts) = s["enum"].items() {
        if !opts.contains(v) {
            return fail(&format!("{name}: choose one of {}", s["enum"].dump()));
        }
    }
    if let Ok(a) = v.items() {
        if a.len() < s["minItems"].opt_u(0)? || a.len() > s["maxItems"].opt_u(u32::MAX as usize)? {
            return fail(&format!("{name}: unexpected array length"));
        }
        if s["uniqueItems"] == J::Bool(true)
            && a.iter().enumerate().any(|(i, v)| a[..i].contains(v))
        {
            return fail(&format!("{name}: duplicate items"));
        }
        if s["items"] != J::Null {
            for (i, v) in a.iter().enumerate() {
                fields(v, &s["items"], defs, &format!("{name}[{i}]"))?
            }
        }
    }
    if let Ok(obj) = v.obj() {
        for k in s["required"].list()? {
            if v[k.s()?] == J::Null {
                return fail(&format!("{name}: supply required field {}", k.s()?));
            }
        }
        for (k, v) in obj {
            let field = &s["properties"][k.as_str()];
            if *field == J::Null && s["additionalProperties"] == J::Bool(false) {
                return fail(&format!("{name}: unknown field '{k}'; check tool describe"));
            }
            if *v != J::Null && *field != J::Null {
                fields(v, field, defs, &format!("{name}.{k}"))?
            }
        }
    }
    Ok(())
}
pub fn inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    let op = j["op"].s()?;
    for k in [
        "model",
        "high",
        "low",
        "tool_path",
        "tracks",
        "mapping",
        "cameras",
        "mask_video",
        "video",
        "audio",
        "views",
        "views2d",
        "timing",
        "config",
        "thresholds",
    ] {
        if (k == "cameras" && op == "start")
            || (k == "audio" && op == "shot" && crate::shot::tracks_only(j))
        {
            continue;
        }
        if let Ok(p) = j[k].s() {
            if !p.starts_with('@') && !planned.contains(p) && !Path::new(p).is_file() {
                return fail(&format!("{k}: missing input {p}; provide an existing file"));
            }
        }
    }
    if !crate::shot::tracks_only(j)
        && let Ok(p) = j["background"]["image"].s()
        && !p.starts_with('@')
        && !planned.contains(p)
        && !Path::new(p).is_file()
    {
        return fail(&format!("missing background image {p}"));
    }
    for k in ["views", "views2d"] {
        if let J::Obj(views) = &j[k] {
            for value in views.values() {
                if let Ok(p) = value.s()
                    && !p.starts_with('@')
                    && !planned.contains(p)
                    && !Path::new(p).is_file()
                {
                    return fail(&format!("{k}: missing input {p}"));
                }
            }
        }
    }
    for c in j["clips"]
        .list()?
        .iter()
        .chain(j["actors"].list()?)
        .chain(j["audio_tracks"].list()?)
        .chain(j["vfx_trails"].list()?)
        .chain(j["vfx_particles"].list()?)
        .chain(j["attach"].list()?)
        .chain(std::iter::once(&j["layer"]))
    {
        for (src, key) in [
            (c, "texture"),
            (c, "video"),
            (c, "audio"),
            (c, "model"),
            (&c["overlay"], "video"),
            (&c["overlay"], "cameras"),
        ] {
            if let Ok(p) = src[key].s() {
                if !p.starts_with('@') && !planned.contains(p) && !Path::new(p).is_file() {
                    return fail(&format!("comparison {key} missing: {p}"));
                }
            }
        }
    }
    Ok(())
}

pub fn async_inputs(j: &J, planned: &BTreeSet<String>) -> R<()> {
    inputs(j, planned)?;
    if j["fps"].f().is_ok() {
        crate::tracks::rate(&j["fps"], 30.)?;
    }
    let op = j["op"].s()?;
    if op == "shot"
        && ["size", "width", "height"]
            .iter()
            .all(|k| j[*k].s().is_err())
    {
        let (w, h) = crate::shot::dimensions(j)?;
        if j["frame"] == J::Null {
            let start = j["start_frame"].u().unwrap_or(0);
            if j["end_frame"]
                .u()
                .is_ok_and(|end| end < start || end - start > 36000)
            {
                return fail("invalid shot frame range");
            }
            if !crate::shot::tracks_only(j)
                && j["format"].s().ok() != Some("png_seq")
                && (w % 2 != 0 || h % 2 != 0)
            {
                return fail("MP4 needs even dimensions");
            }
        }
    }
    if matches!(op, "sheet" | "compare" | "trails" | "start") && j["size"].s().is_err() {
        render_size(j)?;
    }
    if op == "forma" && !Path::new(j["cwd"].s()?).is_dir() {
        return fail("Forma cwd must be an existing directory");
    }
    Ok(())
}

pub fn request(j: &J) -> R<()> {
    static DESC: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    let schema = DESC.get_or_init(|| {
        parse(include_bytes!(concat!(env!("OUT_DIR"), "/job.schema.json"))).unwrap()
    });
    let op = j["op"].s()?;
    if let Some(v) = j.obj()?.get("async")
        && !matches!(v, J::Bool(_))
    {
        return fail("async must be boolean");
    }
    let spec = &schema["$defs"][&format!("op_{op}")[..]];
    if *spec == J::Null {
        return fail(&format!("unknown operation '{op}'; run tool describe"));
    }
    for k in spec["required"].items()? {
        let name = k.s()?;
        if j[name] == J::Null {
            return fail(&format!("{op}: missing required field '{name}'"));
        }
    }
    fields(j, spec, &schema["$defs"], op)?;
    if matches!(op, "silhouette-fit" | "calibrate-camera") && j["pyramid"].items().is_ok() {
        crate::silhouette::pyramid(j)?;
    }
    if op == "shot" {
        if crate::batch::dependencies(&j["hitstops"]).is_empty() {
            crate::vfx::Clock::new(&j["hitstops"])?;
        }
        for tr in j["vfx_trails"].list()? {
            if tr["bone"] == J::Null && (tr["from_bone"] == J::Null || tr["to_bone"] == J::Null) {
                return fail("trail needs bone or both from_bone and to_bone");
            }
        }
        if ["point_lights", "spot_lights", "light_keys"]
            .iter()
            .any(|&k| j[k] != J::Null)
            && ["point_lights", "spot_lights", "light_keys"]
                .iter()
                .all(|&k| crate::batch::dependencies(&j[k]).is_empty())
        {
            crate::render_types::LocalLights::parse(j)?;
        }
        if j["material_overrides"] != J::Null
            && crate::batch::dependencies(&j["material_overrides"]).is_empty()
        {
            crate::material::Materials::validate_overrides(j)?;
        }
        if crate::shot::tracks_only(j) {
            if j["camera_out"] == J::Null && j["light_track_out"] == J::Null {
                return fail("empty passes require a track output");
            }
        } else if j["output"] == J::Null {
            return fail("shot requires output");
        }
    }
    if op == "shot" && j["model"] == J::Null && j["actors"].list()?.is_empty() {
        return fail("shot needs a model or actors");
    }
    if let Ok(limit) = j["texture_max"].u() {
        texture_limit(limit)?;
    }
    for (k, v) in j.obj()? {
        if *v != J::Null && spec["properties"][k.as_str()] == J::Null {
            return fail(&format!("{op}: unknown field '{k}'; check tool describe"));
        }
    }
    Ok(())
}
pub fn texture_limit(limit: usize) -> R<()> {
    if !(1..=2048).contains(&limit) {
        return fail("texture_max range 1..2048");
    }
    Ok(())
}
pub fn render_size(j: &J) -> R<usize> {
    let s = j["size"].opt_u(512)?;
    if !(32..=2048).contains(&s) {
        return fail("size range 32..2048");
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shot_rejects_invalid_nested_render_settings() {
        let base =
            parse(br#"{"op":"shot","model":"actor.glb","output":"frame.png","frame":0}"#).unwrap();
        for (name, value) in [
            ("tonemap_mode", r#""unknown""#),
            ("color_balance", r#"{"gamma":[1,0,1]}"#),
            ("vignette", r#"{"strength":0.5,"raduis":1}"#),
            ("grain", r#"{"size":0}"#),
            ("contact_shadows", "1"),
            ("point_lights", r#"[{"dir":[1,0,0]}]"#),
            ("point_lights", r#"[{"id":"led"},{"id":"led"}]"#),
            ("spot_lights", r#"[{"dir":[0,0,0]}]"#),
            ("spot_lights", r#"[{"outer_deg":15,"inner_deg":20}]"#),
            (
                "material_overrides",
                r#"[{"match":"","shader":"wood_plank"}]"#,
            ),
            (
                "material_overrides",
                r#"[{"match":"wall","roughness":1.1}]"#,
            ),
            (
                "light_keys",
                r#"[{"frame":0,"spot_lights":[{"id":"unknown"}]}]"#,
            ),
        ] {
            let mut job = base.clone();
            job[name] = parse(value.as_bytes()).unwrap();
            assert!(request(&job).is_err(), "{name} accepted {value}");
        }
    }
}
