use crate::{
    R, fail,
    json::*,
    material::{Texture, fbm},
    math::V,
};
use std::mem::size_of;

pub struct Clock(Vec<(f64, f64)>);
impl Clock {
    pub fn new(j: &J) -> R<Self> {
        let mut stops = j
            .list()?
            .iter()
            .map(|s| Ok((s["t"].f()?, s["duration_s"].f()?)))
            .collect::<R<Vec<_>>>()?;
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.iter().any(|&(s, d)| s < 0. || d <= 0.)
            || stops.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0)
        {
            return fail("hitstops must be positive and non-overlapping");
        }
        Ok(Self(stops))
    }
    pub fn at(&self, t: f64) -> f64 {
        let mut held = 0.;
        for &(s, d) in &self.0 {
            if t < s {
                break;
            }
            if t < s + d {
                return s - held;
            }
            held += d
        }
        t - held
    }
    pub fn duration(&self, mut t: f64) -> f64 {
        for &(s, d) in &self.0 {
            if s > t {
                break;
            }
            t += d
        }
        t
    }
}

fn vector(j: &J, default: V) -> R<V> {
    if *j == J::Null {
        Ok(default)
    } else {
        Ok(j.numbers::<3>()?.into())
    }
}
struct Anchor {
    actor: usize,
    bone: Option<usize>,
    offset: V,
}
pub struct Request {
    pub t: f64,
    pub actor: usize,
    pub bone: Option<usize>,
    pub offset: V,
    pub pos: V,
}
#[derive(Clone, Copy)]
struct Paint {
    colors: [V; 2],
    opacity: f64,
    add: bool,
    noise: f64,
    edge: Option<V>,
    texture: Option<usize>,
}
impl Paint {
    fn new(j: &J, colors: [V; 2], bright: f64, add: bool, texture: Option<usize>) -> R<Self> {
        let intensity = j["intensity"].opt_f(bright)?;
        Ok(Self {
            colors: colors.map(|c| c * intensity),
            noise: j["noise"].opt_f(if j["kind"].s().ok() == Some("decal") {
                0.5
            } else {
                0.
            })?,
            edge: (j["edge_color"] != J::Null)
                .then(|| j["edge_color"].numbers::<3>().map(V::from))
                .transpose()?,
            texture,
            opacity: j["opacity"].opt_f(0.9)?,
            add: j["blend"].s().map_or(add, |s| s == "add"),
        })
    }
}
struct Trail {
    first: usize,
    count: usize,
    history: f64,
    paint: Paint,
}
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Sparks,
    Dust,
    Embers,
    Rain,
    Ring,
    Bolt(Bolt),
    Decal { rotation: f64, spin: f64 },
}
#[derive(Clone, Copy, PartialEq)]
struct Bolt {
    target: Option<[f64; 3]>,
    direction: [f64; 3],
    jitter: f64,
    branches: usize,
    flicker: f64,
}
struct Emitter {
    kind: Kind,
    paint: Paint,
    size: [f64; 2],
    normal: Option<V>,
    life: f64,
}
#[derive(Clone, Copy)]
struct Particle {
    pos: V,
    vel: V,
    u: f64,
    emitter: usize,
    seed: u32,
}
struct Birth {
    time: f64,
    origin: Option<usize>,
    pos: V,
    velocity: V,
    life: f64,
    drag: f64,
    gravity: f64,
    emitter: usize,
    seed: u32,
}
pub struct Effects {
    pub points: Vec<Request>,
    textures: Vec<Texture>,
    trails: Vec<Trail>,
    emitters: Vec<Emitter>,
    births: Vec<Birth>,
    frames: Vec<Vec<Particle>>,
}
fn reserve(budget: &mut usize, bytes: usize) -> R<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or("VFX snapshots exceed working memory estimate")?;
    Ok(())
}
fn random(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    f64::from(*seed) / 4294967296.
}
fn velocity(seed: &mut u32, dir: V, spread: f64, speed: f64) -> V {
    let theta = random(seed) * std::f64::consts::TAU;
    let cos = 1. - random(seed) * (1. - spread.cos());
    let axis = dir.perp();
    (dir * cos + (axis * theta.cos() + dir.cross(axis) * theta.sin()) * (1. - cos * cos).sqrt())
        * (speed * (0.65 + 0.7 * random(seed)))
}
impl Effects {
    pub fn new(
        j: &J,
        start: usize,
        end: usize,
        fps: f64,
        budget: &mut usize,
        resolve: impl Fn(usize, Option<&str>) -> R<Option<usize>>,
    ) -> R<Self> {
        let mut fx = Self {
            points: vec![],
            textures: vec![],
            trails: vec![],
            emitters: vec![],
            births: vec![],
            frames: vec![],
        };
        let mut textures = std::collections::BTreeMap::new();
        let limit = j["texture_max"].opt_u(512)?;
        for c in j["vfx_trails"]
            .list()?
            .iter()
            .chain(j["vfx_particles"].list()?)
        {
            if let Ok(path) = c["texture"].s()
                && !textures.contains_key(path)
            {
                textures.insert(path, fx.textures.len());
                fx.textures
                    .push(Texture::sprite(std::path::Path::new(path), limit, budget)?);
            }
        }
        let texture = |j: &J| j["texture"].s().ok().and_then(|p| textures.get(p).copied());
        let anchor = |actor: usize, bone: Option<&str>, offset: V| -> R<Anchor> {
            Ok(Anchor {
                actor,
                bone: resolve(actor, bone)?,
                offset,
            })
        };
        let point =
            |points: &mut Vec<Request>, a: &Anchor, t: f64, budget: &mut usize| -> R<usize> {
                reserve(budget, 2 * size_of::<Request>() + size_of::<usize>())?;
                points.push(Request {
                    actor: a.actor,
                    bone: a.bone,
                    t,
                    offset: a.offset,
                    pos: V::default(),
                });
                Ok(points.len() - 1)
            };
        for tr in j["vfx_trails"].list()? {
            let actor = tr["actor"].opt_u(0)?;
            let bone = tr["bone"].s().ok();
            let endpoint = |k: &str, offset: V| -> R<Anchor> {
                let name = tr[k]
                    .s()
                    .ok()
                    .or(bone)
                    .ok_or("trail needs bone or both endpoints")?;
                anchor(actor, Some(name), offset)
            };
            let base = endpoint("from_bone", vector(&tr["base_offset"], V::default())?)?;
            let tip = endpoint("to_bone", vector(&tr["tip_offset"], V(0., 0.9, 0.))?)?;
            let t0 = tr["t0"].opt_f(0.)?;
            let t1 = tr["t1"].opt_f(f64::INFINITY)?;
            if t1 < t0 {
                return fail("trail t1 precedes t0");
            }
            let history = tr["trail_s"].opt_f(0.16)?;
            let hz = (fps * tr["samples"].opt_u(4)? as f64).max(120.);
            let from = (start as f64 / fps - history).max(t0);
            let to = (end as f64 / fps).min(t1);
            let first = fx.points.len();
            let color = vector(&tr["color"], V(0.4, 0.85, 1.))?;
            let mut paint = Paint::new(
                tr,
                [color, vector(&tr["tip_color"], color)?],
                2.5,
                true,
                texture(tr),
            )?;
            paint.opacity = tr["opacity"].opt_f(0.85)?;
            if from <= to {
                let a = (from * hz).ceil() as usize;
                let b = (to * hz).floor() as usize;
                for k in a..=b {
                    let t = k as f64 / hz;
                    point(&mut fx.points, &base, t, budget)?;
                    point(&mut fx.points, &tip, t, budget)?;
                }
            }
            fx.trails.push(Trail {
                first,
                count: (fx.points.len() - first) / 2,
                history,
                paint,
            });
        }
        for e in j["vfx_particles"].list()? {
            let name = e["kind"].s()?;
            let down = matches!(name, "bolt" | "rain");
            let dir = vector(&e["dir"], if down { -V::Y } else { V::Y })?.unit();
            let kind = match name {
                "sparks" => Kind::Sparks,
                "dust" => Kind::Dust,
                "embers" => Kind::Embers,
                "rain" => Kind::Rain,
                "ring" => Kind::Ring,
                "decal" => Kind::Decal {
                    rotation: e["rotation_deg"].opt_f(0.)?.to_radians(),
                    spin: e["spin_deg_s"].opt_f(0.)?.to_radians(),
                },
                "bolt" => {
                    if e["target"] != J::Null && (e["dir"] != J::Null || e["length"] != J::Null) {
                        return fail("bolt needs target or dir/length");
                    }
                    Kind::Bolt(Bolt {
                        target: (e["target"] != J::Null)
                            .then(|| e["target"].numbers::<3>())
                            .transpose()?,
                        direction: (dir * e["length"].opt_f(3.)?).a(),
                        jitter: e["jitter"].opt_f(0.22)?,
                        branches: e["branches"].opt_u(3)?,
                        flicker: e["flicker_hz"].opt_f(24.)?,
                    })
                }
                _ => return fail("unknown particle kind"),
            };
            let rain = kind == Kind::Rain;
            let ring = kind == Kind::Ring;
            let dust = kind == Kind::Dust;
            let bolt = matches!(kind, Kind::Bolt(_));
            let decal = matches!(kind, Kind::Decal { .. });
            let stationary = ring || bolt || decal;
            let add = !rain && !dust && !decal;
            let pos = vector(&e["pos"], V::default())?;
            let at = &e["attach"];
            if (*at == J::Null) == (e["pos"] == J::Null) {
                return fail("particle needs exactly one of pos or attach");
            }
            let attached = if *at != J::Null {
                Some(anchor(
                    at["actor"].opt_u(0)?,
                    at["bone"].s().ok(),
                    vector(&at["offset"], V::default())?,
                )?)
            } else {
                None
            };
            let colors = if e["color"] != J::Null {
                let v = e["color"].items()?;
                [vector(&v[0], V::Y)?, vector(&v[1], V::Y)?]
            } else if decal || bolt {
                [V(1., 1., 1.); 2]
            } else if rain {
                [V(0.7, 0.8, 1.); 2]
            } else if dust {
                [V(0.7, 0.55, 0.4); 2]
            } else {
                [V(1., 0.9, 0.45), V(1., 0.25, 0.04)]
            };
            let normal = if e["normal"] != J::Null {
                Some(vector(&e["normal"], V::Y)?.unit())
            } else {
                None
            };
            if dir.len() < 0.99 || normal.is_some_and(|v| v.len() < 0.99) {
                return fail("particle direction and normal must be nonzero");
            }
            let size = if e["size"] != J::Null {
                e["size"].numbers()?
            } else if ring || decal {
                [0.04, 0.8]
            } else if dust {
                [0.04, 0.16]
            } else {
                [0.025, 0.009]
            };
            let emitter = fx.emitters.len();
            let life = e["life_s"].opt_f(0.45)?;
            fx.emitters.push(Emitter {
                life,
                kind,
                size,
                normal,
                paint: Paint::new(
                    e,
                    colors,
                    if add {
                        3.
                    } else if decal {
                        1.
                    } else {
                        0.6
                    },
                    add,
                    texture(e),
                )?,
            });
            let t0 = e["t0"].opt_f(0.)?;
            let t1 = e["t1"].opt_f(t0)?.max(t0);
            let count = e["count"].opt_u(if stationary { 1 } else { 24 })?;
            let mut seed = e["seed"].opt_u(0)? as u32;
            let spread = e["spread_deg"]
                .opt_f(if rain { 4. } else { 55. })?
                .to_radians();
            let speed = e["speed"].opt_f(if stationary {
                0.
            } else if dust {
                0.45
            } else {
                2.5
            })?;
            let gravity = e["gravity"].opt_f(if kind == Kind::Sparks { -5. } else { 0. })?;
            let drag = e["drag"].opt_f(0.6)?;
            for k in 0..count {
                let time = t0 + (t1 - t0) * (k as f64 / (count.saturating_sub(1).max(1) as f64));
                let velocity = velocity(&mut seed, dir, spread, speed);
                if time > end as f64 / fps || time + life < start as f64 / fps {
                    continue;
                }
                reserve(budget, 2 * size_of::<Birth>())?;
                let origin = if let Some(a) = &attached {
                    if bolt {
                        let first = start.max((time * fps).ceil() as usize);
                        let last = end.min(((time + life) * fps).floor() as usize);
                        if first > last {
                            continue;
                        }
                        let index = fx.points.len();
                        for frame in first..=last {
                            point(&mut fx.points, a, frame as f64 / fps, budget)?;
                        }
                        Some(index)
                    } else {
                        Some(point(&mut fx.points, a, time, budget)?)
                    }
                } else {
                    None
                };
                fx.births.push(Birth {
                    time,
                    origin,
                    seed,
                    pos,
                    velocity,
                    life,
                    gravity,
                    drag,
                    emitter,
                });
            }
        }
        if !fx.births.is_empty() {
            reserve(budget, (end - start + 1) * size_of::<Vec<Particle>>())?;
            fx.frames.resize_with(end - start + 1, Vec::new);
            for b in &fx.births {
                let first = start.max((b.time * fps).ceil() as usize);
                let last = end.min(((b.time + b.life) * fps).floor() as usize);
                if last >= first {
                    reserve(budget, (last - first + 1) * size_of::<Particle>() * 4)?;
                }
            }
        }
        Ok(fx)
    }
    pub fn simulate(&mut self, start: usize, end: usize, fps: f64) -> R<()> {
        for b in self.births.drain(..) {
            crate::tick()?;
            let mut p = b.origin.map_or(b.pos, |i| self.points[i].pos);
            let mut v = b.velocity;
            let dt = 1. / 120.;
            let damping = (-b.drag * dt).exp();
            let mut tick = 0;
            let first = start.max((b.time * fps).ceil() as usize);
            let last = end.min(((b.time + b.life) * fps).floor() as usize);
            for f in first..=last {
                let age = (f as f64 / fps - b.time).max(0.);
                let target = (age * 120.).floor() as usize;
                while tick < target {
                    v = (v + V::Y * (b.gravity * dt)) * damping;
                    p = p + v * dt;
                    tick += 1;
                }
                self.frames[f - start].push(Particle {
                    pos: if let Some(index) = b.origin
                        && matches!(self.emitters[b.emitter].kind, Kind::Bolt(_))
                    {
                        self.points[index + f - first].pos
                    } else {
                        p + v * (age - tick as f64 * dt)
                    },
                    seed: b.seed,
                    vel: v,
                    u: (age / b.life).min(1.),
                    emitter: b.emitter,
                });
            }
        }
        Ok(())
    }
    pub fn draw(&self, i: usize, t: f64, right: V, up: V, mut quad: impl FnMut([V; 4], Sprite)) {
        for tr in &self.trails {
            let sample = |k: usize| &self.points[tr.first + k * 2];
            // Binary-search the shared history instead of copying it into each snapshot.
            let mut lo = 0;
            let mut hi = tr.count;
            while lo < hi {
                let m = (lo + hi) / 2;
                if sample(m).t < t - tr.history {
                    lo = m + 1
                } else {
                    hi = m
                }
            }
            for k in lo + 1..tr.count {
                let b = tr.first + 2 * k;
                if self.points[b].t > t + 1e-10 {
                    break;
                }
                let opacity = |s: f64| tr.paint.opacity * (1. - (t - s) / tr.history).clamp(0., 1.);
                quad(
                    ribbon(&self.points, b),
                    Sprite {
                        paint: tr.paint,
                        alpha: [opacity(sample(k - 1).t), opacity(sample(k).t)],
                        profile: Profile::Ribbon,
                        texture: tr.paint.texture.map(|id| &self.textures[id]),
                        longitudinal: [sample(k - 1).t, sample(k).t]
                            .map(|s| (1. - (t - s) / tr.history).clamp(0., 1.)),
                        age: 0.,
                        seed: 0,
                    },
                );
            }
        }
        for p in self.frames.get(i).into_iter().flatten() {
            let e = &self.emitters[p.emitter];
            let r = e.size[0] + (e.size[1] - e.size[0]) * p.u;
            let c = e.paint.colors[0].lerp(e.paint.colors[1], p.u);
            let paint = Paint {
                add: matches!(e.kind, Kind::Bolt(_)) || e.paint.add,
                colors: [c; 2],
                ..e.paint
            };
            let sprite = Sprite {
                paint,
                alpha: [paint.opacity * (1. - p.u); 2],
                longitudinal: [0., 1.],
                age: p.u,
                seed: p.seed,
                texture: paint.texture.map(|id| &self.textures[id]),
                profile: Profile::Disc,
            };
            let (x, y, profile) = match e.kind {
                Kind::Bolt(bolt) => {
                    let end = bolt
                        .target
                        .map_or_else(|| p.pos + V::from(bolt.direction), V::from);
                    bolt.paths(p.pos, end, t, p.seed, |path, weight| {
                        let front = right.cross(up);
                        let side = |k: usize| {
                            let tangent = (path[(k + 1).min(path.len() - 1)]
                                - path[k.saturating_sub(1)])
                            .unit();
                            let side = front.cross(tangent).unit();
                            (if side.len() > 0.5 { side } else { right })
                                * (r * weight
                                    * (1. - 0.65 * k as f64 / (path.len() - 1) as f64)
                                    * if paint.edge.is_some() { 1.8 } else { 1. })
                        };
                        let mut prev = side(0);
                        for k in 1..path.len() {
                            let next = side(k);
                            quad(
                                [
                                    path[k - 1] - prev,
                                    path[k] - next,
                                    path[k] + next,
                                    path[k - 1] + prev,
                                ],
                                Sprite {
                                    profile: Profile::Beam,
                                    longitudinal: [
                                        (k - 1) as f64 / (path.len() - 1) as f64,
                                        k as f64 / (path.len() - 1) as f64,
                                    ],
                                    ..sprite
                                },
                            );
                            prev = next;
                        }
                    });
                    continue;
                }
                Kind::Decal { rotation, spin } => {
                    let (x, y) =
                        decal_axes(e.normal.unwrap_or(V::Y), rotation + spin * p.u * e.life);
                    (x * r, y * r, Profile::Decal)
                }
                Kind::Ring => {
                    let (x, y) = e.normal.map_or((right, up), |n| {
                        let x = n.perp();
                        (x, n.cross(x))
                    });
                    (x * r, y * r, Profile::Ring)
                }
                Kind::Rain | Kind::Sparks => {
                    let v = right * p.vel.dot(right) + up * p.vel.dot(up);
                    let axis = if v.len() > 1e-9 { v.unit() } else { up };
                    let width = r * 0.45;
                    let length = width + v.len() * 0.035;
                    (
                        right.cross(up).cross(axis) * width,
                        axis * length,
                        Profile::Streak(width / length.max(1e-9)),
                    )
                }
                _ => (right * r, up * r, Profile::Disc),
            };
            quad(
                [p.pos - x - y, p.pos + x - y, p.pos + x + y, p.pos - x + y],
                Sprite { profile, ..sprite },
            );
        }
    }
}
impl Bolt {
    fn paths(self, start: V, end: V, t: f64, seed: u32, mut draw: impl FnMut(&[V], f64)) {
        let axis = (end - start).unit();
        if axis.len() < 0.5 {
            return;
        }
        let step = (t * self.flicker).floor() as u32;
        let mut rng = seed ^ step.wrapping_mul(0x9e3779b9);
        if self.jitter == 0. && self.branches == 0 {
            draw(&[start, end], 1.);
            return;
        }
        let trunk = displace::<17>(start, end, self.jitter, &mut rng);
        draw(&trunk, 1.);
        let side = axis.perp();
        for i in 0..self.branches {
            let k = 1 + ((i as f64 + random(&mut rng)) * 14. / self.branches as f64) as usize;
            let angle = random(&mut rng) * std::f64::consts::TAU;
            let length = (end - start).len() * (0.12 + 0.18 * random(&mut rng));
            let tip = trunk[k]
                + (axis * 0.6 + side * angle.cos() + axis.cross(side) * angle.sin()) * length;
            draw(
                &displace::<9>(trunk[k], tip, self.jitter * 0.45, &mut rng),
                0.45,
            );
        }
    }
}
// N is 2^n + 1 so every midpoint has two existing neighbours.
fn displace<const N: usize>(start: V, end: V, mut amplitude: f64, rng: &mut u32) -> [V; N] {
    let mut points = [start; N];
    points[N - 1] = end;
    let mut stride = N - 1;
    while stride > 1 {
        for i in (0..N - 1).step_by(stride) {
            let (a, b) = (points[i], points[i + stride]);
            let axis = (b - a).unit();
            let side = axis.perp();
            points[i + stride / 2] = a.lerp(b, 0.5)
                + (side * (2. * random(rng) - 1.) + axis.cross(side) * (2. * random(rng) - 1.))
                    * amplitude;
        }
        stride /= 2;
        amplitude *= 0.56;
    }
    points
}

