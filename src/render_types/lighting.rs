use super::*;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone)]
pub struct LocalLight {
    id: Option<Arc<str>>,
    pos: V,
    color: V,
    intensity: f64,
    range: f64,
    dir: V,
    cone: Option<[f64; 2]>,
}

impl LocalLight {
    pub fn incident(&self, p: V) -> Option<(V, V)> {
        let delta = self.pos - p;
        let d2 = delta.dot(delta);
        let t = d2 / self.range.powi(2);
        if t >= 1. || d2 < 1e-16 || self.intensity == 0. {
            return None;
        }
        let l = delta * (1. / d2.sqrt());
        let mut attenuation = (1. - t * t).powi(2) / d2.max(1e-4);
        if let Some([inner, outer]) = self.cone {
            let cosine = self.dir.dot(-l);
            if cosine < outer {
                return None;
            }
            if cosine < inner {
                let u = (cosine - outer) / (inner - outer);
                attenuation *= u * u * (3. - 2. * u);
            }
        }
        Some((l, self.color * (self.intensity * attenuation)))
    }
    fn patch(&mut self, j: &J) -> R<()> {
        for (field, value) in [
            ("pos", &mut self.pos),
            ("color", &mut self.color),
            ("dir", &mut self.dir),
        ] {
            if j[field] != J::Null {
                *value = j[field].numbers::<3>()?.into();
            }
        }
        self.dir = self.dir.unit();
        self.range = j["range"].opt_f(self.range)?;
        self.intensity = j["intensity"].opt_f(self.intensity)?;
        if self.dir.len() < 0.99
            || self.range <= 0.
            || self.intensity < 0.
            || self.color.a().iter().any(|&c| c < 0.)
        {
            return fail("invalid local light direction, color, range or intensity");
        }
        Ok(())
    }
}
struct Attachment {
    actor: Option<usize>,
    bone: Option<String>,
    offset: V,
    target: Option<V>,
}
pub struct LocalLights {
    base: Vec<LocalLight>,
    attachments: Vec<Attachment>,
    keys: Vec<(usize, J, Vec<(usize, LocalLight)>)>,
}
impl LocalLights {
    pub fn parse(j: &J) -> R<Self> {
        let mut base = Vec::new();
        let mut attachments = Vec::new();
        let mut bounds = [0; 3];
        let fields = ["point_lights", "spot_lights"];
        let actor_count = usize::from(j["model"] != J::Null) + j["actors"].list()?.len();
        for (kind, name) in fields.iter().enumerate() {
            let mut ids = BTreeSet::new();
            for entry in j[name].list()? {
                entry.obj()?;
                let id = if entry["id"] == J::Null {
                    None
                } else {
                    let id = entry["id"].s()?;
                    if id.is_empty() || !ids.insert(id) {
                        return fail("local light ids must be nonempty and unique per type");
                    }
                    Some(Arc::from(id))
                };
                let cone = if kind == 1 {
                    let outer = entry["outer_deg"].opt_f(35.)?;
                    let inner = entry["inner_deg"].opt_f(outer.min(20.))?;
                    if !(0.0..=90.).contains(&outer)
                        || outer == 0.
                        || !(0.0..=outer).contains(&inner)
                    {
                        return fail(
                            "spot lights require 0 <= inner_deg <= outer_deg <= 90 and outer_deg > 0",
                        );
                    }
                    Some([inner, outer].map(|a| a.to_radians().cos()))
                } else {
                    None
                };
                let mut light = LocalLight {
                    id,
                    pos: V::default(),
                    color: [1.; 3].into(),
                    intensity: 1.,
                    range: 5.,
                    dir: -V::Y,
                    cone,
                };
                light.patch(entry)?;
                let bone = (entry["attach_bone"] != J::Null)
                    .then(|| entry["attach_bone"].s().map(str::to_owned))
                    .transpose()?;
                let actor = if entry["attach_actor"] != J::Null || bone.is_some() {
                    let index = entry["attach_actor"].opt_u(0)?;
                    if index >= actor_count {
                        return fail("local light attach_actor out of range");
                    }
                    Some(index)
                } else {
                    None
                };
                let offset = if entry["offset"] == J::Null {
                    V::default()
                } else {
                    entry["offset"].numbers::<3>()?.into()
                };
                let target: Option<V> = if entry["target"] != J::Null {
                    if entry["dir"] != J::Null {
                        return fail("spot light accepts dir or target");
                    }
                    Some(entry["target"].numbers::<3>()?.into())
                } else {
                    None
                };
                if actor.is_none()
                    && target.is_some_and(|t| (t - (light.pos + offset)).len() < 1e-12)
                {
                    return fail("spot light target coincides with position");
                }
                base.push(light);
                attachments.push(Attachment {
                    actor,
                    bone,
                    offset,
                    target,
                });
            }
            bounds[kind + 1] = base.len();
        }
        let mut keys = vec![];
        for k in j["light_keys"].list()? {
            if base.is_empty() && fields.iter().all(|name| k[name] == J::Null) {
                continue;
            }
            let mut values = Vec::new();
            for (kind, name) in fields.iter().enumerate() {
                let group = &base[bounds[kind]..bounds[kind + 1]];
                let mut seen = BTreeSet::new();
                for (index, patch) in k[name].list()?.iter().enumerate() {
                    let i = if patch["id"] == J::Null {
                        index
                    } else {
                        let id = patch["id"].s()?;
                        group
                            .iter()
                            .position(|l| l.id.as_deref() == Some(id))
                            .ok_or("unknown keyed local light id")?
                    };
                    if !seen.insert(i) {
                        return fail("duplicate local light key");
                    }
                    if patch["dir"] != J::Null
                        && attachments
                            .get(bounds[kind] + i)
                            .is_some_and(|a| a.target.is_some())
                    {
                        return fail("cannot key dir on target-driven spot light");
                    }
                    let mut light = group
                        .get(i)
                        .ok_or("local light key index out of range")?
                        .clone();
                    light.patch(patch)?;
                    values.push((bounds[kind] + i, light));
                }
            }
            keys.push((k["frame"].u()?, k["curve"].clone(), values));
        }
        Ok(Self {
            base,
            attachments,
            keys,
        })
    }
    pub fn resolve(
        &self,
        frame: usize,
        mut transform: impl FnMut(usize, Option<&str>) -> R<M>,
    ) -> R<Vec<LocalLight>> {
        let next = self.keys.partition_point(|(f, _, _)| *f <= frame);
        let (start, curve, values) = next.checked_sub(1).map_or((0, &J::Null, &[][..]), |i| {
            let (f, c, lights) = &self.keys[i];
            (*f, c, &lights[..])
        });
        let mut result = self.base.clone();
        for (i, light) in values {
            result[*i] = light.clone();
        }
        if let Some((end, _, other)) = self.keys.get(next) {
            let u = crate::timeline::ease(curve, (frame - start) as f64 / (*end - start) as f64)?;
            let mut goal = self.base.clone();
            for (i, light) in other {
                goal[*i] = light.clone();
            }
            for (l, r) in result.iter_mut().zip(goal) {
                l.pos = l.pos.lerp(r.pos, u);
                l.color = l.color.lerp(r.color, u);
                l.dir = Q::default()
                    .slerp(Q::arc(l.dir, r.dir), u)
                    .rot(l.dir)
                    .unit();
                l.range += (r.range - l.range) * u;
                l.intensity += (r.intensity - l.intensity) * u;
            }
        }
        for (l, a) in result.iter_mut().zip(&self.attachments) {
            l.pos = l.pos + a.offset;
            if let Some(actor) = a.actor {
                let m = transform(actor, a.bone.as_deref())?;
                l.pos = m.pt(l.pos);
                l.dir = m.dir(l.dir).unit();
            }
            if let Some(target) = a.target {
                l.dir = (target - l.pos).unit();
            }
            if l.cone.is_some() && l.dir.len() < 0.99 {
                return fail("degenerate resolved spot light direction");
            }
        }
        Ok(result)
    }
    pub fn write_track(lights: &[LocalLight], row: &mut J, unity: bool) {
        let v = |p: V| nums([p.0, p.1, if unity { -p.2 } else { p.2 }]);
        for light in lights {
            let mut value = obj([
                ("pos", v(light.pos)),
                ("color", nums(light.color.a())),
                ("intensity", J::Num(light.intensity)),
                ("range", J::Num(light.range)),
            ]);
            if let Some(id) = &light.id {
                value["id"] = st(id);
            }
            let key = if let Some([inner, outer]) = light.cone {
                value["dir"] = v(light.dir);
                value["inner_deg"] = J::Num(inner.acos().to_degrees());
                value["outer_deg"] = J::Num(outer.acos().to_degrees());
                "spot_lights"
            } else {
                "point_lights"
            };
            row[key].push(value).unwrap();
        }
    }
}

