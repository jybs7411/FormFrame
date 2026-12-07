use super::*;

#[derive(Clone, Copy, Default)]
enum Shader {
    #[default]
    Standard,
    Wood,
    Plaster,
    Fabric,
    Glass,
    Mirror,
    Concrete,
    WetConcrete,
    WeatheredWall,
    BrushedMetal,
    PaintedMetal,
    BuildingFacade,
}
#[derive(Clone, Default)]
pub(super) struct Finish {
    shader: Shader,
    color: Option<[f64; 3]>,
    secondary_color: Option<[f64; 3]>,
    rough: Option<f64>,
    metal: Option<f64>,
    pub(super) emission: Option<[f64; 3]>,
    strength: Option<f64>,
    scale: Option<f64>,
    sheen: Option<f64>,
    wear: Option<f64>,
    wetness: Option<f64>,
    dado_height: Option<f64>,
}
pub(super) struct Rule<'a> {
    pattern: String,
    fields: &'a J,
}
impl<'a> Rule<'a> {
    pub(super) fn parse(j: &'a J) -> R<Vec<Self>> {
        j["material_overrides"]
            .list()?
            .iter()
            .map(|fields| {
                let pattern = fields["match"].s()?.to_lowercase();
                if pattern.is_empty() {
                    return fail("empty material match");
                }
                Finish::default().update(fields)?;
                Ok(Self { pattern, fields })
            })
            .collect()
    }
}
fn matches(pattern: &str, s: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return s.contains(pattern);
    }
    let (p, s) = (
        pattern.chars().collect::<Vec<_>>(),
        s.chars().collect::<Vec<_>>(),
    );
    let (mut i, mut j, mut back) = (0, 0, None);
    while j < s.len() {
        if p.get(i) == Some(&'*') {
            i += 1;
            back = Some((i, j));
        } else if p.get(i) == Some(&s[j]) || p.get(i) == Some(&'?') {
            i += 1;
            j += 1;
        } else if let Some((star, old)) = back {
            i = star;
            j = old + 1;
            back = Some((i, j));
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}
impl Finish {
    pub(super) fn matched(rules: &[Rule], names: [&str; 3]) -> R<Option<Self>> {
        let mut finish = None;
        let names = names.map(str::to_lowercase);
        for r in rules {
            if names.iter().any(|n| matches(&r.pattern, n)) {
                finish.get_or_insert_with(Self::default).update(r.fields)?;
            }
        }
        Ok(finish)
    }
    fn update(&mut self, j: &J) -> R<()> {
        if j["preset"] != J::Null {
            match j["preset"].s()? {
                "concrete_dry" => {
                    self.shader = Shader::Concrete;
                    self.color = Some([0.42, 0.42, 0.41]);
                    self.rough = Some(0.84);
                    self.strength = Some(0.22);
                    self.scale = Some(1.2);
                    self.wear = Some(0.35);
                }
                "concrete_wet" => {
                    self.shader = Shader::WetConcrete;
                    self.color = Some([0.18, 0.19, 0.19]);
                    self.rough = Some(0.45);
                    self.strength = Some(0.26);
                    self.scale = Some(1.5);
                    self.wear = Some(0.55);
                    self.wetness = Some(0.65);
                }
                "weathered_plaster" => {
                    self.shader = Shader::WeatheredWall;
                    self.color = Some([0.58, 0.57, 0.54]);
                    self.secondary_color = Some([0.24, 0.25, 0.24]);
                    self.rough = Some(0.84);
                    self.strength = Some(0.24);
                    self.scale = Some(1.4);
                    self.wear = Some(0.45);
                }
                "plaster_clean" => {
                    self.shader = Shader::Plaster;
                    self.color = Some([0.78, 0.77, 0.74]);
                    self.rough = Some(0.86);
                    self.strength = Some(0.10);
                    self.scale = Some(1.2);
                }
                "brushed_steel" => {
                    self.shader = Shader::BrushedMetal;
                    self.color = Some([0.62, 0.64, 0.66]);
                    self.rough = Some(0.28);
                    self.metal = Some(0.92);
                    self.strength = Some(0.08);
                    self.scale = Some(2.0);
                    self.wear = Some(0.20);
                }
                "painted_steel" => {
                    self.shader = Shader::BrushedMetal;
                    self.color = Some([0.26, 0.30, 0.32]);
                    self.rough = Some(0.46);
                    self.metal = Some(0.35);
                    self.strength = Some(0.06);
                    self.scale = Some(1.5);
                    self.wear = Some(0.30);
                }
                "warm_wood" => {
                    self.shader = Shader::Wood;
                    self.color = Some([0.42, 0.27, 0.16]);
                    self.rough = Some(0.46);
                    self.strength = Some(0.18);
                    self.scale = Some(1.2);
                }
                "dark_wood" => {
                    self.shader = Shader::Wood;
                    self.color = Some([0.18, 0.11, 0.07]);
                    self.rough = Some(0.40);
                    self.strength = Some(0.16);
                    self.scale = Some(1.2);
                }
                "clear_glass" => {
                    self.shader = Shader::Glass;
                    self.color = Some([0.88, 0.94, 0.95]);
                    self.rough = Some(0.05);
                }
                "frosted_glass" => {
                    self.shader = Shader::Glass;
                    self.color = Some([0.82, 0.87, 0.88]);
                    self.rough = Some(0.32);
                }
                "mirror" => {
                    self.shader = Shader::Mirror;
                    self.color = Some([0.95, 0.96, 0.97]);
                    self.rough = Some(0.025);
                    self.metal = Some(1.0);
                }
                "matte_fabric" => {
                    self.shader = Shader::Fabric;
                    self.color = Some([0.32, 0.31, 0.30]);
                    self.rough = Some(0.90);
                    self.strength = Some(0.26);
                    self.scale = Some(2.5);
                    self.sheen = Some(0.35);
                }
                _ => return fail("unknown material preset; check tool describe"),
            }
        }
        if j["shader"] != J::Null {
            self.shader = match j["shader"].s()? {
                "standard" => Shader::Standard,
                "wood_plank" => Shader::Wood,
                "plaster" => Shader::Plaster,
                "fabric" => Shader::Fabric,
                "glass" => Shader::Glass,
                "mirror" => Shader::Mirror,
                "concrete" => Shader::Concrete,
                "wet_concrete" => Shader::WetConcrete,
                "weathered_wall" => Shader::WeatheredWall,
                "brushed_metal" => Shader::BrushedMetal,
                "painted_metal" => Shader::PaintedMetal,
                "building_facade" => Shader::BuildingFacade,
                _ => return fail("unknown material shader"),
            };
        }
        for (key, slot) in [
            ("roughness", &mut self.rough),
            ("metallic", &mut self.metal),
            ("sheen", &mut self.sheen),
            ("bump_strength", &mut self.strength),
            ("bump_scale", &mut self.scale),
            ("wear", &mut self.wear),
            ("wetness", &mut self.wetness),
            ("dado_height", &mut self.dado_height),
        ] {
            if j[key] != J::Null {
                let x = j[key].f()?;
                if x < 0.
                    || (key == "bump_scale" && x == 0.)
                    || (matches!(key, "roughness" | "metallic" | "sheen" | "wear" | "wetness")
                        && x > 1.)
                {
                    return fail("invalid material override scalar");
                }
                *slot = Some(x);
            }
        }
        for (key, slot) in [
            ("color", &mut self.color),
            ("secondary_color", &mut self.secondary_color),
            ("emissive", &mut self.emission),
        ] {
            if j[key] != J::Null {
                let c = j[key].numbers::<3>()?;
                if c.iter().any(|&x| x < 0.) {
                    return fail("material override color must be nonnegative");
                }
                *slot = Some(c);
            }
        }
        Ok(())
    }
    pub(super) fn apply(&self, surface: &mut Surface, p: V, n: &mut V) {
        if let Some(c) = self.color {
            surface.base = c;
        }
        if let Some(c) = self.emission {
            surface.emission = c;
        }
        let (rough, metal, bump, sheen) = match self.shader {
            Shader::Standard => (surface.rough, surface.metal, 0., 0.),
            Shader::Glass => {
                surface.dielectric = 0.08;
                (0.06, 0., 0., 0.)
            }
            Shader::Mirror => (0.025, 1., 0., 0.),
            Shader::Wood => (0.45, 0., 0.18, 0.),
            Shader::Plaster => (0.88, 0., 0.12, 0.),
            Shader::Fabric => (0.9, 0., 0.28, 0.35),
            Shader::Concrete => (0.84, 0., 0.22, 0.),
            Shader::WetConcrete => (0.76, 0., 0.18, 0.),
            Shader::WeatheredWall => (0.82, 0., 0.24, 0.),
            Shader::BrushedMetal => (0.28, 0.92, 0.08, 0.),
            Shader::PaintedMetal => (0.42, 0.38, 0.30, 0.02),
            Shader::BuildingFacade => (0.88, 0.04, 0.30, 0.),
        };
        surface.rough = self.rough.unwrap_or(rough);
        surface.metal = self.metal.unwrap_or(metal);
        surface.sheen = self.sheen.unwrap_or(sheen);
        if !matches!(
            self.shader,
            Shader::Wood
                | Shader::Plaster
                | Shader::Fabric
                | Shader::Concrete
                | Shader::WetConcrete
                | Shader::WeatheredWall
                | Shader::BrushedMetal
                | Shader::PaintedMetal
                | Shader::BuildingFacade
        ) {
            return;
        }
        let scale = self.scale.unwrap_or(1.);
        let world_p = p;
        let p = p * scale;
        let orig_n = *n;
        let base_color = surface.base;
        let base_rough = surface.rough;
        let base_metal = surface.metal;
        let wear = self
            .wear
            .unwrap_or(if matches!(self.shader, Shader::BuildingFacade) {
                0.15
            } else {
                0.45
            });
        let wetness = self.wetness.unwrap_or(0.55);
        let is_horiz = orig_n.1.abs() > 0.72;
        let [x, y, z] = n.a().map(f64::abs);
        let axis = if x > y && x > z {
            V(0., 0., 1.)
        } else {
            V(1., 0., 0.)
        };
        let t = (axis - *n * n.dot(axis)).unit();
        let b = n.cross(t);
        let axes = if y >= x && y >= z {
            (V(1., 0., 0.), V(0., 0., 1.))
        } else if x > z {
            (V(0., 0., 1.), V::Y)
        } else {
            (V(1., 0., 0.), V::Y)
        };
        struct Eval {
            rgb: [f64; 3],
            rough: f64,
            height: f64,
            metal: Option<f64>,
            emit: Option<[f64; 3]>,
        }
        let cell_hash = |bx: i64, by: i64, bz: i64| -> f64 {
            let mut h = (bx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (by as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
                ^ (bz as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
            h ^= h >> 30;
            h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h ^= h >> 27;
            (h & 0x00ff_ffff) as f64 / 16_777_215.0
        };
        let profile = |q: V| -> Eval {
            let u = q.dot(axes.0);
            let v = q.dot(axes.1);
            match self.shader {
                Shader::Wood => {
                    let row = (v / 0.18).floor();
                    let u = u / 1.3 + 0.5 * row.rem_euclid(2.);
                    let edge = |x: f64| (x - x.round()).abs();
                    let seam = (edge(u) * 1.3).min(edge(v / 0.18) * 0.18);
                    let joint = (seam / 0.004).clamp(0., 1.);
                    let grain = fbm(V(u * 2.2, v * 45. + row * 13., q.1 * 2.));
                    let tone = (0.78 + grain * 0.42) * (0.58 + 0.42 * joint);
                    Eval {
                        rgb: base_color.map(|c| c * tone),
                        rough: (base_rough + (1. - tone) * 0.28).clamp(0.02, 1.),
                        height: 0.0025 * grain + 0.003 * joint,
                        metal: None,
                        emit: None,
                    }
                }
                Shader::Plaster => {
                    let fine = noise(q * 95.);
                    let tone = 0.94 + 0.12 * fbm(q * 1.7);
                    Eval {
                        rgb: base_color.map(|c| c * tone),
                        rough: (base_rough + (1. - tone) * 0.28).clamp(0.02, 1.),
                        height: fine * 0.0014,
                        metal: None,
                        emit: None,
                    }
                }
                Shader::Fabric => {
                    let warp = (u * std::f64::consts::TAU * 85.).sin();
                    let weft = (v * std::f64::consts::TAU * 85.).sin();
                    let tone = 0.95 + 0.05 * warp * weft;
                    Eval {
                        rgb: base_color.map(|c| c * tone),
                        rough: (base_rough + (1. - tone) * 0.28).clamp(0.02, 1.),
                        height: 0.0009 * (warp + weft + warp * weft),
                        metal: None,
                        emit: None,
                    }
                }
                Shader::Concrete | Shader::WetConcrete => {
                    let cw = q + warp(q * 0.75) * 0.38;
                    let blotch = fbm5(cw * 0.85 + V(1.3, 0.7, -2.1));
                    let mottle = fbm(q * 3.4 + V(-2.3, 1.1, 0.9));
                    let sand = noise(q * 28.);
                    let grit = noise(q * 64.);
                    let crack = smoothstep(0.75, 0.94, ridged_fbm(q * 1.75 + V(-0.9, 1.4, 2.2)));
                    let joint_u = ((u / 1.8) - (u / 1.8).round()).abs() * 1.8;
                    let joint_v = ((v / 2.2) - (v / 2.2).round()).abs() * 2.2;
                    let seam = (joint_u.min(joint_v) / 0.006).clamp(0., 1.);
                    let mold_mask = smoothstep(0.42, 0.76, blotch);
                    let mold = 1. - wear * 0.44 * mold_mask;
                    let crack_dark = 1. - wear * 0.42 * crack;
                    let mut dry_tone =
                        (0.78 + 0.22 * blotch + 0.14 * mottle + 0.08 * sand + 0.04 * grit)
                            * mold
                            * crack_dark
                            * (0.64 + 0.36 * seam);
                    let y_w = q.1 / scale;
                    if !matches!(self.shader, Shader::WetConcrete) {
                        if is_horiz {
                            let leak = smoothstep(
                                0.50,
                                0.78,
                                fbm5(V(q.0 * 1.1 + 1.9, q.1, q.2 * 0.9 - 1.4)),
                            );
                            let pit =
                                smoothstep(0.76, 0.90, noise(q * 18.) * 0.6 + fbm(q * 4.5) * 0.4);
                            dry_tone *= (1. - wear * 0.34 * leak) * (1. - wear * 0.18 * pit);
                        } else {
                            let sw = warp(q * 0.8);
                            let runoff = noise(V(u * 6.5 + sw.0 * 1.5, q.1 * 0.22, v * 0.35));
                            let bottom_grime = 1. - smoothstep(0.0, 0.45, y_w.max(0.));
                            dry_tone *= 1.
                                - wear
                                    * (0.30 * smoothstep(0.46, 0.85, runoff) + 0.24 * bottom_grime);
                        }
                    }
                    let mut rgb = [
                        base_color[0] * dry_tone * (1. - wear * 0.08 * mold_mask),
                        base_color[1] * dry_tone * (1. - wear * 0.04 * mold_mask),
                        base_color[2] * dry_tone * (1. - wear * 0.12 * mold_mask),
                    ];
                    let mut rough_val =
                        (base_rough + (0.60 - blotch) * 0.14 + 0.08 * crack).clamp(0.10, 0.98);
                    let mut height = 0.0018 * sand + 0.0007 * grit + 0.0014 * mottle
                        - 0.0042 * crack
                        + 0.0020 * seam;
                    if matches!(self.shader, Shader::WetConcrete) {
                        let pw = q + warp(q * 0.62) * 0.42;
                        let puddle_field =
                            fbm5(V(pw.0 * 0.50 + 2.4, pw.1 * 0.28, pw.2 * 0.58 - 1.3));
                        let thresh = 0.61 - wetness * 0.35;
                        let wet_core = smoothstep(thresh, thresh + 0.22, puddle_field);
                        let damp_film = smoothstep(thresh - 0.22, thresh + 0.12, puddle_field);
                        let wet_rim = damp_film * (1. - wet_core);
                        let gutter_grime = smoothstep(0.86, 1.24, world_p.0.abs());
                        let track =
                            1. - wear * 0.18 * (1. - smoothstep(0.0, 0.85, world_p.0.abs()));
                        let water_darken = (1.
                            - 0.30 * wet_core
                            - 0.16 * damp_film
                            - 0.10 * wet_rim
                            - 0.18 * gutter_grime)
                            * track;
                        rgb = [
                            rgb[0] * water_darken,
                            rgb[1] * water_darken * (1. - 0.04 * gutter_grime),
                            rgb[2] * water_darken * (1. - 0.08 * gutter_grime),
                        ];
                        let damp_rough =
                            (rough_val + (0.34 - rough_val) * damp_film + (0.5 - mottle) * 0.10)
                                .clamp(0.18, 0.94);
                        rough_val = damp_rough + (0.045 - damp_rough) * wet_core;
                        height = height * (1. - 0.84 * wet_core) * (1. - 0.32 * damp_film)
                            - 0.0005 * wet_rim;
                    }
                    Eval {
                        rgb,
                        rough: rough_val.clamp(0.03, 1.),
                        height,
                        metal: None,
                        emit: None,
                    }
                }
                Shader::WeatheredWall => {
                    let y_w = q.1 / scale;
                    let sw = warp(q * 0.85);
                    let stain_field = fbm5(V(
                        q.0 * 1.15 + sw.0 * 0.42,
                        q.1 * 0.34,
                        q.2 * 1.15 + sw.2 * 0.42,
                    ));
                    let streak_b = noise(V(u * 4.8 + sw.0 * 1.2, q.1 * 0.24, v * 0.25));
                    let streak_f = noise(V(u * 14. + sw.0 * 1.8, q.1 * 0.40, v * 0.4));
                    let fine = noise(q * 38.);
                    let grit_w = noise(q * 92.);
                    let crack = smoothstep(0.77, 0.95, ridged_fbm(q * 2.2 + V(2.1, -0.7, 1.3)));
                    let pw = q + warp(q * 0.95) * 0.28;
                    let macro_peel = fbm5(V(pw.0 * 1.45 + 3.7, pw.1 * 1.65, pw.2 * 1.45 - 2.4));
                    let fracture = ridged_fbm(q * 3.6 + V(-1.2, 0.9, 2.1));
                    let chip_teeth = noise(q * 36.);
                    let flake_signal =
                        macro_peel + (fracture - 0.5) * 0.30 + (chip_teeth - 0.5) * 0.14;
                    let dado_y = self.dado_height.unwrap_or(1.12);
                    let is_dado =
                        self.secondary_color.is_some() && y_w < dado_y + (macro_peel - 0.5) * 0.035;
                    let damp_zone = (1. - smoothstep(0.0, 0.42, y_w.max(0.))) * 0.16
                        + (1. - smoothstep(0.0, 0.13, (y_w - dado_y).abs())) * 0.13
                        + smoothstep(2.35, 2.75, y_w) * 0.12;
                    let cut = (0.83 - wear * 0.13 - damp_zone).clamp(0.55, 0.90);
                    let peel = smoothstep(cut, cut + 0.022, flake_signal);
                    let lip = smoothstep(cut - 0.024, cut, flake_signal) * (1. - peel);
                    let undercut = smoothstep(cut, cut + 0.032, flake_signal)
                        * (1. - smoothstep(cut + 0.032, cut + 0.068, flake_signal));
                    let paint_rgb = if is_dado {
                        self.secondary_color.unwrap_or(base_color)
                    } else {
                        base_color
                    };
                    let rising_damp = 1. - wear * 0.32 * (1. - smoothstep(0.0, 0.35, y_w.max(0.)));
                    let ceil_soot = 1. - wear * 0.24 * smoothstep(2.38, 2.76, y_w);
                    let stain_k = wear * smoothstep(0.46, 0.80, stain_field);
                    let drip = (1.
                        - wear
                            * (0.20 * smoothstep(0.46, 0.84, streak_b)
                                + 0.14 * smoothstep(0.48, 0.86, streak_f))
                            * (0.65 + 0.35 * (1. - smoothstep(0.0, 1.4, (y_w - 0.5).max(0.)))))
                        * rising_damp
                        * ceil_soot;
                    let crack_dark = 1. - wear * 0.30 * crack;
                    let exposed_base = if is_dado {
                        [0.18, 0.19, 0.17]
                    } else {
                        [0.24, 0.23, 0.20]
                    };
                    let mortar_grit = 0.72 + 0.26 * fbm(q * 8.5) + 0.14 * noise(q * 52.);
                    let mut rgb = [0.; 3];
                    let stain_tint = [0.82, 0.80, 0.64];
                    for i in 0..3 {
                        let coated = paint_rgb[i]
                            * (0.86 + 0.16 * stain_field)
                            * (1. - stain_k * (1. - stain_tint[i]) * 0.75)
                            * drip
                            * crack_dark
                            + 0.04 * lip * paint_rgb[i].max(0.15);
                        let under = exposed_base[i]
                            * mortar_grit
                            * crack_dark
                            * rising_damp
                            * (1. - 0.34 * undercut);
                        rgb[i] = (coated + (under - coated) * peel).clamp(0., 1.);
                    }
                    let coat_rough = if is_dado {
                        (base_rough * 0.66).clamp(0.28, 0.88)
                    } else {
                        base_rough
                    };
                    let rough_val = (coat_rough
                        + (0.94 - coat_rough) * peel
                        + 0.12 * (1. - drip)
                        + 0.08 * crack)
                        .clamp(0.05, 1.);
                    let height =
                        0.0011 * fine + 0.0005 * grit_w + 0.0024 * (1. - peel) + 0.0018 * lip
                            - 0.0022 * crack
                            + 0.0007 * stain_field;
                    Eval {
                        rgb,
                        rough: rough_val,
                        height,
                        metal: None,
                        emit: None,
                    }
                }
                Shader::BrushedMetal => {
                    let vert_grain = axes.1.1 > 0.5;
                    let (bu, bv) = if vert_grain { (v, u) } else { (u, v) };
                    let brush = noise(V(bu * 145., bv * 5.5, q.2 * 14.));
                    let grain = noise(V(bu * 230., bv * 11., q.0 * 6.));
                    let scratch = smoothstep(
                        0.84,
                        0.97,
                        ridged(V((u + v * 0.65) * 18., (v - u * 0.65) * 2.5, q.2 * 8.)),
                    );
                    let smudge = fbm5(q * 2.4 + V(-1.4, 0.8, 2.5));
                    let patina = 1. - wear * 0.38 * smoothstep(0.42, 0.78, smudge);
                    let tone =
                        (0.84 + 0.20 * brush + 0.06 * grain) * patina * (1. + 0.14 * scratch);
                    let rust = wear * 0.30 * smoothstep(0.56, 0.86, smudge);
                    let mut rgb = base_color.map(|c| c * tone);
                    rgb[0] = (rgb[0] + rust * 0.08).min(1.);
                    rgb[1] = (rgb[1] * (1. - rust * 0.24)).max(0.);
                    rgb[2] = (rgb[2] * (1. - rust * 0.38)).max(0.);
                    let rough_val = (base_rough
                        + (0.5 - brush) * 0.14
                        + wear * 0.24 * smoothstep(0.46, 0.82, smudge)
                        - 0.10 * scratch)
                        .clamp(0.14, 0.68);
                    Eval {
                        rgb,
                        rough: rough_val,
                        height: 0.0005 * brush + 0.00025 * grain - 0.0009 * scratch,
                        metal: None,
                        emit: None,
                    }
                }
                Shader::PaintedMetal => {
                    let y_w = q.1 / scale;
                    let dust = fbm5(q * 2.3 + V(0.7, -1.5, 2.9));
                    let enamel = noise(q * 58.);
                    let sw = warp(q * 1.1);
                    let rain = noise(V(u * 8. + sw.0 * 1.4, q.1 * 0.35, v * 0.3));
                    let handle_smudge = (1. - smoothstep(0.0, 0.38, (y_w - 1.05).abs()))
                        * smoothstep(0.44, 0.78, fbm(q * 4.2));
                    let scuff = smoothstep(
                        0.90,
                        0.985,
                        ridged(V((u + v * 0.7) * 38., (v - u * 0.7) * 16., q.2 * 12.)),
                    );
                    let chip_sig = fbm5(q * 3.2 + V(-2.1, 1.4, 0.8)) * 0.74
                        + ridged_fbm(q * 5.2 + V(1.3, -0.8, 2.2)) * 0.26;
                    let edge_bias = (1. - smoothstep(0.0, 0.22, y_w.max(0.))) * 0.08
                        + (1. - smoothstep(0.0, 0.30, (y_w - 1.0).abs())) * 0.05;
                    let chip_cut = (0.83 - wear * 0.10 - edge_bias).clamp(0.62, 0.90);
                    let chip = smoothstep(chip_cut, chip_cut + 0.025, chip_sig);
                    let dust_k = wear * smoothstep(0.45, 0.78, dust);
                    let rust_k = wear * smoothstep(0.56, 0.85, rain) * 0.45;
                    let paint_tone = (0.88 + 0.12 * enamel)
                        * (1. - dust_k * 0.26)
                        * (1. - wear * 0.28 * handle_smudge)
                        * (1. - rust_k * 0.45)
                        * (1. + 0.04 * scuff);
                    let bare_steel = [0.09, 0.075, 0.068];
                    let mut rgb = [0.; 3];
                    for i in 0..3 {
                        let coated = (base_color[i] * paint_tone
                            + if i == 0 { rust_k * 0.06 } else { 0. })
                        .clamp(0., 1.);
                        let under = bare_steel[i] * (0.8 + 0.35 * enamel);
                        rgb[i] = coated + (under - coated) * chip;
                    }
                    let rough_val =
                        (base_rough + dust_k * 0.22 + wear * 0.18 * handle_smudge + chip * 0.26
                            - scuff * 0.05)
                            .clamp(0.14, 0.92);
                    let metal_val = (base_metal * (1. - dust_k * 0.45) + chip * 0.38).clamp(0., 1.);
                    Eval {
                        rgb,
                        rough: rough_val,
                        height: 0.0005 * enamel + 0.0014 * (1. - chip) - 0.00035 * scuff,
                        metal: Some(metal_val),
                        emit: None,
                    }
                }
                Shader::BuildingFacade => {
                    if is_horiz {
                        let roof_tex = 0.72 + 0.38 * fbm(q * 0.45 + V(1.1, 0.0, -2.3));
                        return Eval {
                            rgb: base_color.map(|c| c * roof_tex),
                            rough: 0.92,
                            height: 0.0015 * roof_tex,
                            metal: Some(0.02),
                            emit: None,
                        };
                    }
                    let bw = 3.2 / scale;
                    let fh = 2.85 / scale;
                    let u_cell = u / bw;
                    let v_cell = v / fh;
                    let bx = u_cell.floor() as i64;
                    let fy = v_cell.floor() as i64;
                    let lu = u_cell - u_cell.floor();
                    let lv = v_cell - v_cell.floor();
                    let face_id = if orig_n.0.abs() > orig_n.2.abs() {
                        if orig_n.0 > 0. { 1 } else { 2 }
                    } else if orig_n.2 > 0. {
                        3
                    } else {
                        4
                    };
                    let wall_tex =
                        0.78 + 0.28 * fbm(q * 0.55 + V(2.3, 1.1, -1.7)) + 0.08 * noise(q * 4.5);
                    if lu < 0.16 || lu > 0.84 || lv < 0.24 || lv > 0.84 {
                        let undercut = if lv > 0.76 && lv <= 0.84 && lu > 0.16 && lu < 0.84 {
                            0.62
                        } else {
                            1.0
                        };
                        return Eval {
                            rgb: base_color.map(|c| c * wall_tex * undercut),
                            rough: 0.90,
                            height: 0.010 * (if lv < 0.24 { 1.0 } else { 0.85 })
                                + 0.0012 * wall_tex,
                            metal: Some(0.04),
                            emit: None,
                        };
                    }
                    let wu = (lu - 0.16) / 0.68;
                    let wv = (lv - 0.24) / 0.60;
                    if wu < 0.05
                        || wu > 0.95
                        || wv < 0.06
                        || wv > 0.94
                        || (wu - 0.50).abs() < 0.025
                        || (wv - 0.34).abs() < 0.022
                    {
                        return Eval {
                            rgb: [0.012, 0.014, 0.018],
                            rough: 0.55,
                            height: 0.002,
                            metal: Some(0.35),
                            emit: None,
                        };
                    }
                    let h0 = cell_hash(bx, fy, face_id);
                    let h1 = cell_hash(bx + 17, fy * 3 - 5, face_id + 11);
                    let h2 = cell_hash(bx - 29, fy * 7 + 13, face_id + 23);
                    let lit_prob = wear.clamp(0.02, 0.65);
                    if h0 < lit_prob {
                        let tint = if h1 < 0.52 {
                            [1.00, 0.68, 0.30]
                        } else if h1 < 0.80 {
                            [0.95, 0.86, 0.64]
                        } else {
                            [0.42, 0.64, 0.98]
                        };
                        let curtain = 0.70 + 0.30 * ((wu * 9.0 + h2 * 6.28).sin() * 0.5 + 0.5);
                        let lamp_grad = 0.58 + 0.52 * wv;
                        let power = (0.55 + 0.85 * h2) * curtain * lamp_grad;
                        let em = tint.map(|c| c * power);
                        Eval {
                            rgb: tint.map(|c| c * 0.24 * curtain),
                            rough: 0.18,
                            height: -0.007,
                            metal: Some(0.0),
                            emit: Some(em),
                        }
                    } else {
                        Eval {
                            rgb: [0.015, 0.026, 0.045],
                            rough: 0.14,
                            height: -0.007,
                            metal: Some(0.10),
                            emit: None,
                        }
                    }
                }
                _ => unreachable!(),
            }
        };
        let _ = world_p;
        let height_at = |q: V| -> f64 {
            let u = q.dot(axes.0);
            let v = q.dot(axes.1);
            match self.shader {
                Shader::Wood => {
                    let row = (v / 0.18).floor();
                    let u = u / 1.3 + 0.5 * row.rem_euclid(2.);
                    let edge = |x: f64| (x - x.round()).abs();
                    let seam = (edge(u) * 1.3).min(edge(v / 0.18) * 0.18);
                    let joint = (seam / 0.004).clamp(0., 1.);
                    let grain = fbm(V(u * 2.2, v * 45. + row * 13., q.1 * 2.));
                    0.0025 * grain + 0.003 * joint
                }
                Shader::Plaster => noise(q * 95.) * 0.0014,
                Shader::Fabric => {
                    let warp = (u * std::f64::consts::TAU * 85.).sin();
                    let weft = (v * std::f64::consts::TAU * 85.).sin();
                    0.0009 * (warp + weft + warp * weft)
                }
                Shader::Concrete | Shader::WetConcrete => {
                    let mottle = fbm(q * 3.4 + V(-2.3, 1.1, 0.9));
                    let sand = noise(q * 28.);
                    let grit = noise(q * 64.);
                    let crack = smoothstep(0.75, 0.94, ridged_fbm(q * 1.75 + V(-0.9, 1.4, 2.2)));
                    let joint_u = ((u / 1.8) - (u / 1.8).round()).abs() * 1.8;
                    let joint_v = ((v / 2.2) - (v / 2.2).round()).abs() * 2.2;
                    let seam = (joint_u.min(joint_v) / 0.006).clamp(0., 1.);
                    let mut height = 0.0018 * sand + 0.0007 * grit + 0.0014 * mottle
                        - 0.0042 * crack
                        + 0.0020 * seam;
                    if matches!(self.shader, Shader::WetConcrete) {
                        let pw = q + warp(q * 0.62) * 0.42;
                        let puddle_field =
                            fbm5(V(pw.0 * 0.50 + 2.4, pw.1 * 0.28, pw.2 * 0.58 - 1.3));
                        let thresh = 0.61 - wetness * 0.35;
                        let wet_core = smoothstep(thresh, thresh + 0.22, puddle_field);
                        let damp_film = smoothstep(thresh - 0.22, thresh + 0.12, puddle_field);
                        let wet_rim = damp_film * (1. - wet_core);
                        height = height * (1. - 0.84 * wet_core) * (1. - 0.32 * damp_film)
                            - 0.0005 * wet_rim;
                    }
                    height
                }
                Shader::WeatheredWall => {
                    let y_w = q.1 / scale;
                    let sw = warp(q * 0.85);
                    let stain_field = fbm5(V(
                        q.0 * 1.15 + sw.0 * 0.42,
                        q.1 * 0.34,
                        q.2 * 1.15 + sw.2 * 0.42,
                    ));
                    let fine = noise(q * 38.);
                    let grit_w = noise(q * 92.);
                    let crack = smoothstep(0.77, 0.95, ridged_fbm(q * 2.2 + V(2.1, -0.7, 1.3)));
                    let pw = q + warp(q * 0.95) * 0.28;
                    let macro_peel = fbm5(V(pw.0 * 1.45 + 3.7, pw.1 * 1.65, pw.2 * 1.45 - 2.4));
                    let fracture = ridged_fbm(q * 3.6 + V(-1.2, 0.9, 2.1));
                    let chip_teeth = noise(q * 36.);
                    let flake_signal =
                        macro_peel + (fracture - 0.5) * 0.30 + (chip_teeth - 0.5) * 0.14;
                    let dado_y = self.dado_height.unwrap_or(1.12);
                    let damp_zone = (1. - smoothstep(0.0, 0.42, y_w.max(0.))) * 0.16
                        + (1. - smoothstep(0.0, 0.13, (y_w - dado_y).abs())) * 0.13
                        + smoothstep(2.35, 2.75, y_w) * 0.12;
                    let cut = (0.83 - wear * 0.13 - damp_zone).clamp(0.55, 0.90);
                    let peel = smoothstep(cut, cut + 0.022, flake_signal);
                    let lip = smoothstep(cut - 0.024, cut, flake_signal) * (1. - peel);
                    0.0011 * fine + 0.0005 * grit_w + 0.0024 * (1. - peel) + 0.0018 * lip
                        - 0.0022 * crack
                        + 0.0007 * stain_field
                }
                Shader::BrushedMetal => {
                    let vert_grain = axes.1.1 > 0.5;
                    let (bu, bv) = if vert_grain { (v, u) } else { (u, v) };
                    let brush = noise(V(bu * 145., bv * 5.5, q.2 * 14.));
                    let grain = noise(V(bu * 230., bv * 11., q.0 * 6.));
                    let scratch = smoothstep(
                        0.84,
                        0.97,
                        ridged(V((u + v * 0.65) * 18., (v - u * 0.65) * 2.5, q.2 * 8.)),
                    );
                    0.0005 * brush + 0.00025 * grain - 0.0009 * scratch
                }
                Shader::PaintedMetal => {
                    let y_w = q.1 / scale;
                    let enamel = noise(q * 58.);
                    let scuff = smoothstep(
                        0.90,
                        0.985,
                        ridged(V((u + v * 0.7) * 38., (v - u * 0.7) * 16., q.2 * 12.)),
                    );
                    let chip_sig = fbm5(q * 3.2 + V(-2.1, 1.4, 0.8)) * 0.74
                        + ridged_fbm(q * 5.2 + V(1.3, -0.8, 2.2)) * 0.26;
                    let edge_bias = (1. - smoothstep(0.0, 0.22, y_w.max(0.))) * 0.08
                        + (1. - smoothstep(0.0, 0.30, (y_w - 1.0).abs())) * 0.05;
                    let chip_cut = (0.83 - wear * 0.10 - edge_bias).clamp(0.62, 0.90);
                    let chip = smoothstep(chip_cut, chip_cut + 0.025, chip_sig);
                    0.0005 * enamel + 0.0014 * (1. - chip) - 0.00035 * scuff
                }
                Shader::BuildingFacade => {
                    if is_horiz {
                        let roof_tex = 0.72 + 0.38 * fbm(q * 0.45 + V(1.1, 0.0, -2.3));
                        return 0.0015 * roof_tex;
                    }
                    let bw = 3.2 / scale;
                    let fh = 2.85 / scale;
                    let u_cell = u / bw;
                    let v_cell = v / fh;
                    let lu = u_cell - u_cell.floor();
                    let lv = v_cell - v_cell.floor();
                    if lu < 0.16 || lu > 0.84 || lv < 0.24 || lv > 0.84 {
                        let wall_tex =
                            0.78 + 0.28 * fbm(q * 0.55 + V(2.3, 1.1, -1.7)) + 0.08 * noise(q * 4.5);
                        return 0.010 * (if lv < 0.24 { 1.0 } else { 0.85 }) + 0.0012 * wall_tex;
                    }
                    let wu = (lu - 0.16) / 0.68;
                    let wv = (lv - 0.24) / 0.60;
                    if wu < 0.05
                        || wu > 0.95
                        || wv < 0.06
                        || wv > 0.94
                        || (wu - 0.50).abs() < 0.025
                        || (wv - 0.34).abs() < 0.022
                    {
                        0.002
                    } else {
                        -0.007
                    }
                }
                _ => unreachable!(),
            }
        };
        let ev = profile(p);
        let h0 = ev.height;
        surface.base = ev.rgb;
        surface.rough = ev.rough;
        if let Some(m) = ev.metal {
            surface.metal = m;
        }
        if self.emission.is_none()
            && let Some(em) = ev.emit
        {
            surface.emission = em;
        }
        let strength = self.strength.unwrap_or(bump);
        if strength > 0. {
            let eps = 0.001;
            let dt = ((height_at(p + t * eps) - h0) / eps * strength).clamp(-0.85, 0.85);
            let db = ((height_at(p + b * eps) - h0) / eps * strength).clamp(-0.85, 0.85);
            *n = (*n - (t * dt + b * db)).unit();
        }
    }
}
fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn noise(p: V) -> f64 {
    let [x, y, z] = p.a().map(|c| c.floor() as i64 as u32);
    let [u, v, w] = p.a().map(|c| {
        let f = c - c.floor();
        f * f * (3. - 2. * f)
    });
    let sample = |i: u32, j: u32, k: u32| {
        let mut h = x.wrapping_add(i).wrapping_mul(0x8da6b343)
            ^ y.wrapping_add(j).wrapping_mul(0xd8163841)
            ^ z.wrapping_add(k).wrapping_mul(0xcb1ab31f);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
        (h ^ (h >> 15)) as f64 / u32::MAX as f64
    };
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let plane = |k| {
        lerp(
            lerp(sample(0, 0, k), sample(1, 0, k), u),
            lerp(sample(0, 1, k), sample(1, 1, k), u),
            v,
        )
    };
    lerp(plane(0), plane(1), w)
}
pub(crate) fn fbm(p: V) -> f64 {
    (noise(p) + 0.5 * noise(p * 2.03) + 0.25 * noise(p * 4.11)) / 1.75
}
fn fbm5(p: V) -> f64 {
    (noise(p)
        + 0.5 * noise(p * 2.03)
        + 0.25 * noise(p * 4.11)
        + 0.125 * noise(p * 8.17)
        + 0.0625 * noise(p * 16.31))
        / 1.9375
}
fn ridged(p: V) -> f64 {
    (1.0 - (2.0 * noise(p) - 1.0).abs()).powi(2)
}
fn ridged_fbm(p: V) -> f64 {
    (ridged(p)
        + 0.5 * ridged(p * 2.13 + V(3.7, -1.9, 2.3))
        + 0.25 * ridged(p * 4.31 - V(1.2, 4.1, -0.8)))
        / 1.75
}
fn warp(p: V) -> V {
    V(
        fbm(p + V(1.7, 9.2, 3.1)) - 0.5,
        fbm(p + V(8.3, 2.8, -4.5)) - 0.5,
        fbm(p + V(-3.4, 5.1, 7.2)) - 0.5,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_and_uv_free_surface_finishes() {
        assert!(matches("?바닥*", "방바닥01"));
        let j=parse(br#"{"material_overrides":[{"match":"WALL","shader":"plaster","color":[0.6,0.7,0.8]},{"match":"curt?in*","shader":"fabric"},{"match":"floor","shader":"wood_plank"},{"match":"led","emissive":[0,8,2]},{"match":"*screen","shader":"glass"},{"match":"mirror","shader":"mirror"}]}"#).unwrap();
        let rules = Rule::parse(&j).unwrap();
        let sample = |names, p| {
            let f = Finish::matched(&rules, names).unwrap();
            let mut s = Surface::clay();
            let mut n = V::Y;
            f.unwrap().apply(&mut s, p, &mut n);
            (s, n)
        };
        let wall = ["white wall", "", ""];
        let wood = ["", "oak_floor", ""];
        let cloth = ["", "", "curtain.front"];
        for names in [wall, wood, cloth] {
            let pos = V(0.037, 0., -0.052);
            let (a, n) = sample(names, pos);
            let (b, _) = sample(names, pos + V(0.014, 0., 0.019));
            let (repeat, rn) = sample(names, pos);
            assert_ne!(a.base, b.base);
            assert_eq!(a.base, repeat.base);
            assert_eq!(n.a(), rn.a());
            assert!(n.dot(V::Y) < 0.9999999);
        }
        let plank = sample(wood, V(0.2, 0., 0.09)).0;
        let seam = sample(wood, V(0.2, 0., 0.)).0;
        assert!(plank.base[0] > seam.base[0] * 1.1);
        let led = sample(["vacuum_led", "", ""], V::default()).0;
        assert_eq!(led.emission, [0., 8., 2.]);
        let fabric = sample(cloth, V::default()).0;
        assert!(fabric.sheen > 0.);
        let glass = sample(["tv_screen", "", ""], V::default()).0;
        assert!(glass.rough < 0.1 && glass.dielectric > Surface::clay().dielectric);
        let mirror = sample(["mirror", "", ""], V::default()).0;
        assert!(mirror.metal == 1. && mirror.rough < glass.rough);
        assert!(Finish::matched(&rules, ["wood", "", ""]).unwrap().is_none());
    }

    #[test]
    fn architectural_weathered_and_wet_shaders_vary_across_world_space() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"floor","shader":"wet_concrete","color":[0.28,0.29,0.28],"wetness":0.7,"wear":0.6},
                {"match":"wall","shader":"weathered_wall","color":[0.7,0.69,0.65],"secondary_color":[0.18,0.34,0.28],"dado_height":1.1,"wear":0.65},
                {"match":"door","shader":"brushed_metal","color":[0.7,0.72,0.75],"wear":0.4},
                {"match":"column","shader":"concrete","color":[0.5,0.5,0.5],"wear":0.5}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let eval = |name, p| {
            let mut s = Surface::clay();
            let mut n = V(0., 0., 1.);
            Finish::matched(&rules, [name, "", ""])
                .unwrap()
                .unwrap()
                .apply(&mut s, p, &mut n);
            (s, n)
        };
        let low_wall = eval("wall", V(1.2, 0.4, 0.)).0;
        let high_wall = eval("wall", V(1.2, 1.8, 0.)).0;
        assert!(low_wall.base[1] > low_wall.base[0]);
        assert!(high_wall.base[0] > low_wall.base[0] * 1.5);

        let mut min_r = 1.0_f64;
        let mut max_r = 0.0_f64;
        for i in 0..25 {
            let p = V(i as f64 * 0.43, 0., i as f64 * 0.31);
            let (s, _) = eval("floor", p);
            min_r = min_r.min(s.rough);
            max_r = max_r.max(s.rough);
        }
        assert!(max_r - min_r > 0.25);

        let (metal, mn) = eval("door", V(0.5, 1.0, 0.));
        assert!(metal.metal > 0.9 && mn.dot(V(0., 0., 1.)) < 0.9999999);
        let (conc, cn) = eval("column", V(0.3, 0.7, 0.2));
        assert!(conc.rough > 0.6 && cn.dot(V(0., 0., 1.)) < 0.9999999);
    }

    #[test]
    fn painted_metal_and_building_facade_vary_and_emit_windows() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"door","shader":"painted_metal","color":[0.14,0.18,0.20],"wear":0.75},
                {"match":"apt","shader":"building_facade","color":[0.08,0.10,0.13],"wear":0.45}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let mut s_door_a = Surface::clay();
        let mut n_door = V(1., 0., 0.);
        Finish::matched(&rules, ["door", "", ""])
            .unwrap()
            .unwrap()
            .apply(&mut s_door_a, V(1.2, 1.0, 2.0), &mut n_door);
        let mut s_door_b = Surface::clay();
        let mut n_door_b = V(1., 0., 0.);
        Finish::matched(&rules, ["door", "", ""])
            .unwrap()
            .unwrap()
            .apply(&mut s_door_b, V(1.2, 1.8, 3.4), &mut n_door_b);
        assert_ne!(s_door_a.base, s_door_b.base);

        let f_apt = Finish::matched(&rules, ["apt", "", ""]).unwrap().unwrap();
        let mut any_lit = false;
        let mut any_spandrel_dark = false;
        for cell_z in 0..8 {
            for cell_y in 0..4 {
                let mut s_win = Surface::clay();
                let mut nw = V(1., 0., 0.);
                f_apt.apply(
                    &mut s_win,
                    V(
                        -10.0,
                        cell_y as f64 * 2.85 + 1.5,
                        cell_z as f64 * 3.2 + 1.15,
                    ),
                    &mut nw,
                );
                if s_win.emission.iter().any(|&v| v > 0.05) {
                    any_lit = true;
                }
                let mut s_sp = Surface::clay();
                let mut ns = V(1., 0., 0.);
                f_apt.apply(
                    &mut s_sp,
                    V(-10.0, cell_y as f64 * 2.85 + 0.1, cell_z as f64 * 3.2 + 0.2),
                    &mut ns,
                );
                if s_sp.emission == [0., 0., 0.] {
                    any_spandrel_dark = true;
                }
            }
        }
        assert!(any_lit);
        assert!(any_spandrel_dark);
    }

    #[test]
    fn material_preset_applies_defaults_and_respects_overrides() {
        let j = parse(
            br#"{
            "material_overrides": [
                {"match":"*floor*","preset":"concrete_wet","wetness":0.85}
            ]
        }"#,
        )
        .unwrap();
        let rules = Rule::parse(&j).unwrap();
        let f = Finish::matched(&rules, ["wet_floor", "", ""])
            .unwrap()
            .unwrap();
        assert!(matches!(f.shader, Shader::WetConcrete));
        assert_eq!(f.wetness, Some(0.85));
        assert_eq!(f.rough, Some(0.45));

        let bad =
            parse(br#"{"material_overrides":[{"match":"wall","preset":"unknown"}]}"#).unwrap();
        assert!(Rule::parse(&bad).is_err());
    }
}