fn decal_axes(n: V, angle: f64) -> (V, V) {
    let guide = if n.0.abs() < 0.9 { V(1., 0., 0.) } else { V::Y };
    let x = (guide - n * guide.dot(n)).unit();
    let y = n.cross(x);
    let (sin, cos) = angle.sin_cos();
    (x * cos + y * sin, y * cos - x * sin)
}
fn ribbon(points: &[Request], b: usize) -> [V; 4] {
    [
        points[b - 2].pos,
        points[b].pos,
        points[b + 1].pos,
        points[b - 1].pos,
    ]
}
#[derive(Clone, Copy, PartialEq)]
enum Profile {
    Ribbon,
    Ring,
    Disc,
    Streak(f64),
    Beam,
    Decal,
}
#[derive(Clone, Copy)]
pub struct Sprite<'a> {
    paint: Paint,
    alpha: [f64; 2],
    profile: Profile,
    longitudinal: [f64; 2],
    age: f64,
    seed: u32,
    texture: Option<&'a Texture>,
}
impl Sprite<'_> {
    pub fn coplanar(self) -> bool {
        self.profile == Profile::Decal
    }
    // Source color, source weight and destination transmission (including the alpha rim).
    pub fn shade(self, local_u: f64, v: f64) -> (V, f64, f64) {
        let opacity = self.alpha[0] + (self.alpha[1] - self.alpha[0]) * local_u;
        let u = self.longitudinal[0] + (self.longitudinal[1] - self.longitudinal[0]) * local_u;
        let x = 2. * u - 1.;
        let y = 2. * v - 1.;
        let radius = x.hypot(y);
        let mut field = match self.profile {
            Profile::Ribbon | Profile::Beam => 1. - y.abs(),
            Profile::Disc => 1. - radius,
            Profile::Ring => 1. - (radius - 0.87).abs() / 0.13,
            Profile::Streak(r) => 1. - x.hypot(((y.abs() - 1. + r) / r.max(1e-9)).max(0.)),
            Profile::Decal if self.texture.is_some() => 1. - x.abs().max(y.abs()),
            Profile::Decal => 1. - radius,
        };
        let noise = self.paint.noise;
        let mut core = self.paint.colors[0].lerp(self.paint.colors[1], v);
        let mut mask = 1.;
        if let Some(texture) = self.texture {
            let [r, g, b, a] = texture.sprite_sample(u, 1. - v);
            core = V(core.0 * r, core.1 * g, core.2 * b);
            mask = a;
        }
        let mut coverage = match self.profile {
            Profile::Ribbon => 1.,
            Profile::Decal if self.texture.is_some() => 1.,
            Profile::Decal => (field * 16.).clamp(0., 1.),
            _ => field.max(0.),
        };
        if noise > 0. {
            let seed = (self.seed % 65521) as f64 + 0.37;
            let n = fbm(V(u * 7., v * 7., seed));
            if self.profile == Profile::Ribbon {
                // Continuous history coordinates keep bristles aligned across adjacent ribbon quads.
                let fibers = fbm(V(u * 1.8, v * 25. + 0.8 * n, seed));
                field = (field + noise * (n - 0.6) * 0.38)
                    .min(1. - noise * (1.75 - 1.8 * fibers + (1. - u) * 0.45));
            } else {
                field += noise * ((n - 0.55) * 0.85 - self.age * 0.38);
                if self.profile == Profile::Decal && self.texture.is_none() {
                    let direction = V(x, y, 0.) * (1. / radius.max(0.001));
                    field = 1.
                        - radius
                        - noise
                            * (0.42 - 0.65 * (fbm(direction * 3. + V(0., 0., seed)) - 0.5)
                                + self.age * 0.18);
                    // Isolated noise peaks form droplets only in the narrow band outside the stain.
                    let droplets = (fbm(V(x * 13., y * 13., seed)) - 0.67) * 2.;
                    field = field.max(droplets.min(1. - radius).min(radius - (1. - noise * 0.46)));
                }
            }
            coverage = if matches!(self.profile, Profile::Ribbon | Profile::Decal) {
                (field * 18.).clamp(0., 1.)
            } else {
                field.clamp(0., 1.)
            };
        }
        let mut rim = 0.;
        if self.paint.edge.is_some() {
            // The rim follows both the procedural boundary and the texture's bilinear mask.
            let mut boundary = field.min(mask);
            if let Some(texture) = self.texture
                && mask > 0.
            {
                // Catch sharp internal PNG cutouts even when the central texel is fully opaque.
                for (du, dv) in [(-0.025, 0.), (0.025, 0.), (0., -0.025), (0., 0.025)] {
                    boundary = boundary.min(0.06 + texture.sprite_sample(u + du, 1. - v + dv)[3]);
                }
            }
            let width = if self.profile == Profile::Beam {
                0.48
            } else {
                0.15
            };
            rim = (boundary * 24.).clamp(0., 1.)
                * ((width - boundary) * 20. + 1.).clamp(0., 1.)
                * opacity;
            coverage *= ((boundary - width) * 20.).clamp(0., 1.);
        }
        let alpha = coverage * mask * opacity;
        let keep = if self.paint.add { 1. } else { 1. - alpha };
        if rim > 0. {
            (
                core * alpha + self.paint.edge.unwrap_or_default() * (rim * keep),
                1.,
                (1. - rim) * keep,
            )
        } else {
            (core, alpha, keep)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hitstop_warp() -> R<()> {
        let c = Clock::new(&parse(br#"[{"t":1,"duration_s":0.5}]"#)?)?;
        assert_eq!(
            [c.at(1.), c.at(1.25), c.at(1.5), c.at(2.)],
            [1., 1., 1., 1.5]
        );
        Ok(())
    }
    #[test]
    fn seeded_sparks() {
        let run = |mut s| velocity(&mut s, V::Y, 0.8, 2.).a();
        assert_eq!(run(0), run(0));
        assert_ne!(run(0), run(1));
    }
    #[test]
    fn ribbon_noise_varies_across_width_and_age() -> R<()> {
        let paint = Paint::new(&parse(br#"{"noise":0.9}"#)?, [V::Y; 2], 1., false, None)?;
        let sprite = Sprite {
            paint,
            alpha: [1.; 2],
            profile: Profile::Ribbon,
            longitudinal: [0., 1.],
            age: 0.,
            seed: 0,
            texture: None,
        };
        let line = |u| {
            (0..128)
                .map(|i| sprite.shade(u, (i as f64 + 0.5) / 128.).1)
                .collect::<Vec<_>>()
        };
        let older = line(0.2);
        let newer = line(0.8);
        assert!(older.iter().any(|&v| v < 0.05) && older.iter().any(|&v| v > 0.95));
        assert_eq!(older, line(0.2));
        assert!(older.iter().sum::<f64>() < newer.iter().sum());
        Ok(())
    }
    #[test]
    fn bolt_anchors_forks_and_flicker() {
        let beam = Bolt {
            target: None,
            direction: [0., -3., 0.],
            branches: 0,
            jitter: 0.,
            flicker: 24.,
        };
        let points = |bolt: Bolt, t| {
            let mut paths = vec![];
            bolt.paths(V::default(), V::Y, t, 17, |p, _| {
                paths.push(p.iter().map(|v| v.a()).collect::<Vec<_>>())
            });
            paths
        };
        assert_eq!(points(beam, 1.), vec![vec![[0.; 3], V::Y.a()]]);
        let bolt = Bolt {
            jitter: 0.2,
            branches: 3,
            ..beam
        };
        let paths = points(bolt, 0.);
        assert_eq!(paths.len(), 4);
        assert!(paths[0].iter().any(|p| p[0].abs() > 0.01));
        for branch in &paths[1..] {
            assert!(paths[0].contains(&branch[0]));
        }
        assert_eq!(paths, points(bolt, 0.04));
        assert_ne!(paths, points(bolt, 1. / 24.));
        assert_eq!(
            paths,
            points(
                Bolt {
                    flicker: 0.,
                    ..bolt
                },
                4.
            )
        );
    }
    #[test]
    fn decal_rotates_in_its_plane() {
        let normal = V(1., 2., 3.).unit();
        let (x, y) = decal_axes(normal, 0.);
        let (turned, other) = decal_axes(normal, std::f64::consts::FRAC_PI_2);
        for corner in [x + y, x - y, -x - y, y - x] {
            assert!(corner.dot(normal).abs() < 1e-12)
        }
        assert!((turned - y).len() < 1e-12 && (other + x).len() < 1e-12);
        assert!((turned.cross(other) - normal).len() < 1e-12);
    }
    #[test]
    fn ribbon_winding() {
        let points = [(0., 0.), (0., 1.), (1., 0.), (1., 1.)].map(|(x, y)| Request {
            pos: V(x, y, 0.),
            offset: V::default(),
            bone: None,
            actor: 0,
            t: x,
        });
        let [a, b, c, d] = ribbon(&points, 2);
        assert_eq!((b - a).cross(c - a).2, 1.);
        assert_eq!((c - a).cross(d - a).2, 1.);
    }
}
