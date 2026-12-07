use crate::{R, fail, json::*};
use std::borrow::Cow;

pub fn apply_look_preset(j: &J) -> R<Cow<'_, J>> {
    if j["look_preset"] == J::Null {
        return Ok(Cow::Borrowed(j));
    }
    let preset = j["look_preset"].s()?;
    let mut out = j.clone();
    out["look_preset"] = J::Null;
    let set_default = |o: &mut J, k: &str, v: J| {
        if o[k] == J::Null {
            o[k] = v;
        }
    };
    let is_shot = out["op"].s().ok() == Some("shot");
    match preset {
        "studio_pbr" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.0));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "floor", J::Bool(true));
        }
        "cinematic_agx" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.2));
            set_default(&mut out, "ssr", J::Num(0.55));
            set_default(&mut out, "ssgi", J::Num(0.45));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.1)),
                    ("intensity", J::Num(0.16)),
                    ("radius", num(6)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.22)),
                    ("radius", J::Num(0.62)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
        }
        "night_interior" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.4));
            set_default(&mut out, "ssr", J::Num(0.65));
            set_default(&mut out, "ssgi", J::Num(0.5));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.0)),
                    ("intensity", J::Num(0.22)),
                    ("radius", num(8)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.35)),
                    ("radius", J::Num(0.58)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.015)), ("size", J::Num(1.0))]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("ambient", nums([0.06, 0.07, 0.09])),
                        ("key_intensity", J::Num(0.35)),
                    ])]),
                );
            }
        }
        "daylight_exterior" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(0.9));
            set_default(&mut out, "ssgi", J::Num(0.35));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.4)),
                    ("intensity", J::Num(0.10)),
                    ("radius", num(5)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("key_color", nums([1.0, 0.97, 0.92])),
                        ("key_intensity", J::Num(1.8)),
                    ])]),
                );
            }
        }
        "clay_turntable" => {
            set_default(&mut out, "quality", st("balanced"));
            set_default(&mut out, "appearance", st("clay"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.1));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "floor", J::Bool(true));
        }
        "preview_fast" => {
            set_default(&mut out, "quality", st("fast"));
            set_default(&mut out, "ssaa", num(1));
            set_default(&mut out, "shadows", J::Bool(false));
            set_default(&mut out, "ssao", J::Bool(false));
            set_default(&mut out, "ssr", J::Bool(false));
            set_default(&mut out, "ssgi", J::Bool(false));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
        }
        _ => return fail("unknown look_preset; check tool describe"),
    }
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_preset_expands_defaults_and_respects_explicit_overrides() {
        let shot =
            parse(br#"{"op":"shot","look_preset":"night_interior","ssr":false,"exposure":1.25}"#)
                .unwrap();
        let expanded = apply_look_preset(&shot).unwrap();
        assert_eq!(expanded["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded["ssgi"].f().unwrap(), 0.5);
        assert_eq!(expanded["ssr"], J::Bool(false));
        assert_eq!(expanded["exposure"].f().unwrap(), 1.25);
        assert_eq!(expanded["light_keys"].items().unwrap().len(), 1);
        assert_eq!(expanded["look_preset"], J::Null);

        let sheet = parse(br#"{"op":"sheet","look_preset":"night_interior"}"#).unwrap();
        let expanded_sheet = apply_look_preset(&sheet).unwrap();
        assert_eq!(expanded_sheet["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded_sheet["light_keys"], J::Null);

        let bad = parse(br#"{"op":"shot","look_preset":"nonexistent"}"#).unwrap();
        assert!(apply_look_preset(&bad).is_err());
    }
}