pub struct Environment {
    levels: Vec<(usize, usize, Vec<[f32; 3]>)>,
}
impl Environment {
    pub fn new(rig: Lights, background: Option<[V; 2]>) -> Self {
        let [top, bottom] = background.unwrap_or([V(0.48, 0.63, 0.86), V(0.22, 0.17, 0.13)]);
        let (mut w, mut h) = (64, 32);
        let mut image = Vec::with_capacity(w * h);
        for y in 0..h {
            let lat = std::f64::consts::PI * (0.5 - (y as f64 + 0.5) / h as f64);
            let hemi = (lat.sin() + 1.) * 0.5;
            for x in 0..w {
                let lon = std::f64::consts::TAU * ((x as f64 + 0.5) / w as f64 - 0.5);
                let d = V(lon.cos() * lat.cos(), lat.sin(), lon.sin() * lat.cos());
                let sky = bottom.lerp(top, hemi);
                let moon =
                    rig.color[0] * (rig.intensity[0] * d.dot(rig.dir[0]).max(0.).powi(96) * 2.);
                image.push(std::array::from_fn(|i| {
                    (sky.a()[i] * rig.ambient.a()[i] * 3. + moon.a()[i]) as f32
                }));
            }
        }
        let mut levels = vec![(w, h, image)];
        while h > 1 {
            let pixels = &levels.last().unwrap().2;
            let mut mip = Vec::with_capacity(w * h / 4);
            for y in (0..h).step_by(2) {
                for x in (0..w).step_by(2) {
                    let k = y * w + x;
                    mip.push(std::array::from_fn(|i| {
                        (pixels[k][i] + pixels[k + 1][i] + pixels[k + w][i] + pixels[k + w + 1][i])
                            * 0.25
                    }));
                }
            }
            w /= 2;
            h /= 2;
            levels.push((w, h, mip));
        }
        Self { levels }
    }
    pub fn sample(&self, r: V, roughness: f64) -> V {
        let u = 0.5 + r.2.atan2(r.0) / std::f64::consts::TAU;
        let v = 0.5 - r.1.clamp(-1., 1.).asin() / std::f64::consts::PI;
        let level = roughness.clamp(0., 1.) * (self.levels.len() - 1) as f64;
        let sample = |l: usize| {
            let (w, h, pixels) = &self.levels[l];
            let x = u * *w as f64 - 0.5;
            let y = (v * *h as f64 - 0.5).clamp(0., (*h - 1) as f64);
            let a = (x.floor() as isize).rem_euclid(*w as isize) as usize;
            let b = (a + 1) % w;
            let row = |j: usize| {
                let p = |i: usize| V::from(pixels[j * w + i].map(f64::from));
                p(a).lerp(p(b), x - x.floor())
            };
            row(y as usize).lerp(row((y as usize + 1).min(h - 1)), y.fract())
        };
        sample(level as usize).lerp(
            sample((level as usize + 1).min(self.levels.len() - 1)),
            level.fract(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attached_spot_key_tracks_and_range() {
        let j=parse(br#"{"model":"actor.glb","point_lights":[{"id":"lamp","color":[0,2,0],"range":4}],"spot_lights":[{"id":"phone","attach_bone":"hand","offset":[0,0,1],"dir":[0,0,1],"outer_deg":30}],"light_keys":[{"frame":8,"point_lights":[{"id":"lamp","intensity":5}]}]}"#).unwrap();
        let lights = LocalLights::parse(&j)
            .unwrap()
            .resolve(4, |i, b| {
                assert_eq!((i, b), (0, Some("hand")));
                Ok(M([V(0., 0., -1.), V::Y, V(1., 0., 0.)], V(4., 0., 2.)))
            })
            .unwrap();
        let near = lights[0].incident(V::Y).unwrap().1;
        let far = lights[0].incident(V::Y * 2.).unwrap().1;
        assert!(near.1 > 4. * far.1 && far.1 > 0. && near.0 == 0. && near.2 == 0.);
        assert!(lights[0].incident(V::Y * 4.).is_none());
        assert!(lights[1].incident(V(6., 0., 2.)).is_some());
        assert!(lights[1].incident(V(5., 0., 3.)).is_none());
        let mut row = obj([]);
        LocalLights::write_track(&lights, &mut row, true);
        let point = &row["point_lights"].items().unwrap()[0];
        let spot = &row["spot_lights"].items().unwrap()[0];
        assert_eq!(point["intensity"].f().unwrap(), 3.);
        assert_eq!(spot["pos"].numbers::<3>().unwrap(), [5., 0., -2.]);
        assert_eq!(spot["dir"].numbers::<3>().unwrap(), [1., 0., 0.]);
    }
    #[test]
    fn reflected_moon_is_filtered_by_roughness() {
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.dir[0] = V(1., 0., 0.);
        rig.color[0] = V(0., 0., 2.);
        rig.ambient = V::default();
        let env = Environment::new(rig, None);
        let smooth = env.sample(rig.dir[0], 0.);
        let rough = env.sample(rig.dir[0], 1.);
        assert!(smooth.2 > 2. && smooth.2 > rough.2 * 4. && smooth.0 == 0.);
        assert!(env.sample(-rig.dir[0], 0.).2 < 0.001);
        let mut metal = crate::material::Surface::clay();
        metal.metal = 1.;
        metal.base = [1.; 3];
        metal.rough = 0.;
        let mirror = metal.shade(
            V::default(),
            rig.dir[0],
            rig.dir[0],
            -rig.dir[0],
            0.,
            Style::legacy(),
            Some(rig),
            &[],
            &env,
        );
        metal.rough = 1.;
        let matte = metal.shade(
            V::default(),
            rig.dir[0],
            rig.dir[0],
            -rig.dir[0],
            0.,
            Style::legacy(),
            Some(rig),
            &[],
            &env,
        );
        assert!(mirror[2] > matte[2] * 4. && mirror[0] == 0.);
    }
    #[test]
    fn local_lights_contribute_diffuse_and_specular() {
        let j=parse(br#"{"point_lights":[{"pos":[0,1,0],"color":[1,0,0]}],"spot_lights":[{"pos":[0,1,0],"color":[0,1,0]}]}"#).unwrap();
        let lights = LocalLights::parse(&j)
            .unwrap()
            .resolve(0, |_, _| unreachable!())
            .unwrap();
        let mut rig = Lights::preset(Style::legacy(), 1., Tr::default().mat(), true);
        rig.intensity = [0.; 3];
        rig.ambient = V::default();
        let env = Environment::new(rig, None);
        let shade = |s: &crate::material::Surface, eye| {
            s.shade(
                V::default(),
                V::Y,
                eye,
                V::Y,
                1.,
                Style::legacy(),
                Some(rig),
                &lights,
                &env,
            )
        };
        let mut s = crate::material::Surface::clay();
        let clay = shade(&s, V::Y);
        assert!(clay[0] > 0.5 && clay[1] > 0.5 && clay[2] == 0.);
        s.metal = 1.;
        s.rough = 0.08;
        let gloss = shade(&s, V::Y);
        let edge = shade(&s, V(1., 0.1, 0.).unit());
        assert!(gloss[0] > edge[0] * 10. && gloss[1] > edge[1] * 10.);
    }
}
