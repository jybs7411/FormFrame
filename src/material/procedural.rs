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
}
#[derive(Clone, Default)]
pub(super) struct Finish {
    shader: Shader,
    color: Option<[f64; 3]>,
    rough: Option<f64>,
    metal: Option<f64>,
    pub(super) emission: Option<[f64; 3]>,
    strength: Option<f64>,
    scale: Option<f64>,
    sheen: Option<f64>,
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
        if j["shader"] != J::Null {
            self.shader = match j["shader"].s()? {
                "standard" => Shader::Standard,
                "wood_plank" => Shader::Wood,
                "plaster" => Shader::Plaster,
                "fabric" => Shader::Fabric,
                "glass" => Shader::Glass,
                "mirror" => Shader::Mirror,
                _ => return fail("unknown material shader"),
            };
        }
        for (key, slot) in [
            ("roughness", &mut self.rough),
            ("metallic", &mut self.metal),
            ("sheen", &mut self.sheen),
            ("bump_strength", &mut self.strength),
            ("bump_scale", &mut self.scale),
        ] {
            if j[key] != J::Null {
                let x = j[key].f()?;
                if x < 0.
                    || (key == "bump_scale" && x == 0.)
                    || (matches!(key, "roughness" | "metallic" | "sheen") && x > 1.)
                {
                    return fail("invalid material override scalar");
                }
                *slot = Some(x);
            }
        }
        for (key, slot) in [("color", &mut self.color), ("emissive", &mut self.emission)] {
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
        };
        surface.rough = self.rough.unwrap_or(rough);
        surface.metal = self.metal.unwrap_or(metal);
        surface.sheen = self.sheen.unwrap_or(sheen);
        if !matches!(self.shader, Shader::Wood | Shader::Plaster | Shader::Fabric) {
            return;
        }
        let p = p * self.scale.unwrap_or(1.);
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
        let profile = |q: V| -> (f64, f64) {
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
                    (tone, 0.0025 * grain + 0.003 * joint)
                }
                Shader::Plaster => {
                    let fine = noise(q * 95.);
                    (0.94 + 0.12 * fbm(q * 1.7), fine * 0.0014)
                }
                Shader::Fabric => {
                    let warp = (u * std::f64::consts::TAU * 85.).sin();
                    let weft = (v * std::f64::consts::TAU * 85.).sin();
                    (
                        0.95 + 0.05 * warp * weft,
                        0.0009 * (warp + weft + warp * weft),
                    )
                }
                _ => unreachable!(),
            }
        };
        let (albedo, height) = profile(p);
        surface.base = surface.base.map(|c| c * albedo);
        surface.rough = (surface.rough + (1. - albedo) * 0.28).clamp(0.02, 1.);
        let strength = self.strength.unwrap_or(bump);
        if strength > 0. {
            let eps = 0.001;
            let dt = (profile(p + t * eps).1 - height) / eps;
            let db = (profile(p + b * eps).1 - height) / eps;
            *n = (*n - (t * dt + b * db) * strength).unit();
        }
    }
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
}
