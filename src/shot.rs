use crate::{
    Output, R, fail,
    film::Film,
    image::Image,
    json::*,
    material::{Materials, Surface},
    math::*,
    model::Model,
    render_types::{Environment, LIGHT_FIELDS, Lights, LocalLights, Style},
    shadow::{LocalShadow, Shadow},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

struct Actor {
    model: Arc<Model>,
    timeline: crate::shot_beats::Timeline,
    physics: crate::physics::Physics,
    snapshots: Vec<crate::physics::State>,
    paint: Option<Materials>,
    skeleton: Vec<(usize, Option<usize>)>,
}
#[derive(Clone, Copy)]
struct View {
    target: V,
    shake: V,
    fov: f64,
    lights: Option<Lights>,
    eye: V,
    right: V,
    up: V,
    back: V,
    focal: f64,
    w: usize,
    h: usize,
    range: [f64; 2],
    focus: f64,
    ortho: bool,
}
impl View {
    fn space(self, p: V) -> V {
        let d = p - self.eye;
        V(d.dot(self.right), d.dot(self.up), -d.dot(self.back))
    }
    fn project(self, v: V) -> V {
        if self.ortho {
            return V(
                self.w as f64 * 0.5 + v.0 * self.focal,
                self.h as f64 * 0.5 - v.1 * self.focal,
                v.2,
            );
        }
        V(
            self.w as f64 * 0.5 + v.0 * self.focal / v.2,
            self.h as f64 * 0.5 - v.1 * self.focal / v.2,
            1. / v.2,
        )
    }
    fn world_normal(self, n: V) -> V {
        self.right * n.0 + self.up * n.1 + self.back * n.2
    }
    fn key(self) -> V {
        self.lights.map_or_else(
            || self.world_normal(V(-0.5, 0.75, 0.45)).unit(),
            |l| l.dir[0],
        )
    }
    fn normal(self, n: V) -> V {
        V(n.dot(self.right), n.dot(self.up), n.dot(self.back))
    }
    fn shadow_region(self) -> [V; 8] {
        let far = (2. * self.focus).min(self.range[1]).max(NEAR);
        std::array::from_fn(|i| {
            let d = if i & 4 == 0 { NEAR } else { far };
            let scale = if self.ortho { 1. } else { d } / (2. * self.focal);
            let x = if i & 1 == 0 { -1. } else { 1. };
            let y = if i & 2 == 0 { -1. } else { 1. };
            self.eye - self.back * d
                + self.right * (x * self.w as f64 * scale)
                + self.up * (y * self.h as f64 * scale)
        })
    }
}
fn camera(j: &J, frame: usize, center: V, radius: f64, follow: V, w: usize, h: usize) -> R<View> {
    let keys = j["camera_keys"].list()?;
    let cam = &j["camera"];
    let mut target = center;
    let mut eye = center + V(0., 0., radius * 3.5 * (h as f64 / w as f64).max(1.));
    let mut fov = j["fov_deg"].opt_f(38.)?;
    let mut up = V::Y;
    let default_distance = (eye - center).len();
    let point = |key: &J, base: V| -> R<V> {
        Ok(if key["target"] == J::Null {
            base
        } else {
            key["target"].numbers::<3>()?.into()
        })
    };
    let position = |key: &J, target: V| -> R<V> {
        if key["pos"] != J::Null {
            return Ok(key["pos"].numbers::<3>()?.into());
        }
        let yaw = key["yaw_deg"]
            .opt_f(cam["yaw_deg"].opt_f(0.)?)?
            .to_radians();
        let pitch = key["pitch_deg"]
            .opt_f(cam["pitch_deg"].opt_f(0.)?)?
            .to_radians();
        let distance = key["distance"].opt_f(cam["distance"].opt_f(default_distance)?)?;
        if distance <= 0. {
            return fail("camera distance must be positive");
        }
        Ok(target
            + V(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            ) * distance)
    };
    let mut projection = cam["projection"].s().unwrap_or("perspective");
    let mut scale = cam["ortho_scale"].opt_f(radius * 2.5)?;
    if *cam != J::Null {
        target = point(cam, target)?;
        eye = position(cam, target)?;
        fov = cam["fov_deg"].opt_f(fov)?;
        if cam["up"] != J::Null {
            up = cam["up"].numbers::<3>()?.into()
        }
    }
    if !keys.is_empty() {
        let next = keys.partition_point(|k| k["frame"].u().unwrap() <= frame);
        let a = &keys[next.saturating_sub(1)];
        let b = &keys[next.min(keys.len() - 1)];
        let (l, r) = (a["frame"].u()?, b["frame"].u()?);
        let u = if r > l {
            crate::timeline::ease(&a["curve"], frame.saturating_sub(l) as f64 / (r - l) as f64)?
        } else {
            0.
        };
        let key_eye = |key: &J, t: V| -> R<V> {
            if ["pos", "yaw_deg", "pitch_deg", "distance"]
                .iter()
                .all(|k| key[*k] == J::Null)
            {
                Ok(eye + (t - target))
            } else {
                position(key, t)
            }
        };
        let ta = point(a, target)?;
        let tb = point(b, target)?;
        eye = key_eye(a, ta)?.lerp(key_eye(b, tb)?, u);
        target = ta.lerp(tb, u);
        let sa = a["ortho_scale"].opt_f(scale)?;
        let sb = b["ortho_scale"].opt_f(scale)?;
        if sa <= 0. || sb <= 0. {
            return fail("ortho_scale must be positive");
        }
        scale = sa + (sb - sa) * u;
        projection = a["projection"].s().unwrap_or(projection);
        let f = a["fov_deg"].opt_f(fov)?;
        fov = f + (b["fov_deg"].opt_f(fov)? - f) * u;
    }
    if scale <= 0. || !matches!(projection, "perspective" | "ortho") {
        return fail("invalid camera projection or ortho_scale");
    }
    eye = eye + follow;
    target = target + follow;
    let stable_eye = eye;
    let shake = &j["shake"];
    if *shake != J::Null {
        let t = frame as f64 - shake["frame"].u()? as f64;
        let len = shake["duration_f"].u()? as f64;
        if t >= 0. && t < len {
            eye = eye
                + V((t * 2.31 + 1.).sin(), (t * 3.7).cos(), 0.)
                    * (shake["amplitude"].f()? * (1. - t / len))
        }
    }
    let back = (eye - target).unit();
    let right = up.cross(back).unit();
    if right.len() < 0.99 || !(1.0..179.0).contains(&fov) {
        return fail("degenerate camera or invalid vertical FOV");
    }
    let distance = (eye - target).len();
    Ok(View {
        target,
        shake: eye - stable_eye,
        fov,
        lights: None,
        eye,
        right,
        up: back.cross(right),
        back,
        focal: if projection == "ortho" {
            h as f64 / scale
        } else {
            0.5 * h as f64 / (0.5 * fov.to_radians()).tan()
        },
        w,
        h,
        focus: distance,
        ortho: projection == "ortho",
        range: [
            (distance - radius * 1.5).max(0.001),
            distance + radius * 1.5,
        ],
    })
}
#[derive(Clone, Copy)]
struct Vertex {
    p: V,
    bary: V,
}
const NEAR: f64 = 0.001;
struct Frame {
    images: Vec<(String, Image)>,
    hdr: Vec<[f32; 3]>,
    has_emitter: bool,
    emission: Vec<[f32; 3]>,
    local: Vec<crate::render_types::LocalLight>,
    local_shadows: Vec<Option<LocalShadow>>,
    environment: Option<crate::render_types::Environment>,
    z: Vec<f32>,
    normals: Vec<[i8; 3]>,
    ssr_surf: Vec<[u8; 2]>,
    albedo: Vec<[u8; 3]>,
}
impl Frame {
    fn new(names: &[String], w: usize, h: usize, film: &Film) -> Self {
        let hdr = if film.pbr && names.iter().any(|n| n == "rgb") {
            film.hdr_backdrop(w, h)
        } else {
            Vec::new()
        };
        let need_n = film.ao || ((film.ssr.is_some() || film.ssgi.is_some()) && !hdr.is_empty());
        let ssr_surf = if film.ssr.is_some() && !hdr.is_empty() {
            vec![[255, 0]; w * h]
        } else {
            Vec::new()
        };
        let albedo = if film.ssgi.is_some() && !hdr.is_empty() {
            vec![[0; 3]; w * h]
        } else {
            Vec::new()
        };
        Self {
            images: names
                .iter()
                .map(|n| {
                    let channels = match n.as_str() {
                        "rgb" if film.pbr => 0,
                        "alpha" | "depth" => 1,
                        _ => 3,
                    };
                    let mut i = Image {
                        w,
                        h,
                        rgb: vec![0; w * h * channels],
                    };
                    if n == "rgb" && !film.pbr {
                        film.backdrop(&mut i);
                    }
                    (n.clone(), i)
                })
                .collect(),
            ssr_surf,
            albedo,
            hdr,
            has_emitter: false,
            emission: Vec::new(),
            local: Vec::new(),
            local_shadows: Vec::new(),
            environment: None,
            normals: if need_n { vec![[0; 3]; w * h] } else { vec![] },
            z: vec![0.; w * h],
        }
    }
    fn effect_quad(&mut self, points: [V; 4], sprite: crate::vfx::Sprite, view: View) {
        let uv = [V(0., 0., 0.), V(1., 0., 0.), V(1., 1., 0.), V(0., 1., 0.)];
        let corners = points.map(|p| view.space(p));
        let mut clipped = [(V::default(), V::default()); 6];
        let mut n = 0;
        for i in 0..4 {
            let k = (i + 3) % 4;
            if (corners[i].2 < NEAR) != (corners[k].2 < NEAR) {
                let f = (NEAR - corners[k].2) / (corners[i].2 - corners[k].2);
                clipped[n] = (corners[k].lerp(corners[i], f), uv[k].lerp(uv[i], f));
                n += 1;
            }
            if corners[i].2 >= NEAR {
                clipped[n] = (corners[i], uv[i]);
                n += 1
            }
        }
        let Some((_, rgb)) = self.images.iter_mut().find(|(name, _)| name == "rgb") else {
            return;
        };
        for j in 1..n.saturating_sub(1) {
            let tri = [clipped[0], clipped[j], clipped[j + 1]];
            let [a, b, c] = tri.map(|(p, _)| view.project(p));
            let edge = |p: V, q: V| p.0 * q.1 - p.1 * q.0;
            let area = edge(b - a, c - a);
            if area.abs() < 1e-10 {
                continue;
            }
            let edges = [(b, c), (c, a), (a, b)]
                .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area));
            for y in a.1.min(b.1).min(c.1).floor().max(0.) as usize
                ..a.1.max(b.1).max(c.1).ceil().min(view.h as f64) as usize
            {
                for x in a.0.min(b.0).min(c.0).floor().max(0.) as usize
                    ..a.0.max(b.0).max(c.0).ceil().min(view.w as f64) as usize
                {
                    let p = V(x as f64 + 0.5, y as f64 + 0.5, 0.);
                    let weights = [
                        edge(b - p, c - p) / area,
                        edge(c - p, a - p) / area,
                        edge(a - p, b - p) / area,
                    ];
                    if weights
                        .iter()
                        .zip(edges)
                        .any(|(&w, inclusive)| w < 0. || w == 0. && !inclusive)
                    {
                        continue;
                    }
                    let depth = [a.2, b.2, c.2];
                    let d = (0..3).map(|k| depth[k] * weights[k]).sum::<f64>();
                    let iz = if view.ortho { 1. / d } else { d };
                    let idx = y * view.w + x;
                    let opaque = self.z[idx].abs();
                    if (iz as f32) < opaque || iz as f32 == opaque && !sprite.coplanar() {
                        continue;
                    }
                    let uv = (0..3).fold(V::default(), |acc, k| {
                        acc + tri[k].1 * (weights[k] * if view.ortho { 1. } else { depth[k] / d })
                    });
                    let (color, alpha, dst) = sprite.shade(uv.0, uv.1);
                    if alpha <= 0. {
                        continue;
                    }
                    for (k, src) in color.a().into_iter().enumerate() {
                        if let Some(pixel) = self.hdr.get_mut(idx) {
                            pixel[k] = (f64::from(pixel[k]) * dst + src * alpha) as f32
                        } else {
                            let channel = &mut rgb.rgb[3 * idx + k];
                            *channel = (f64::from(*channel) * dst + 255. * src * alpha)
                                .round()
                                .clamp(0., 255.) as u8;
                        }
                    }
                }
            }
        }
    }
    fn prepare_environment(&mut self, view: View, style: Style, film: &Film) {
        if !self.hdr.is_empty() {
            let rig = view
                .lights
                .unwrap_or_else(|| Lights::preset(style, film.exposure, view.basis(), true));
            self.environment = Some(Environment::new(rig, film.environment_colors()));
        }
    }
    fn mesh(
        &mut self,
        mesh: &crate::model::Mesh,
        triangles: &[[usize; 3]],
        paint: Option<&Materials>,
        verts: &[V],
        ns: &[V],
        view: View,
        style: Style,
        node_offset: usize,
        winding: f64,
        mid: usize,
        ground: f64,
        radius: f64,
        film: &Film,
        shadow: Option<&Shadow>,
    ) {
        let camera: Vec<_> = verts.iter().map(|&p| view.space(p)).collect();
        let emitter =
            film.occludes() && !self.hdr.is_empty() && paint.is_some_and(|m| m.emits(mid));
        let replay = !self.emission.is_empty();
        let blend = paint.is_some_and(|m| m.is_blend(mid));
        let key = view.key();
        let id = (1 + node_offset + mesh.node).wrapping_mul(0x9e3779);
        let mask = [0, 8, 16].map(|s| (id >> s) as u8);
        for (k, &tri) in triangles.iter().enumerate() {
            if triangles.len() > 1 && k % 256 == 0 && crate::tick().is_err() {
                return;
            }
            let [a, b, c] = tri.map(|i| camera[i]);
            if [a, b, c].iter().all(|p| p.2 < NEAR) {
                continue;
            }
            let face = view
                .normal((verts[tri[1]] - verts[tri[0]]).cross(verts[tri[2]] - verts[tri[0]]))
                .unit()
                * winding;
            let basis = paint.and_then(|m| m.basis(mid, tri, tri.map(|i| verts[i])));
            let input = [
                Vertex {
                    p: a,
                    bary: V(1., 0., 0.),
                },
                Vertex { p: b, bary: V::Y },
                Vertex {
                    p: c,
                    bary: V(0., 0., 1.),
                },
            ];
            let mut poly = [input[0]; 4];
            let mut n: usize = 0;
            for i in 0..3 {
                let l = input[(i + 2) % 3];
                let r = input[i];
                if (l.p.2 < NEAR) != (r.p.2 < NEAR) {
                    let t = (NEAR - l.p.2) / (r.p.2 - l.p.2);
                    poly[n] = Vertex {
                        p: l.p.lerp(r.p, t),
                        bary: l.bary.lerp(r.bary, t),
                    };
                    n += 1
                }
                if r.p.2 >= NEAR {
                    poly[n] = r;
                    n += 1
                }
            }
            for t in 1..n.saturating_sub(1) {
                let clip = [poly[0], poly[t], poly[t + 1]];
                let [a, b, c] = clip.map(|v| view.project(v.p));
                let edge = |u: V, v: V| u.0 * v.1 - u.1 * v.0;
                let area = edge(b - a, c - a);
                if area.abs() < 1e-10 || (!mesh.double_sided && area * winding >= 0.) {
                    continue;
                }
                let edges = if blend {
                    [(b, c), (c, a), (a, b)]
                        .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area))
                } else {
                    [true; 3]
                };
                let (xmin, xmax) = (
                    a.0.min(b.0).min(c.0).floor().max(0.) as usize,
                    a.0.max(b.0).max(c.0).ceil().min(view.w as f64) as usize,
                );
                let (ymin, ymax) = (
                    a.1.min(b.1).min(c.1).floor().max(0.) as usize,
                    a.1.max(b.1).max(c.1).ceil().min(view.h as f64) as usize,
                );
                for y in ymin..ymax {
                    for x in xmin..xmax {
                        let d = V(x as f64 + 0.5 - a.0, y as f64 + 0.5 - a.1, 0.);
                        let v = edge(d, c - a) / area;
                        let q = edge(b - a, d) / area;
                        let u = 1. - v - q;
                        if u < 0. || v < 0. || q < 0. {
                            continue;
                        }
                        if blend
                            && ((u == 0. && !edges[0])
                                || (v == 0. && !edges[1])
                                || (q == 0. && !edges[2]))
                        {
                            continue;
                        }
                        let depth = u * a.2 + v * b.2 + q * c.2;
                        let iz = if view.ortho { 1. / depth } else { depth };
                        let i = y * view.w + x;
                        // Negative depth marks the visible samples that contribute emission.
                        let depth = iz as f32;
                        let visible = if replay {
                            self.z[i] == -depth
                        } else {
                            depth > self.z[i].abs()
                        };
                        if !visible {
                            continue;
                        }
                        let bar = if view.ortho {
                            clip[0].bary * u + clip[1].bary * v + clip[2].bary * q
                        } else {
                            (clip[0].bary * (u * a.2)
                                + clip[1].bary * (v * b.2)
                                + clip[2].bary * (q * c.2))
                                * (1. / iz)
                        };
                        if replay {
                            let m = paint.unwrap();
                            if m.opaque(mid, tri, bar.1, bar.2) {
                                let j = (y / film.ss) * (view.w / film.ss) + x / film.ss;
                                for (dst, c) in self.emission[j]
                                    .iter_mut()
                                    .zip(m.emission(mid, tri, bar.1, bar.2))
                                {
                                    *dst += (c / (film.ss * film.ss) as f64) as f32;
                                }
                                self.z[i] = depth;
                            }
                            continue;
                        }
                        let alpha = if blend {
                            paint.unwrap().surface_alpha(mid, tri, bar.1, bar.2)
                        } else {
                            1.
                        };
                        if alpha == 0. {
                            continue;
                        }
                        let mut normal = if style.shading == "flat" {
                            face
                        } else {
                            (ns[tri[0]] * bar.0 + ns[tri[1]] * bar.1 + ns[tri[2]] * bar.2).unit()
                        };
                        let lit = if normal.2 < 0. { -normal } else { normal };
                        let mut ssr_sample = [255_u8, 0_u8];
                        let mut albedo_sample = [0_u8; 3];
                        let rgb = if film.pbr {
                            let mut surface = if let Some(m) = paint {
                                let Some(s) = m.surface(mid, tri, bar.1, bar.2) else {
                                    continue;
                                };
                                s
                            } else {
                                Surface::clay()
                            };
                            let p = verts[tri[0]] * bar.0
                                + verts[tri[1]] * bar.1
                                + verts[tri[2]] * bar.2;
                            let mut wn = view.world_normal(normal);
                            if let Some((t, b)) = basis {
                                let t = (t - wn * wn.dot(t)).unit();
                                let bt = wn.cross(t);
                                wn = (t * surface.n.0
                                    + bt * (bt.dot(b).signum() * surface.n.1)
                                    + wn * surface.n.2)
                                    .unit();
                                normal = view.normal(wn)
                            }
                            let eye = if view.ortho {
                                view.back
                            } else {
                                (view.eye - p).unit()
                            };
                            if wn.dot(eye) < 0. {
                                wn = -wn
                            }
                            if paint.is_some_and(|m| m.procedural(mid, p, &mut surface, &mut wn)) {
                                normal = view.normal(wn);
                            }
                            if let Some(env) = &self.environment {
                                let shaded = surface.shade(
                                    p,
                                    wn,
                                    eye,
                                    key,
                                    shadow.map_or(1., |s| s.visibility(p, wn)),
                                    style,
                                    view.lights,
                                    &self.local,
                                    &self.local_shadows,
                                    env,
                                );
                                if blend {
                                    let a = alpha as f32;
                                    for c in 0..3 {
                                        self.hdr[i][c] = shaded[c] * a + self.hdr[i][c] * (1. - a);
                                    }
                                } else {
                                    self.hdr[i] = shaded;
                                }
                            }
                            let avg_base =
                                (surface.base[0] + surface.base[1] + surface.base[2]) / 3.0;
                            let f0 = surface.dielectric
                                + (avg_base - surface.dielectric) * surface.metal;
                            ssr_sample = [
                                (surface.rough.clamp(0., 1.) * 255.).round() as u8,
                                (f0.clamp(0., 1.) * 255.).round() as u8,
                            ];
                            albedo_sample =
                                surface.base.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
                            [0; 3]
                        } else if let Some(lights) = view.lights {
                            let wn = view.world_normal(lit);
                            let visibility = shadow.map_or(1., |s| {
                                s.visibility(
                                    verts[tri[0]] * bar.0
                                        + verts[tri[1]] * bar.1
                                        + verts[tri[2]] * bar.2,
                                    wn,
                                )
                            });
                            let shade = lights
                                .irradiance(
                                    wn,
                                    visibility,
                                    style.shading == "toon" || style.lighting == "toon",
                                )
                                .a();
                            let color = if let Some(m) = paint {
                                let Some(c) = m.pixel(mid, tri, bar.1, bar.2, 1.) else {
                                    continue;
                                };
                                c
                            } else {
                                [223, 211, 185]
                            };
                            std::array::from_fn(|i| {
                                (color[i] as f64 * shade[i] * lights.exposure).round() as u8
                            })
                        } else {
                            let mut shade = style.light(lit);
                            if let Some(s) = shadow {
                                let p = verts[tri[0]] * bar.0
                                    + verts[tri[1]] * bar.1
                                    + verts[tri[2]] * bar.2;
                                shade *= 0.3 + 0.7 * s.visibility(p, view.world_normal(lit))
                            }
                            if style.lighting != "legacy" {
                                let h = verts[tri[0]].1 * bar.0
                                    + verts[tri[1]].1 * bar.1
                                    + verts[tri[2]].1 * bar.2
                                    - ground;
                                shade *= 1. - 0.22 * (1. - h / (0.12 * radius)).clamp(0., 1.)
                            }
                            if let Some(m) = paint {
                                let Some(c) = m.pixel(mid, tri, bar.1, bar.2, shade.sqrt()) else {
                                    continue;
                                };
                                m.lit(mid, c, lit.2)
                            } else {
                                [223., 211., 185.].map(|c| (c * shade) as u8)
                            }
                        };
                        if !blend && !self.normals.is_empty() {
                            let n = if normal.2 < 0. { -normal } else { normal };
                            self.normals[i] = n.a().map(|v| (127. * v).round() as i8)
                        }
                        if !blend && !self.ssr_surf.is_empty() {
                            self.ssr_surf[i] = ssr_sample;
                        }
                        if !blend && !self.albedo.is_empty() {
                            self.albedo[i] = albedo_sample;
                        }
                        if !blend {
                            self.z[i] = if emitter {
                                self.has_emitter = true;
                                -depth
                            } else {
                                depth
                            };
                        }
                        for (name, img) in &mut self.images {
                            if blend {
                                match name.as_str() {
                                    "rgb" if film.pbr => continue,
                                    "rgb" => {
                                        crate::material::over(
                                            &mut img.rgb[i * 3..i * 3 + 3],
                                            rgb,
                                            alpha,
                                        );
                                        continue;
                                    }
                                    "alpha" => {
                                        let bg = img.rgb[i] as f64;
                                        img.rgb[i] = (bg + (255. - bg) * alpha).round() as u8;
                                        continue;
                                    }
                                    _ if alpha < 0.5 => continue,
                                    _ => {}
                                }
                            }
                            let color = match name.as_str() {
                                "rgb" if film.pbr => continue,
                                "rgb" => rgb,
                                "alpha" => {
                                    img.rgb[i] = 255;
                                    continue;
                                }
                                "mask" => mask,
                                "depth" => {
                                    img.rgb[i] = (255.
                                        * ((view.range[1] - 1. / iz)
                                            / (view.range[1] - view.range[0]))
                                            .clamp(0., 1.))
                                    .round() as u8;
                                    continue;
                                }
                                "normal" => {
                                    normal.a().map(|n| ((n * 0.5 + 0.5) * 255.).round() as u8)
                                }
                                _ => continue,
                            };
                            img.rgb[i * 3..i * 3 + 3].copy_from_slice(&color)
                        }
                    }
                }
            }
        }
    }
    fn floor(
        &mut self,
        view: View,
        style: Style,
        center: V,
        radius: f64,
        ground: f64,
        shadow: Option<&Shadow>,
        film: &Film,
    ) {
        #[derive(Clone, Copy)]
        enum FloorPass {
            RgbLegacy,
            Alpha,
            Normal,
            Depth,
        }

        let n = view.normal(V::Y);
        let n_ao = n.a().map(|v| (127. * v) as i8);
        let n_enc = n.a().map(|v| ((v * 0.5 + 0.5) * 255.).round() as u8);
        let key = view.key();
        let mut floor = Surface::clay();
        floor.base = [0.11, 0.12, 0.13];

        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 {
            return;
        }
        let permits = if h >= 64 {
            crate::parallel::take_extra_permits(h.saturating_sub(1))
        } else {
            Vec::new()
        };
        let lanes = (permits.len() + 1).min(h).max(1);
        let band = h.div_ceil(lanes).max(1);
        let num_bands = h.div_ceil(band);
        let inv_r2 = 1. / (radius * radius);
        let inv_range = 1. / (view.range[1] - view.range[0]);
        let env = self.environment.as_ref();
        let local = &self.local;
        let local_shadows = &self.local_shadows;
        let use_ao = !self.normals.is_empty();
        let use_hdr = env.is_some() && !self.hdr.is_empty();

        let mut z_bands: Vec<&mut [f32]> = self.z.chunks_mut(band * w).collect();
        let mut n_bands: Vec<&mut [[i8; 3]]> = if use_ao {
            self.normals.chunks_mut(band * w).collect()
        } else {
            Vec::new()
        };
        let mut hdr_bands: Vec<&mut [[f32; 3]]> = if use_hdr {
            self.hdr.chunks_mut(band * w).collect()
        } else {
            Vec::new()
        };

        let mut img_bands: Vec<(FloorPass, Vec<&mut [u8]>)> = Vec::new();
        for (name, img) in &mut self.images {
            let (tag, stride) = match name.as_str() {
                "rgb" if !film.pbr => (FloorPass::RgbLegacy, w * 3),
                "alpha" => (FloorPass::Alpha, w),
                "normal" => (FloorPass::Normal, w * 3),
                "depth" => (FloorPass::Depth, w),
                _ => continue,
            };
            img_bands.push((tag, img.rgb.chunks_mut(band * stride).collect()));
        }

        // Pop per-band slices from the back so each band owns disjoint mutable slices.
        struct BandWork<'a> {
            y0: usize,
            z: &'a mut [f32],
            normals: Option<&'a mut [[i8; 3]]>,
            hdr: Option<&'a mut [[f32; 3]]>,
            imgs: Vec<(FloorPass, &'a mut [u8])>,
        }
        let mut works = Vec::with_capacity(num_bands);
        for b in (0..num_bands).rev() {
            let mut imgs = Vec::with_capacity(img_bands.len());
            for (tag, chunks) in &mut img_bands {
                if let Some(ch) = chunks.pop() {
                    imgs.push((*tag, ch));
                }
            }
            works.push(BandWork {
                y0: b * band,
                z: z_bands.pop().unwrap(),
                normals: if use_ao { n_bands.pop() } else { None },
                hdr: if use_hdr { hdr_bands.pop() } else { None },
                imgs,
            });
        }

        let run_band = |bw: BandWork<'_>| {
            let rows = bw.z.len() / w;
            let mut normals = bw.normals;
            let mut hdr = bw.hdr;
            let mut imgs = bw.imgs;
            for ly in 0..rows {
                if crate::system::check_canceled().is_err() {
                    return;
                }
                let y = bw.y0 + ly;
                let sy = (h as f64 * 0.5 - y as f64 - 0.5) / view.focal;
                for x in 0..w {
                    let sx = (x as f64 + 0.5 - w as f64 * 0.5) / view.focal;
                    let axis = view.right * sx + view.up * sy;
                    let (origin, ray) = if view.ortho {
                        (view.eye + axis, -view.back)
                    } else {
                        (view.eye, axis - view.back)
                    };
                    if ray.1 >= -1e-8 {
                        continue;
                    }
                    let d = (ground - origin.1) / ray.1;
                    if d < NEAR {
                        continue;
                    }
                    let p = origin + ray * d;
                    let r = ((p.0 - center.0).powi(2) + (p.2 - center.2).powi(2)) * inv_r2;
                    let fade = (1. - r / 16.).clamp(0., 1.).powi(2);
                    if fade <= 0. {
                        continue;
                    }
                    let i = ly * w + x;
                    let iz = (1. / d) as f32;
                    if iz <= bw.z[i].abs() {
                        continue;
                    }
                    let lit = shadow.map_or(1., |s| s.visibility(p, V::Y));
                    bw.z[i] = iz;
                    if let Some(ns) = normals.as_deref_mut() {
                        ns[i] = n_ao;
                    }
                    if let (Some(e_ref), Some(hdr_slice)) = (env, hdr.as_deref_mut()) {
                        let color = floor.shade(
                            p,
                            V::Y,
                            -ray.unit(),
                            key,
                            lit,
                            style,
                            view.lights,
                            local,
                            local_shadows,
                            e_ref,
                        );
                        for (bg, value) in hdr_slice[i].iter_mut().zip(color) {
                            *bg += fade as f32 * (value - *bg);
                        }
                    }
                    for (tag, buf) in &mut imgs {
                        match tag {
                            FloorPass::RgbLegacy => {
                                for k in 0..3 {
                                    let bg = buf[i * 3 + k] as f64;
                                    buf[i * 3 + k] =
                                        (bg + fade
                                            * ([106., 109., 114.][k]
                                                * view.lights.map_or_else(
                                                    || (0.37 + 0.63 * lit) * film.exposure,
                                                    |l| {
                                                        l.irradiance(V::Y, lit, false).a()[k]
                                                            * l.exposure
                                                    },
                                                )
                                                - bg))
                                            .round() as u8
                                }
                            }
                            FloorPass::Alpha => {
                                buf[i] = (255. * fade).round() as u8;
                            }
                            FloorPass::Normal => {
                                buf[i * 3..i * 3 + 3].copy_from_slice(&n_enc);
                            }
                            FloorPass::Depth => {
                                buf[i] =
                                    (255. * ((view.range[1] - d) * inv_range).clamp(0., 1.)) as u8;
                            }
                        }
                    }
                }
            }
        };

        if works.len() <= 1 || permits.is_empty() {
            for bw in works {
                run_band(bw);
            }
        } else {
            let mut it = works.into_iter();
            if let Some(first) = it.next() {
                std::thread::scope(|scope| {
                    let mut permit_iter = permits.into_iter();
                    for bw in it {
                        if let Some(permit) = permit_iter.next() {
                            let ctx = crate::system::worker_context();
                            scope.spawn(move || {
                                let _permit = permit;
                                ctx.run(|| run_band(bw));
                            });
                        } else {
                            run_band(bw);
                        }
                    }
                    run_band(first);
                });
            }
        }
    }
    fn resolve(
        &mut self,
        film: &Film,
        view: View,
        frame: usize,
        geometry: &[Geometry],
        style: Style,
    ) {
        let ss = film.ss;
        let w = view.w / ss;
        let h = view.h / ss;
        let depth = if ss == 2 {
            let mut depth = vec![0.; w * h];
            let mut normals = if !self.normals.is_empty() {
                vec![[0; 3]; w * h]
            } else {
                vec![]
            };
            let mut ssr_surf = if !self.ssr_surf.is_empty() {
                vec![[255, 0]; w * h]
            } else {
                vec![]
            };
            let mut albedo = if !self.albedo.is_empty() {
                vec![[0; 3]; w * h]
            } else {
                vec![]
            };
            let samples = |i: usize| {
                let a = 2 * (i / w) * view.w + 2 * (i % w);
                [a, a + 1, a + view.w, a + view.w + 1]
            };
            let closest = |s: [usize; 4]| {
                s.into_iter()
                    .max_by(|&l, &r| self.z[l].abs().total_cmp(&self.z[r].abs()))
                    .unwrap()
            };
            crate::parallel::rows(&mut depth, w, |y, row| {
                for (x, d) in row.iter_mut().enumerate() {
                    *d = self.z[closest(samples(y * w + x))].abs();
                }
            });
            if !normals.is_empty() {
                crate::parallel::rows(&mut normals, w, |y, row| {
                    for (x, n) in row.iter_mut().enumerate() {
                        *n = self.normals[closest(samples(y * w + x))];
                    }
                });
            }
            if !ssr_surf.is_empty() {
                crate::parallel::rows(&mut ssr_surf, w, |y, row| {
                    for (x, s) in row.iter_mut().enumerate() {
                        *s = self.ssr_surf[closest(samples(y * w + x))];
                    }
                });
            }
            if !albedo.is_empty() {
                crate::parallel::rows(&mut albedo, w, |y, row| {
                    for (x, a) in row.iter_mut().enumerate() {
                        *a = self.albedo[closest(samples(y * w + x))];
                    }
                });
            }
            for (name, img) in &mut self.images {
                img.w = w;
                img.h = h;
                if name == "rgb" && film.pbr {
                    continue;
                }
                let mut rgb = vec![0; w * h * 3];
                crate::parallel::rows(&mut rgb, w * 3, |y, row| {
                    for x in 0..w {
                        let s = samples(y * w + x);
                        let near = closest(s);
                        for k in 0..3 {
                            row[3 * x + k] = match name.as_str() {
                                "alpha" => {
                                    ((s.iter().map(|&j| img.rgb[j] as u16).sum::<u16>() + 2) / 4)
                                        as u8
                                }
                                "depth" => img.rgb[near],
                                "rgb" => {
                                    ((s.iter().map(|&j| img.rgb[3 * j + k] as u16).sum::<u16>()
                                        + 2)
                                        / 4) as u8
                                }
                                "pose2d" => s.iter().map(|&j| img.rgb[3 * j + k]).max().unwrap(),
                                _ => img.rgb[3 * near + k],
                            };
                        }
                    }
                });
                img.rgb = rgb;
            }
            self.normals = normals;
            self.ssr_surf = ssr_surf;
            self.albedo = albedo;
            if !self.hdr.is_empty() {
                for i in 0..w * h {
                    let [a, b, c, d] = samples(i);
                    self.hdr[i] = std::array::from_fn(|k| {
                        0.25 * (self.hdr[a][k] + self.hdr[b][k] + self.hdr[c][k] + self.hdr[d][k])
                    });
                }
                self.hdr.truncate(w * h);
                self.hdr.shrink_to_fit();
            }
            Some(depth)
        } else {
            for (name, img) in &mut self.images {
                if matches!(name.as_str(), "alpha" | "depth") {
                    img.rgb = img.rgb.iter().flat_map(|v| [*v; 3]).collect();
                }
            }
            None
        };
        if self.has_emitter {
            self.emission = vec![[0.; 3]; w * h];
            for g in geometry
                .iter()
                .filter(|g| g.paint.is_some_and(|m| m.emits(g.mid)))
            {
                self.mesh(
                    g.mesh,
                    &g.mesh.triangles,
                    g.paint,
                    &g.positions,
                    &g.normals,
                    view,
                    style,
                    g.offset,
                    g.winding,
                    g.mid,
                    0.,
                    1.,
                    film,
                    None,
                );
            }
        }
        if let Some(depth) = depth {
            self.z = depth;
        }
        self.add_screen_space_gi(view, film, w, h, ss);
        self.add_screen_space_reflections(view, film, w, h, ss);
        self.add_volumetric_scatter(view, film, w, h, ss);
        if let Some((_, rgb)) = self.images.iter_mut().find(|(n, _)| n == "rgb") {
            film.post(
                rgb,
                &mut self.hdr,
                &self.z,
                &self.normals,
                &self.emission,
                crate::film::FilmView {
                    focus: view.focus,
                    focal: view.focal / ss as f64,
                    ortho: view.ortho,
                    key: view.normal(view.key()),
                    exposure: view.lights.map_or(film.exposure, |l| l.exposure),
                    frame,
                },
            )
        }
        self.emission = Vec::new();
    }

    fn add_screen_space_gi(&mut self, view: View, film: &Film, w: usize, h: usize, ss: usize) {
        let Some(gi_strength) = film.ssgi else {
            return;
        };
        if !film.pbr
            || gi_strength <= 0.0
            || self.hdr.is_empty()
            || self.normals.is_empty()
            || self.albedo.is_empty()
            || view.ortho
            || w == 0
            || h == 0
        {
            return;
        }
        let gi_src: Vec<[f32; 3]> = self.hdr.iter().map(|c| c.map(|v| v.min(2.2))).collect();
        let mips = build_hdr_mips(&gi_src, w, h);
        let focal = view.focal / ss as f64;
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.5;
        let z_buf = &self.z;
        let normals = &self.normals;
        let albedo = &self.albedo;
        let min_dim = w.min(h) as f64;
        let r0 = (min_dim * 0.020).clamp(2.0, 16.0);
        let r1 = (min_dim * 0.065).clamp(4.0, 48.0);
        let r2 = (min_dim * 0.180).clamp(6.0, 130.0);
        let taps: [(f64, usize, f64); 12] = [
            (r0, 2, 0.0),
            (r0, 2, 1.5707963),
            (r0, 2, 3.1415926),
            (r0, 2, 4.7123890),
            (r1, 3, 0.3926991),
            (r1, 3, 1.9634954),
            (r1, 3, 3.5342917),
            (r1, 3, 5.1050881),
            (r2, 3, 0.7853982),
            (r2, 3, 2.3561945),
            (r2, 3, 3.9269908),
            (r2, 3, 5.4977871),
        ];

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let row_off = y * w;
            for (x, px) in row.iter_mut().enumerate() {
                let i = row_off + x;
                let iz = z_buf[i];
                if iz <= 0.0 {
                    continue;
                }
                let depth = 1.0 / iz as f64;
                let p_cam = V(
                    (x as f64 + 0.5 - cx) * depth / focal,
                    (cy - y as f64 - 0.5) * depth / focal,
                    depth,
                );
                let n_raw = normals[i];
                let n_cam = V(
                    n_raw[0] as f64 / 127.0,
                    n_raw[1] as f64 / 127.0,
                    -(n_raw[2] as f64) / 127.0,
                )
                .unit();
                if n_cam.len() < 0.5 {
                    continue;
                }
                let mut h_seed =
                    (x as u32).wrapping_mul(0x9e3779b1) ^ (y as u32).wrapping_mul(0x85ebca77);
                h_seed ^= h_seed >> 16;
                h_seed = h_seed.wrapping_mul(0x7feb352d);
                h_seed ^= h_seed >> 15;
                let rot = (h_seed as f64 / u32::MAX as f64) * std::f64::consts::TAU;
                let mut sum = [0.0_f64; 3];
                let mut hits = 0usize;
                for (radius, mip_lvl, base_ang) in taps {
                    let (sa, ca) = (rot + base_ang).sin_cos();
                    let nx = (x as f64 + radius * ca).round() as isize;
                    let ny = (y as f64 + radius * sa).round() as isize;
                    if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    let jz = z_buf[j];
                    if jz <= 0.0 {
                        continue;
                    }
                    let dj = 1.0 / jz as f64;
                    let pj = V(
                        (nx as f64 + 0.5 - cx) * dj / focal,
                        (cy - ny as f64 - 0.5) * dj / focal,
                        dj,
                    );
                    let diff = pj - p_cam;
                    let dist2 = diff.dot(diff);
                    if dist2 < 0.01 || dist2 > 30.0 {
                        continue;
                    }
                    let dir = diff * (1.0 / dist2.sqrt());
                    let facing = n_cam.dot(dir).max(0.0);
                    if facing <= 0.0 {
                        continue;
                    }
                    let nj_raw = normals[j];
                    let nj = V(
                        nj_raw[0] as f64 / 127.0,
                        nj_raw[1] as f64 / 127.0,
                        -(nj_raw[2] as f64) / 127.0,
                    )
                    .unit();
                    let back = if nj.len() > 0.5 {
                        0.35 + 0.65 * nj.dot(-dir).max(0.0)
                    } else {
                        0.5
                    };
                    let weight = facing * back / (1.0 + dist2 * 0.35);
                    let sample = sample_mip(&mips, mip_lvl as f64, nx as f64, ny as f64);
                    for k in 0..3 {
                        sum[k] += sample[k] as f64 * weight;
                    }
                    hits += 1;
                }
                if hits == 0 {
                    continue;
                }
                let scale = gi_strength * 0.42 / (hits.max(3) as f64);
                let alb = albedo[i];
                for k in 0..3 {
                    let bounce = sum[k] * scale * (alb[k] as f64 / 255.0);
                    px[k] += (bounce as f32).min(2.5);
                }
            }
        });
    }

    fn add_screen_space_reflections(
        &mut self,
        view: View,
        film: &Film,
        w: usize,
        h: usize,
        ss: usize,
    ) {
        let Some(ssr_strength) = film.ssr else {
            return;
        };
        if !film.pbr
            || ssr_strength <= 0.0
            || self.hdr.is_empty()
            || self.normals.is_empty()
            || self.ssr_surf.is_empty()
            || view.ortho
            || w == 0
            || h == 0
        {
            return;
        }
        let focal = view.focal / ss as f64;
        let cx = w as f64 * 0.5;
        let cy = h as f64 * 0.5;
        let mips = build_hdr_mips(&self.hdr, w, h);
        let z_buf = &self.z;
        let normals = &self.normals;
        let surf = &self.ssr_surf;
        const STEPS: usize = 48;
        const MAX_DIST: f64 = 16.0;

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let row_off = y * w;
            for (x, px) in row.iter_mut().enumerate() {
                let i = row_off + x;
                let iz = z_buf[i];
                if iz <= 0.0 {
                    continue;
                }
                let rough = surf[i][0] as f64 / 255.0;
                if rough >= 0.55 {
                    continue;
                }
                let f0 = surf[i][1] as f64 / 255.0;
                let depth = 1.0 / iz as f64;
                let p_cam = V(
                    (x as f64 + 0.5 - cx) * depth / focal,
                    (cy - y as f64 - 0.5) * depth / focal,
                    depth,
                );
                let n_raw = normals[i];
                let n_cam = V(
                    n_raw[0] as f64 / 127.0,
                    n_raw[1] as f64 / 127.0,
                    -(n_raw[2] as f64) / 127.0,
                )
                .unit();
                if n_cam.len() < 0.5 {
                    continue;
                }
                let v_in = p_cam.unit();
                let ndotv = (-v_in.dot(n_cam)).clamp(0.01, 1.0);
                let r_cam = (v_in - n_cam * (2.0 * v_in.dot(n_cam))).unit();
                if r_cam.2 <= 0.04 {
                    continue;
                }
                let ign = (52.9829189_f64
                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                .fract();
                let ray_origin = p_cam + n_cam * (depth * 0.015).clamp(0.02, 0.08);
                let mut step = (depth * 0.025).clamp(0.04, 0.18);
                let mut prev_t = step * (0.4 + 0.4 * ign);
                let mut t = prev_t + step * (0.6 + 0.4 * ign);
                let mut hit: Option<(f64, f64, f64)> = None;
                for _ in 0..STEPS {
                    let q = ray_origin + r_cam * t;
                    if q.2 <= NEAR || t > MAX_DIST {
                        break;
                    }
                    let sx = cx + q.0 * focal / q.2;
                    let sy = cy - q.1 * focal / q.2;
                    if sx < 0.0 || sy < 0.0 || sx >= w as f64 || sy >= h as f64 {
                        break;
                    }
                    let hx = sx as usize;
                    let hy = sy as usize;
                    if hx == x && hy == y {
                        prev_t = t;
                        t += step;
                        step *= 1.06;
                        continue;
                    }
                    let hiz = z_buf[hy * w + hx];
                    if hiz > 0.0 {
                        let scene_d = 1.0 / hiz as f64;
                        let thickness = (step * 2.4).max(0.18);
                        if q.2 > scene_d && q.2 - scene_d < thickness {
                            let mut lo = prev_t;
                            let mut hi = t;
                            let mut best = (sx, sy, hi);
                            for _ in 0..4 {
                                let mid = 0.5 * (lo + hi);
                                let mq = ray_origin + r_cam * mid;
                                if mq.2 <= NEAR {
                                    break;
                                }
                                let msx = cx + mq.0 * focal / mq.2;
                                let msy = cy - mq.1 * focal / mq.2;
                                if msx < 0.0 || msy < 0.0 || msx >= w as f64 || msy >= h as f64 {
                                    break;
                                }
                                let miz = z_buf[msy as usize * w + msx as usize];
                                if miz > 0.0 && mq.2 > 1.0 / miz as f64 {
                                    hi = mid;
                                    best = (msx, msy, mid);
                                } else {
                                    lo = mid;
                                }
                            }
                            hit = Some(best);
                            break;
                        }
                    }
                    prev_t = t;
                    t += step;
                    step *= 1.06;
                }
                let Some((hsx, hsy, hit_t)) = hit else {
                    continue;
                };
                let mip_lvl = (rough * 6.5).clamp(0.0, 3.0);
                let hit_rgb = sample_mip(&mips, mip_lvl, hsx, hsy);
                let fres = f0 + (1.0 - f0) * (1.0 - ndotv).powi(5);
                let rough_fade = (1.0 - rough / 0.55).max(0.0).powi(2);
                let edge_x = ((hsx.min(w as f64 - hsx)) / (w as f64 * 0.08)).clamp(0.0, 1.0);
                let edge_y = ((hsy.min(h as f64 - hsy)) / (h as f64 * 0.08)).clamp(0.0, 1.0);
                let dist_fade = (1.0 - hit_t / MAX_DIST).clamp(0.2, 1.0);
                let weight =
                    (fres * rough_fade * edge_x * edge_y * dist_fade * ssr_strength * 1.35) as f32;
                for k in 0..3 {
                    px[k] += (hit_rgb[k] * weight).min(5.5);
                }
            }
        });
    }

    fn add_volumetric_scatter(&mut self, view: View, film: &Film, w: usize, h: usize, ss: usize) {
        if !film.pbr
            || self.hdr.is_empty()
            || w == 0
            || h == 0
            || !self
                .local
                .iter()
                .any(|l| l.scatter() > 0. && l.intensity() > 0.)
        {
            return;
        }
        let focal = view.focal / ss as f64;
        let local: Vec<(usize, &crate::render_types::LocalLight)> = self
            .local
            .iter()
            .enumerate()
            .filter(|(_, l)| l.scatter() > 0. && l.intensity() > 0.)
            .collect();
        let local_shadows = &self.local_shadows;
        let z_buf = &self.z;
        const STEPS: usize = 12;
        const G: f64 = 0.55;
        const ONE_MINUS_G2: f64 = 1.0 - G * G;
        const INV_4PI: f64 = 1.0 / (4.0 * std::f64::consts::PI);

        crate::parallel::rows(&mut self.hdr, w, |y, row| {
            let sy = (h as f64 * 0.5 - y as f64 - 0.5) / focal;
            let row_z = &z_buf[y * w..(y + 1) * w];
            for (x, px) in row.iter_mut().enumerate() {
                let sx = (x as f64 + 0.5 - w as f64 * 0.5) / focal;
                let axis = view.right * sx + view.up * sy;
                let (origin, ray) = if view.ortho {
                    (view.eye + axis, -view.back)
                } else {
                    (view.eye, axis - view.back)
                };
                let ray_len = ray.len();
                let ray_dir = ray * (1.0 / ray_len);
                let iz = row_z[x];
                let d_surface = if iz > 0.0 {
                    (1.0 / iz as f64) * ray_len
                } else {
                    40.0
                };
                let ign = (52.9829189_f64
                    * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                .fract();

                for &(li, light) in &local {
                    let scatter = light.scatter();
                    let range = light.range();
                    let oc = origin - light.pos();
                    let b = oc.dot(ray_dir);
                    let c2 = oc.dot(oc) - range * range;
                    let disc = b * b - c2;
                    if disc <= 0.0 {
                        continue;
                    }
                    let root = disc.sqrt();
                    let s0 = (-b - root).max(0.05);
                    let s1 = (-b + root).min(d_surface);
                    if s1 <= s0 {
                        continue;
                    }
                    let ds = (s1 - s0) / STEPS as f64;
                    let shadow = local_shadows.get(li).and_then(|m| m.as_ref());
                    let mut sum = [0.0_f64; 3];
                    for step in 0..STEPS {
                        let s = s0 + (step as f64 + ign) * ds;
                        let sample_p = origin + ray_dir * s;
                        let Some((l, radiance)) = light.incident(sample_p) else {
                            continue;
                        };
                        if let Some(m) = shadow {
                            if m.visibility_point(sample_p) <= 0.0 {
                                continue;
                            }
                        }
                        let cos_theta = ray_dir.dot(l);
                        let denom = (1.0 + G * G - 2.0 * G * cos_theta).max(1e-4);
                        let phase = ONE_MINUS_G2 * INV_4PI / (denom * denom.sqrt());
                        let d2 = (light.pos() - sample_p).dot(light.pos() - sample_p);
                        let core_smooth = d2 / (d2 + 0.04);
                        let weight = scatter * 1.15 * phase * core_smooth * ds;
                        for k in 0..3 {
                            sum[k] += radiance.a()[k] * weight;
                        }
                    }
                    for k in 0..3 {
                        px[k] += sum[k] as f32;
                    }
                }
            }
        });
    }
    fn draw_opaque_parallel(
        &mut self,
        geometry: &[Geometry],
        opaque_indices: &[usize],
        view: View,
        style: Style,
        ground: f64,
        radius: f64,
        film: &Film,
        shadow: Option<&Shadow>,
    ) {
        const STRIP_H: usize = 16;
        let w = view.w;
        let h = view.h;
        if w == 0 || h == 0 || opaque_indices.is_empty() {
            return;
        }
        let num_strips = h.div_ceil(STRIP_H);

        struct ClippedTri {
            geom_idx: usize,
            tri_idx: usize,
            proj: [V; 3],
            bary_v: [V; 3],
            face: V,
            basis: Option<(V, V)>,
            emitter: bool,
            alpha_test: bool,
            mask: [u8; 3],
            xmin: usize,
            xmax: usize,
            ymin: usize,
            ymax: usize,
        }

        #[derive(Clone, Copy)]
        struct VisHit {
            slot: u32,
            bar1: f64,
            bar2: f64,
            iz: f64,
        }

        #[derive(Clone, Copy)]
        enum ImgPass {
            RgbLegacy,
            Alpha,
            Mask,
            Depth,
            Normal,
        }

        let mut clipped = Vec::new();
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); num_strips];
        let edge = |u: V, v: V| u.0 * v.1 - u.1 * v.0;

        for &geom_idx in opaque_indices {
            let g = &geometry[geom_idx];
            let verts = &g.positions;
            let paint = g.paint;
            let mid = g.mid;
            let camera: Vec<_> = verts.iter().map(|&p| view.space(p)).collect();
            let emitter =
                film.occludes() && !self.hdr.is_empty() && paint.is_some_and(|m| m.emits(mid));
            let alpha_test = paint.is_some_and(|m| m.alpha_test(mid));
            let id = (1 + g.offset + g.mesh.node).wrapping_mul(0x9e3779);
            let mask = [0, 8, 16].map(|s| (id >> s) as u8);

            for (tri_idx, &tri) in g.mesh.triangles.iter().enumerate() {
                if g.mesh.triangles.len() > 1 && tri_idx % 256 == 0 && crate::tick().is_err() {
                    return;
                }
                let [a, b, c] = tri.map(|i| camera[i]);
                if [a, b, c].iter().all(|p| p.2 < NEAR) {
                    continue;
                }
                let input = [
                    Vertex {
                        p: a,
                        bary: V(1., 0., 0.),
                    },
                    Vertex { p: b, bary: V::Y },
                    Vertex {
                        p: c,
                        bary: V(0., 0., 1.),
                    },
                ];
                let mut poly = [input[0]; 4];
                let mut n: usize = 0;
                for i in 0..3 {
                    let l = input[(i + 2) % 3];
                    let r = input[i];
                    if (l.p.2 < NEAR) != (r.p.2 < NEAR) {
                        let t = (NEAR - l.p.2) / (r.p.2 - l.p.2);
                        poly[n] = Vertex {
                            p: l.p.lerp(r.p, t),
                            bary: l.bary.lerp(r.bary, t),
                        };
                        n += 1;
                    }
                    if r.p.2 >= NEAR {
                        poly[n] = r;
                        n += 1;
                    }
                }
                for t in 1..n.saturating_sub(1) {
                    let clip = [poly[0], poly[t], poly[t + 1]];
                    let proj = clip.map(|v| view.project(v.p));
                    let [pa, pb, pc] = proj;
                    let area = edge(pb - pa, pc - pa);
                    if area.abs() < 1e-10 || (!g.mesh.double_sided && area * g.winding >= 0.) {
                        continue;
                    }
                    let (xmin, xmax) = (
                        pa.0.min(pb.0).min(pc.0).floor().max(0.) as usize,
                        pa.0.max(pb.0).max(pc.0).ceil().min(w as f64) as usize,
                    );
                    let (ymin, ymax) = (
                        pa.1.min(pb.1).min(pc.1).floor().max(0.) as usize,
                        pa.1.max(pb.1).max(pc.1).ceil().min(h as f64) as usize,
                    );
                    if xmin >= xmax || ymin >= ymax {
                        continue;
                    }
                    let face = view
                        .normal(
                            (verts[tri[1]] - verts[tri[0]]).cross(verts[tri[2]] - verts[tri[0]]),
                        )
                        .unit()
                        * g.winding;
                    let basis = paint.and_then(|m| m.basis(mid, tri, tri.map(|i| verts[i])));
                    let slot = clipped.len() as u32;
                    clipped.push(ClippedTri {
                        geom_idx,
                        tri_idx,
                        proj,
                        bary_v: clip.map(|v| v.bary),
                        face,
                        basis,
                        emitter,
                        alpha_test,
                        mask,
                        xmin,
                        xmax,
                        ymin,
                        ymax,
                    });
                    for s in (ymin / STRIP_H)..=((ymax - 1) / STRIP_H) {
                        bins[s].push(slot);
                    }
                }
            }
        }
        if clipped.is_empty() {
            return;
        }

        let strip_elems = STRIP_H * w;
        let use_hdr = !self.hdr.is_empty();
        let use_normals = !self.normals.is_empty();
        let use_ssr = !self.ssr_surf.is_empty();
        let use_albedo = !self.albedo.is_empty();

        let mut z_bands: Vec<&mut [f32]> = self.z.chunks_mut(strip_elems).collect();
        let mut hdr_bands: Vec<&mut [[f32; 3]]> = if use_hdr {
            self.hdr.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut n_bands: Vec<&mut [[i8; 3]]> = if use_normals {
            self.normals.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut ssr_bands: Vec<&mut [[u8; 2]]> = if use_ssr {
            self.ssr_surf.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };
        let mut alb_bands: Vec<&mut [[u8; 3]]> = if use_albedo {
            self.albedo.chunks_mut(strip_elems).collect()
        } else {
            Vec::new()
        };

        let mut img_bands: Vec<(ImgPass, Vec<&mut [u8]>)> = Vec::new();
        for (name, img) in &mut self.images {
            let (tag, stride) = match name.as_str() {
                "rgb" if !film.pbr => (ImgPass::RgbLegacy, w * 3),
                "alpha" => (ImgPass::Alpha, w),
                "mask" => (ImgPass::Mask, w * 3),
                "depth" => (ImgPass::Depth, w),
                "normal" => (ImgPass::Normal, w * 3),
                _ => continue,
            };
            img_bands.push((tag, img.rgb.chunks_mut(STRIP_H * stride).collect()));
        }

        struct StripWork<'a> {
            y0: usize,
            rows: usize,
            slots: &'a [u32],
            z: &'a mut [f32],
            hdr: Option<&'a mut [[f32; 3]]>,
            normals: Option<&'a mut [[i8; 3]]>,
            ssr_surf: Option<&'a mut [[u8; 2]]>,
            albedo: Option<&'a mut [[u8; 3]]>,
            imgs: Vec<(ImgPass, &'a mut [u8])>,
        }

        let mut works = Vec::with_capacity(num_strips);
        for s in (0..num_strips).rev() {
            let mut imgs = Vec::with_capacity(img_bands.len());
            for (tag, chunks) in &mut img_bands {
                if let Some(ch) = chunks.pop() {
                    imgs.push((*tag, ch));
                }
            }
            let z_slice = z_bands.pop().unwrap();
            let rows = z_slice.len() / w;
            let hdr_slice = if use_hdr { hdr_bands.pop() } else { None };
            let n_slice = if use_normals { n_bands.pop() } else { None };
            let ssr_slice = if use_ssr { ssr_bands.pop() } else { None };
            let alb_slice = if use_albedo { alb_bands.pop() } else { None };
            if !bins[s].is_empty() {
                works.push(StripWork {
                    y0: s * STRIP_H,
                    rows,
                    slots: &bins[s],
                    z: z_slice,
                    hdr: hdr_slice,
                    normals: n_slice,
                    ssr_surf: ssr_slice,
                    albedo: alb_slice,
                    imgs,
                });
            }
        }
        if works.is_empty() {
            return;
        }

        let env_ref = self.environment.as_ref();
        let local_ref = &self.local;
        let local_shadows_ref = &self.local_shadows;
        let clipped_ref = &clipped;
        let key = view.key();
        let has_emitter = AtomicBool::new(self.has_emitter);

        let run_strip = |mut sw: StripWork<'_>| {
            if crate::system::check_canceled().is_err() {
                return;
            }
            let mut vis = vec![
                VisHit {
                    slot: u32::MAX,
                    bar1: 0.0,
                    bar2: 0.0,
                    iz: 0.0,
                };
                sw.rows * w
            ];

            // Pass 1: Visibility buffer only (zero shading or shadow work on occluded fragments)
            for &slot in sw.slots {
                let ct = &clipped_ref[slot as usize];
                let g = &geometry[ct.geom_idx];
                let tri = g.mesh.triangles[ct.tri_idx];
                let [a, b, c] = ct.proj;
                let area = edge(b - a, c - a);
                let ca = c - a;
                let ba = b - a;
                let y0 = ct.ymin.max(sw.y0);
                let y1 = ct.ymax.min(sw.y0 + sw.rows);
                for y in y0..y1 {
                    let row_off = (y - sw.y0) * w;
                    let dy = y as f64 + 0.5 - a.1;
                    for x in ct.xmin..ct.xmax {
                        let d = V(x as f64 + 0.5 - a.0, dy, 0.);
                        let v = edge(d, ca) / area;
                        let q = edge(ba, d) / area;
                        let u = 1. - v - q;
                        if u < 0. || v < 0. || q < 0. {
                            continue;
                        }
                        let depth_v = u * a.2 + v * b.2 + q * c.2;
                        let iz = if view.ortho { 1. / depth_v } else { depth_v };
                        let li = row_off + x;
                        let depth = iz as f32;
                        if depth <= sw.z[li].abs() {
                            continue;
                        }
                        let bar = if view.ortho {
                            ct.bary_v[0] * u + ct.bary_v[1] * v + ct.bary_v[2] * q
                        } else {
                            (ct.bary_v[0] * (u * a.2)
                                + ct.bary_v[1] * (v * b.2)
                                + ct.bary_v[2] * (q * c.2))
                                * (1. / iz)
                        };
                        if ct.alpha_test
                            && g.paint.is_some_and(|m| !m.opaque(g.mid, tri, bar.1, bar.2))
                        {
                            continue;
                        }
                        sw.z[li] = depth;
                        vis[li] = VisHit {
                            slot,
                            bar1: bar.1,
                            bar2: bar.2,
                            iz,
                        };
                    }
                }
            }

            // Pass 2: Deferred shading only for final visible pixels in this strip
            let mut strip_emitted = false;
            for (li, hit) in vis.iter().enumerate() {
                if hit.slot == u32::MAX {
                    continue;
                }
                let ct = &clipped_ref[hit.slot as usize];
                let g = &geometry[ct.geom_idx];
                let paint = g.paint;
                let mid = g.mid;
                let verts = &g.positions;
                let ns = &g.normals;
                let tri = g.mesh.triangles[ct.tri_idx];
                let bar = V(1. - hit.bar1 - hit.bar2, hit.bar1, hit.bar2);

                let mut normal = if style.shading == "flat" {
                    ct.face
                } else {
                    (ns[tri[0]] * bar.0 + ns[tri[1]] * bar.1 + ns[tri[2]] * bar.2).unit()
                };
                let lit = if normal.2 < 0. { -normal } else { normal };
                let mut ssr_sample = [255_u8, 0_u8];
                let mut albedo_sample = [0_u8; 3];

                let rgb = if film.pbr {
                    let mut surface = if let Some(m) = paint {
                        let Some(s) = m.surface(mid, tri, bar.1, bar.2) else {
                            continue;
                        };
                        s
                    } else {
                        Surface::clay()
                    };
                    let p = verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2;
                    let mut wn = view.world_normal(normal);
                    if let Some((t, b)) = ct.basis {
                        let t = (t - wn * wn.dot(t)).unit();
                        let bt = wn.cross(t);
                        wn = (t * surface.n.0
                            + bt * (bt.dot(b).signum() * surface.n.1)
                            + wn * surface.n.2)
                            .unit();
                        normal = view.normal(wn);
                    }
                    let eye = if view.ortho {
                        view.back
                    } else {
                        (view.eye - p).unit()
                    };
                    if wn.dot(eye) < 0. {
                        wn = -wn;
                    }
                    if paint.is_some_and(|m| m.procedural(mid, p, &mut surface, &mut wn)) {
                        normal = view.normal(wn);
                    }
                    if let (Some(env), Some(hdr)) = (env_ref, sw.hdr.as_deref_mut()) {
                        hdr[li] = surface.shade(
                            p,
                            wn,
                            eye,
                            key,
                            shadow.map_or(1., |s| s.visibility(p, wn)),
                            style,
                            view.lights,
                            local_ref,
                            local_shadows_ref,
                            env,
                        );
                    }
                    let avg_base = (surface.base[0] + surface.base[1] + surface.base[2]) / 3.0;
                    let f0 = surface.dielectric + (avg_base - surface.dielectric) * surface.metal;
                    ssr_sample = [
                        (surface.rough.clamp(0., 1.) * 255.).round() as u8,
                        (f0.clamp(0., 1.) * 255.).round() as u8,
                    ];
                    albedo_sample = surface.base.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
                    [0; 3]
                } else if let Some(lights) = view.lights {
                    let wn = view.world_normal(lit);
                    let visibility = shadow.map_or(1., |s| {
                        s.visibility(
                            verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2,
                            wn,
                        )
                    });
                    let shade = lights
                        .irradiance(
                            wn,
                            visibility,
                            style.shading == "toon" || style.lighting == "toon",
                        )
                        .a();
                    let color = if let Some(m) = paint {
                        let Some(c) = m.pixel(mid, tri, bar.1, bar.2, 1.) else {
                            continue;
                        };
                        c
                    } else {
                        [223, 211, 185]
                    };
                    std::array::from_fn(|k| {
                        (color[k] as f64 * shade[k] * lights.exposure).round() as u8
                    })
                } else {
                    let mut shade = style.light(lit);
                    if let Some(s) = shadow {
                        let p =
                            verts[tri[0]] * bar.0 + verts[tri[1]] * bar.1 + verts[tri[2]] * bar.2;
                        shade *= 0.3 + 0.7 * s.visibility(p, view.world_normal(lit));
                    }
                    if style.lighting != "legacy" {
                        let h_pos = verts[tri[0]].1 * bar.0
                            + verts[tri[1]].1 * bar.1
                            + verts[tri[2]].1 * bar.2
                            - ground;
                        shade *= 1. - 0.22 * (1. - h_pos / (0.12 * radius)).clamp(0., 1.);
                    }
                    if let Some(m) = paint {
                        let Some(c) = m.pixel(mid, tri, bar.1, bar.2, shade.sqrt()) else {
                            continue;
                        };
                        m.lit(mid, c, lit.2)
                    } else {
                        [223., 211., 185.].map(|c| (c * shade) as u8)
                    }
                };

                if let Some(ns_buf) = sw.normals.as_deref_mut() {
                    let n = if normal.2 < 0. { -normal } else { normal };
                    ns_buf[li] = n.a().map(|v| (127. * v).round() as i8);
                }
                if let Some(ssr_buf) = sw.ssr_surf.as_deref_mut() {
                    ssr_buf[li] = ssr_sample;
                }
                if let Some(alb_buf) = sw.albedo.as_deref_mut() {
                    alb_buf[li] = albedo_sample;
                }
                if ct.emitter {
                    sw.z[li] = -sw.z[li];
                    strip_emitted = true;
                }
                for (tag, buf) in &mut sw.imgs {
                    match tag {
                        ImgPass::RgbLegacy => {
                            buf[li * 3..li * 3 + 3].copy_from_slice(&rgb);
                        }
                        ImgPass::Alpha => buf[li] = 255,
                        ImgPass::Mask => buf[li * 3..li * 3 + 3].copy_from_slice(&ct.mask),
                        ImgPass::Depth => {
                            buf[li] = (255.
                                * ((view.range[1] - 1. / hit.iz) / (view.range[1] - view.range[0]))
                                    .clamp(0., 1.))
                            .round() as u8;
                        }
                        ImgPass::Normal => {
                            let enc = normal.a().map(|n| ((n * 0.5 + 0.5) * 255.).round() as u8);
                            buf[li * 3..li * 3 + 3].copy_from_slice(&enc);
                        }
                    }
                }
            }
            if strip_emitted {
                has_emitter.store(true, Ordering::Relaxed);
            }
        };

        let permits = crate::parallel::take_extra_permits(works.len().saturating_sub(1));
        if permits.is_empty() {
            for sw in works {
                run_strip(sw);
            }
        } else {
            let queue = &Mutex::new(works.into_iter());
            let has_em = &has_emitter;
            std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(permits.len());
                for (worker_idx, permit) in permits.into_iter().enumerate() {
                    let ctx = crate::system::worker_context();
                    handles.push(scope.spawn(move || {
                        let _permit = permit;
                        ctx.run(|| {
                            while !crate::parallel::should_yield_worker(worker_idx) {
                                let next = {
                                    let mut guard = queue.lock().unwrap();
                                    guard.next()
                                };
                                let Some(sw) = next else {
                                    break;
                                };
                                run_strip(sw);
                            }
                        });
                    }));
                }
                while let Some(sw) = {
                    let mut guard = queue.lock().unwrap();
                    guard.next()
                } {
                    run_strip(sw);
                }
                for h in handles {
                    let _ = h.join();
                }
            });
            let _ = has_em;
        }
        if has_emitter.load(Ordering::Relaxed) {
            self.has_emitter = true;
        }
    }

    fn pose(&mut self, actor: &Actor, world: &crate::model::World, place: M, view: View) {
        let Some((_, im)) = self.images.iter_mut().find(|(n, _)| n == "pose2d") else {
            return;
        };
        let pos = |i: usize| view.space(place.pt(world[i].1));
        for &(i, parent) in &actor.skeleton {
            let p = pos(i);
            if p.2 < NEAR {
                continue;
            }
            let a = view.project(p);
            if let Some(parent) = parent {
                let q = pos(parent);
                if q.2 >= NEAR {
                    let b = view.project(q);
                    im.line((a.0, a.1), (b.0, b.1), [80, 200, 255])
                }
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    im.put(
                        (a.0.round() as i32).saturating_add(dx),
                        (a.1.round() as i32).saturating_add(dy),
                        [255, 230, 110],
                    )
                }
            }
        }
    }
}
struct Geometry<'a> {
    mesh: &'a crate::model::Mesh,
    paint: Option<&'a Materials>,
    positions: std::borrow::Cow<'a, [V]>,
    normals: Vec<V>,
    mid: usize,
    offset: usize,
    winding: f64,
}
fn draw(
    frame: &mut Frame,
    geometry: &[Geometry],
    view: View,
    style: Style,
    film: &Film,
    center: V,
    radius: f64,
    ground: f64,
) {
    let mut local_shadows =
        if film.pbr && !frame.hdr.is_empty() && frame.local.iter().any(|l| l.cast_shadows()) {
            frame
                .local
                .iter()
                .map(|l| {
                    l.cast_shadows().then(|| {
                        LocalShadow::new(l.pos(), l.dir(), l.range(), l.cone(), l.shadow_size())
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
    let mut shadows = (film.shadow > 0).then(|| {
        Shadow::new(
            film.shadow,
            view.key(),
            geometry.iter().flat_map(|g| g.positions.iter().copied()),
            view.shadow_region(),
        )
    });

    {
        enum ShadowTask<'a> {
            Dir(&'a mut Shadow),
            Local(&'a mut crate::shadow::PerspectiveShadow),
        }
        let mut tasks = Vec::new();
        if let Some(dir_map) = shadows.as_mut() {
            tasks.push(ShadowTask::Dir(dir_map));
        }
        for map in local_shadows.iter_mut().flatten() {
            for face in map.faces_mut() {
                tasks.push(ShadowTask::Local(face));
            }
        }
        let run_task = |task: ShadowTask<'_>| match task {
            ShadowTask::Dir(map) => {
                for g in geometry {
                    if g.paint.is_some_and(|p| p.is_blend(g.mid)) {
                        continue;
                    }
                    map.caster(&g.positions, &g.mesh.triangles, g.paint, g.mid);
                }
            }
            ShadowTask::Local(face) => {
                for g in geometry {
                    if g.paint.is_some_and(|p| p.is_blend(g.mid) || p.emits(g.mid)) {
                        continue;
                    }
                    face.caster(&g.positions, &g.mesh.triangles, g.paint, g.mid);
                }
            }
        };
        if tasks.len() <= 1 {
            for t in tasks {
                run_task(t);
            }
        } else {
            let permits = crate::parallel::take_extra_permits(tasks.len().saturating_sub(1));
            if permits.is_empty() {
                for t in tasks {
                    run_task(t);
                }
            } else {
                let queue = &Mutex::new(tasks.into_iter());
                std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(permits.len());
                    for (worker_idx, permit) in permits.into_iter().enumerate() {
                        let ctx = crate::system::worker_context();
                        handles.push(scope.spawn(move || {
                            let _permit = permit;
                            ctx.run(|| {
                                while !crate::parallel::should_yield_worker(worker_idx) {
                                    let next = {
                                        let mut guard = queue.lock().unwrap();
                                        guard.next()
                                    };
                                    let Some(t) = next else {
                                        break;
                                    };
                                    run_task(t);
                                }
                            });
                        }));
                    }
                    while let Some(t) = {
                        let mut guard = queue.lock().unwrap();
                        guard.next()
                    } {
                        run_task(t);
                    }
                    for h in handles {
                        let _ = h.join();
                    }
                });
            }
        }
    }
    frame.local_shadows = local_shadows;

    if film.floor {
        let y = film.floor_y.unwrap_or_else(|| {
            geometry
                .iter()
                .flat_map(|g| g.positions.iter())
                .map(|p| p.1)
                .fold(f64::INFINITY, f64::min)
        });
        frame.floor(view, style, center, radius, y, shadows.as_ref(), film)
    }

    let mut opaque_indices = Vec::with_capacity(geometry.len());
    let mut blended = Vec::new();
    for (index, g) in geometry.iter().enumerate() {
        if g.paint.is_some_and(|p| p.is_blend(g.mid)) {
            for (k, tri) in g.mesh.triangles.iter().enumerate() {
                let depth = tri
                    .iter()
                    .map(|&i| view.space(g.positions[i]).2)
                    .sum::<f64>();
                blended.push((depth, index, k));
            }
        } else {
            opaque_indices.push(index);
        }
    }
    frame.draw_opaque_parallel(
        geometry,
        &opaque_indices,
        view,
        style,
        ground,
        radius,
        film,
        shadows.as_ref(),
    );

    blended.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (i, (_, index, k)) in blended.into_iter().enumerate() {
        if i % 256 == 0 && crate::tick().is_err() {
            return;
        }
        let g = &geometry[index];
        frame.mesh(
            g.mesh,
            &g.mesh.triangles[k..=k],
            g.paint,
            &g.positions,
            &g.normals,
            view,
            style,
            g.offset,
            g.winding,
            g.mid,
            ground,
            radius,
            film,
            shadows.as_ref(),
        );
    }
}
pub fn panel(
    m: &Model,
    points: &[Vec<V>],
    cam: &crate::render_types::Camera,
    paint: Option<&Materials>,
    world: &crate::model::World,
    style: Style,
    film: &Film,
    frame_index: usize,
) -> Image {
    let radius = points
        .iter()
        .flatten()
        .map(|p| (*p - cam.center).len())
        .fold(0.01, f64::max);
    let focus = radius * 3.;
    let view = View {
        target: cam.center,
        shake: V::default(),
        fov: 0.,
        lights: None,
        eye: cam.center + cam.back * focus,
        right: cam.r,
        up: cam.u,
        back: cam.back,
        focal: cam.ppm * film.ss as f64,
        w: cam.w * film.ss,
        h: cam.h * film.ss,
        range: [focus - radius, focus + radius],
        focus,
        ortho: true,
    };
    let mut frame = Frame::new(&["rgb".to_owned()], view.w, view.h, film);
    frame.prepare_environment(view, style, film);
    let geometry: Vec<_> = m
        .meshes
        .iter()
        .enumerate()
        .map(|(mid, mesh)| Geometry {
            mesh,
            paint,
            positions: std::borrow::Cow::Borrowed(&points[mid]),
            normals: mesh
                .skin_normals(world)
                .into_iter()
                .map(|n| view.normal(n))
                .collect(),
            mid,
            offset: 0,
            winding: mesh.winding(world),
        })
        .collect();
    let ground = points
        .iter()
        .flatten()
        .map(|p| p.1)
        .fold(f64::INFINITY, f64::min);
    draw(
        &mut frame, &geometry, view, style, film, cam.center, radius, ground,
    );
    frame.resolve(film, view, frame_index, &geometry, style);
    frame.images.pop().unwrap().1
}
pub fn batch_path(j: &J, folder: &Path, id: &str) -> PathBuf {
    if j["frame"] != J::Null {
        folder.join("sheets").join(format!("{id}.png"))
    } else if j["format"].s().ok() == Some("png_seq") {
        folder.join("sheets").join(id)
    } else {
        folder.join("video").join(format!("{id}.mp4"))
    }
}
fn path(out: &Path, name: &str, i: usize) -> R<PathBuf> {
    Ok(if i == 0 {
        out.into()
    } else {
        out.with_file_name(format!(
            "{}_{}.{}",
            out.file_stem().ok_or("invalid output")?.to_string_lossy(),
            name,
            out.extension()
                .ok_or("missing output extension")?
                .to_string_lossy()
        ))
    })
}
pub fn products(out: &Path, j: &J, result: &J) -> R<Vec<PathBuf>> {
    let mut paths = vec![];
    if j["frame"] == J::Null && j["format"].s().ok() == Some("png_seq") {
        let start = j["start_frame"].opt_u(0)?;
        for f in start..start + result["frames"].u()? {
            for pass in result["passes"].items()? {
                paths.push(out.join(format!("{}_{f:04}.png", pass.s()?)))
            }
        }
    } else {
        for (i, n) in result["passes"].items()?.iter().enumerate() {
            paths.push(path(out, n.s()?, i)?)
        }
    }
    for field in ["camera_track", "light_track"] {
        if let Ok(p) = result[field].s() {
            paths.push(PathBuf::from(p));
        }
    }
    Ok(paths)
}
struct Movie {
    child: Child,
    out: Option<Output>,
}
impl Drop for Movie {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Movie {
    fn open(p: &Path, j: &J, w: usize, h: usize, fps: f64, audio: bool, codec: &[&str]) -> R<Self> {
        let out = Output::new(p)?;
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-nostdin",
            "-v",
            "error",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            &format!("{w}x{h}"),
            "-r",
            &fps.to_string(),
            "-i",
            "pipe:0",
        ]);
        if audio && let Ok(file) = j["audio"].s() {
            cmd.args([
                "-itsoffset",
                &j["audio_offset_s"].opt_f(0.)?.to_string(),
                "-i",
                file,
                "-map",
                "0:v",
                "-map",
                "1:a:0",
                "-af",
                "apad",
                "-shortest",
                "-c:a",
                "aac",
            ]);
        } else {
            cmd.arg("-an");
        }
        cmd.args(["-filter_threads", "1", "-c:v"]).args(codec);
        if codec[0] == "libx264" {
            cmd.args(["-tune", "zerolatency"]);
        }
        let child = cmd
            .args(["-threads", "1", "-pix_fmt", "yuv420p", "-f", "mp4", "-y"])
            .arg(&out.tmp)
            .stdin(Stdio::piped())
            .spawn()?;
        let movie = Self {
            child,
            out: Some(out),
        };
        crate::system::encoder(&movie.child)?;
        Ok(movie)
    }
}
pub fn tracks_only(j: &J) -> bool {
    j["passes"].items().is_ok_and(|p| p.is_empty())
}

fn track_vec(v: V, unity: bool) -> V {
    if unity { V(v.0, v.1, -v.2) } else { v }
}
impl View {
    fn basis(self) -> M {
        M([self.right, self.up, self.back], V::default())
    }
    fn track(self, frame: usize, time: f64, unity: bool) -> J {
        let mut q = self.basis().decomp().q.a();
        if unity {
            q[2] = -q[2];
            q[3] = -q[3];
        }
        let v = |x| nums(track_vec(x, unity).a());
        let mut row = obj([
            ("frame", num(frame)),
            ("time_s", J::Num(time)),
            ("pos", v(self.eye)),
            ("target", v(self.target)),
            ("up", v(self.up)),
            ("rot_quat", nums(q)),
            ("fov_deg", J::Num(self.fov)),
            ("shake_offset", v(self.shake)),
        ]);
        if self.ortho {
            row["projection"] = st("ortho");
            row["ortho_scale"] = J::Num(self.h as f64 / self.focal);
        }
        row
    }
}
fn light_track(l: Lights, frame: usize, time: f64, unity: bool) -> J {
    let mut row = obj([
        ("frame", num(frame)),
        ("time_s", J::Num(time)),
        ("ambient", nums(l.ambient.a())),
        ("exposure", J::Num(l.exposure)),
    ]);
    for (i, [dir, color, intensity]) in LIGHT_FIELDS.iter().copied().enumerate() {
        row[dir] = nums(track_vec(l.dir[i], unity).a());
        row[color] = nums(l.color[i].a());
        row[intensity] = J::Num(l.intensity[i]);
    }
    row
}
pub fn dimensions(j: &J) -> R<(usize, usize)> {
    let s = j["size"].opt_u(512)?;
    let w = j["width"].opt_u(s)?;
    let h = j["height"].opt_u(s)?;
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return fail("shot dimensions out of range");
    }
    crate::render_types::dimensions(w, h)?;
    Ok((w, h))
}
pub fn execute(j: &J, load: impl Fn(&Path) -> R<Arc<Model>>) -> R<J> {
    let j = crate::film::apply_look_preset(j)?;
    let j = j.as_ref();
    let (w, h) = dimensions(j)?;
    let names: Vec<String> = if j["passes"] == J::Null {
        vec!["rgb".into()]
    } else {
        j["passes"]
            .items()?
            .iter()
            .map(|v| Ok(v.s()?.to_owned()))
            .collect::<R<_>>()?
    };
    if names.iter().any(|n| {
        !matches!(
            n.as_str(),
            "rgb" | "alpha" | "depth" | "mask" | "normal" | "pose2d"
        )
    }) {
        return fail("unknown shot pass");
    }
    if names
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != names.len()
    {
        return fail("shot needs distinct passes");
    }
    let zero = names.is_empty();
    let camera_keys = j["camera_keys"].list()?;
    let complete =
        |key: &J| key["target"] != J::Null && (key["pos"] != J::Null || key["distance"] != J::Null);
    let explicit_camera = (complete(&j["camera"])
        || (!camera_keys.is_empty() && camera_keys.iter().all(complete)))
        && std::iter::once(&j["camera"]).chain(camera_keys).all(|k| {
            k["projection"].s().ok() != Some("ortho")
                || k["ortho_scale"] != J::Null
                || j["camera"]["ortho_scale"] != J::Null
        });
    let film = if zero {
        Film::new(j, 1, 1)?
    } else {
        Film::new(j, w, h)?
    };
    let sw = w * film.ss;
    let sh = h * film.ss;
    let mut render_names = names.clone();
    if film.transparent && !names.iter().any(|n| n == "alpha") {
        render_names.push("alpha".into())
    }
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let mem_limit = crate::system::mem_budget_bytes();
    let mut glyph_budget = mem_limit;
    let chapters = j["chapters"]
        .list()?
        .iter()
        .map(|j| crate::text::Chapter::new(j, &mut glyph_budget))
        .collect::<R<Vec<_>>>()?;
    let mut actors = vec![];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut texture_budget = (mem_limit / 4).max(64 << 20);
    let mut budget = mem_limit - glyph_budget
        + if zero {
            0
        } else {
            film.working_bytes(w, h, &render_names)
        };
    for a in std::iter::once(j)
        .filter(|j| j["model"] != J::Null)
        .chain(j["actors"].list()?)
    {
        let src = Path::new(a["model"].s()?);
        let model = if zero && explicit_camera {
            Arc::new(Model::rig(src)?)
        } else {
            load(src)?
        };
        let timeline = crate::shot_beats::Timeline::new(a, &model)?;
        let physics = crate::physics::Physics::new(a, &model)?;
        budget += model.footprint()
            + model
                .meshes
                .iter()
                .map(|m| m.verts.len() * 96)
                .sum::<usize>();
        if budget > mem_limit {
            return fail("shot exceeds working memory estimate");
        }
        let paint = if !zero && j["appearance"].s().unwrap_or("material") == "material" {
            {
                let material =
                    Materials::load_budget(&model, j, texture_budget.min(mem_limit - budget))?;
                texture_budget -= material.texture_bytes();
                Some(material)
            }
        } else {
            None
        };
        budget += paint.as_ref().map_or(0, |p| {
            p.footprint()
                + model
                    .meshes
                    .iter()
                    .enumerate()
                    .filter(|(id, _)| p.is_blend(*id))
                    .map(|(_, m)| m.triangles.len() * std::mem::size_of::<(f64, usize, usize)>())
                    .sum::<usize>()
        });
        if budget > mem_limit {
            return fail("shot textures exceed working memory estimate");
        }
        if !(zero && explicit_camera) {
            let world = model.world(&model.rest);
            for mesh in &model.meshes {
                for p in mesh.skin(&world) {
                    timeline.bounds(p, &mut lo, &mut hi);
                }
            }
        } else {
            lo = [0.; 3];
            hi = [0.; 3];
        }
        let mut joints = std::collections::BTreeSet::new();
        if names.iter().any(|n| n == "pose2d") {
            for skin in model.doc["skins"].list()? {
                for j in skin["joints"].items()? {
                    let i = j.u()?;
                    if i >= model.names.len() {
                        return fail("invalid skeleton joint");
                    }
                    joints.insert(i);
                }
            }
        }
        let skeleton = joints
            .iter()
            .map(|&i| {
                (
                    i,
                    std::iter::successors(model.parent[i], |p| model.parent[*p])
                        .find(|p| joints.contains(p)),
                )
            })
            .collect();
        actors.push(Actor {
            skeleton,
            model,
            timeline,
            physics,
            snapshots: vec![],
            paint,
        });
    }
    if !lo[0].is_finite() {
        return fail("shot requires drawable actors");
    }
    let center = V::from(lo).lerp(hi.into(), 0.5);
    let radius = (V::from(hi) - center).len().max(0.01);
    let duration = actors
        .iter()
        .map(|a| a.timeline.duration())
        .fold(0., f64::max);
    let clock = crate::vfx::Clock::new(&j["hitstops"])?;
    let duration = clock.duration(duration);
    let single = j["frame"].u().ok();
    let start = single.unwrap_or(j["start_frame"].opt_u(0)?);
    let end = single.unwrap_or(j["end_frame"].opt_u((duration * fps).ceil() as usize)?);
    if end < start || end - start > 36000 {
        return fail("invalid shot frame range");
    }
    let out = Path::new(j["output"].s().unwrap_or(""));
    let seq = !zero && single.is_none() && j["format"].s().ok() == Some("png_seq");
    let video = !zero && single.is_none() && !seq;
    if video && film.transparent {
        return fail("transparent background requires PNG output");
    }
    for a in actors.iter().filter(|a| a.physics.active()) {
        budget = budget.saturating_add(a.physics.snapshot_bytes().saturating_mul(end - start + 1));
    }
    if budget > mem_limit {
        return fail("physics snapshots exceed working memory estimate");
    }
    let video_limit = mem_limit.saturating_add(40 << 20).max(320 << 20);
    if video && budget + names.len() * (w * h * 12 + (12 << 20)) > video_limit {
        return fail("video encoder working set exceeds budget; use png_seq or reduce dimensions");
    }
    if video && (w % 2 != 0 || h % 2 != 0) {
        return fail("MP4 needs even dimensions");
    }
    if !video && !zero && j["audio"] != J::Null {
        return fail("audio requires MP4");
    }
    let new_dir = seq && !out.exists();
    let paths = if seq {
        vec![]
    } else {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| path(out, n, i))
            .collect::<R<Vec<_>>>()?
    };
    if paths.iter().any(|p| p.exists()) {
        return fail("shot output already exists");
    }
    let codec = if video {
        crate::render_types::codec(j["codec"].s().unwrap_or("h264"))?
    } else {
        &[if zero { "none" } else { "png" }]
    };
    let tracking = &j["follow_actor"];
    let actor_index = tracking.u().ok().unwrap_or(tracking["actor"].opt_u(0)?);
    let tracked = actors
        .get(actor_index)
        .ok_or("invalid follow_actor index")?;
    let bone = tracking["bone"]
        .s()
        .or_else(|_| j["follow_bone"].s())
        .ok()
        .map(|n| tracked.model.id(n))
        .transpose()?;
    let following = *tracking != J::Null || bone.is_some();
    let legacy = bone.is_some() && *tracking == J::Null && j["follow_damping_s"] == J::Null;
    let damping = tracking["damping_s"].opt_f(j["follow_damping_s"].opt_f(0.15)?)?;
    if damping < 0. {
        return fail("negative follow damping");
    }
    let alpha = if damping == 0. {
        1.
    } else {
        -(-1. / (fps * damping)).exp_m1()
    };
    let mut axes = [true; 3];
    if tracking["axes"] != J::Null {
        let values = tracking["axes"].items()?;
        if values.len() != 3 {
            return fail("follow_actor axes needs three booleans");
        }
        for (a, v) in axes.iter_mut().zip(values) {
            *a = v.flag()?;
        }
    }
    let offset = if tracking["offset"] == J::Null {
        V::default()
    } else {
        tracking["offset"].numbers::<3>()?.into()
    };
    let resolve_bone = |actor: usize, name: Option<&str>| -> R<Option<usize>> {
        let a = actors.get(actor).ok_or("attachment actor out of range")?;
        name.map(|n| a.model.id(n)).transpose()
    };
    let dof = &j["dof"];
    let focus = if dof["focus_actor"] != J::Null || dof["focus_bone"] != J::Null {
        let id = dof["focus_actor"].opt_u(0)?;
        Some((id, resolve_bone(id, dof["focus_bone"].s().ok())?))
    } else {
        None
    };
    let mut remaining = mem_limit - budget;
    let mut effects = crate::vfx::Effects::new(j, start, end, fps, &mut remaining, resolve_bone)?;
    if video && mem_limit - remaining + names.len() * (w * h * 12 + (12 << 20)) > video_limit {
        return fail("VFX and encoder exceed working memory estimate");
    }
    for (id, a) in actors.iter_mut().enumerate() {
        let mut requests = (0..effects.points.len())
            .filter(|&i| effects.points[i].actor == id)
            .collect::<Vec<_>>();
        requests.sort_unstable_by(|&i, &j| effects.points[i].t.total_cmp(&effects.points[j].t));
        let active = a.physics.active();
        if active {
            a.snapshots.reserve_exact(end - start + 1)
        }
        let mut next = requests.into_iter().peekable();
        let mut frame = if active { Some(start) } else { None };
        let mut tick = 0usize;
        while frame.is_some() || next.peek().is_some() {
            crate::tick()?;
            let ft = frame.map_or(f64::INFINITY, |f| f as f64 / fps);
            let pt = next.peek().map_or(f64::INFINITY, |&i| effects.points[i].t);
            let t = ft.min(pt);
            let actor_time = clock.at(t);
            if active {
                let last = (actor_time * 120. + 1e-10).floor() as usize;
                while tick <= last {
                    crate::tick()?;
                    let time = tick as f64 * crate::physics::DT;
                    let (world, place) = a.timeline.at(&a.model, time);
                    a.physics.advance(time, &world, place);
                    tick += 1;
                }
            }
            if pt == t {
                let (mut world, place) = a.timeline.at(&a.model, actor_time);
                if active {
                    a.physics.pose(&a.physics.snapshot(), &mut world, place);
                }
                while let Some(&i) = next.peek() {
                    let req = &mut effects.points[i];
                    if req.t != t {
                        break;
                    }
                    req.pos = place.pt(req.bone.map_or(req.offset, |b| world[b].pt(req.offset)));
                    next.next();
                }
            }
            if ft == t {
                a.snapshots.push(a.physics.snapshot());
                frame = frame.filter(|&f| f < end).map(|f| f + 1);
            }
        }
    }
    effects.simulate(start, end, fps)?;
    let keys = j["light_keys"].list()?;
    for field in ["camera_keys", "light_keys"] {
        let mut previous = None;
        for key in j[field].list()? {
            let frame = key["frame"].u()?;
            if previous.is_some_and(|p| p >= frame) {
                return fail(&format!("{field} frames must increase"));
            }
            previous = Some(frame);
        }
    }
    let space = j["track_space"].s().unwrap_or("gltf");
    let unity = match space {
        "unity" => true,
        "gltf" => false,
        _ => return fail("track_space must be gltf or unity"),
    };
    let mut tracks = Vec::new();
    for (field, name) in [
        ("camera_out", "camera_track"),
        ("light_track_out", "light_track"),
    ] {
        if let Ok(p) = j[field].s() {
            let mut file = Output::new(Path::new(p))?;
            write!(file.file, "{{\"space\":\"{space}\",\"fps\":{fps},")?;
            if field == "camera_out" {
                write!(file.file, "\"width\":{w},\"height\":{h},")?;
            }
            write!(file.file, "\"frames\":[")?;
            tracks.push((name, file));
        }
    }
    let style = Style::from(j, true);
    let local = LocalLights::parse(j)?;
    let resolved_lights = |f: usize| {
        let mut poses = std::collections::BTreeMap::new();
        local.resolve(f, |index, bone| {
            let actor = actors.get(index).ok_or("light attach_actor out of range")?;
            let (world, place) = poses
                .entry(index)
                .or_insert_with(|| actor.timeline.at(&actor.model, clock.at(f as f64 / fps)));
            if let Some(bone) = bone {
                let id = actor.model.id(bone)?;
                Ok(place.mul(world[id]))
            } else {
                Ok(*place)
            }
        })
    };
    let mut views = Vec::with_capacity(end - start + 1);
    let mut fov_range = [f64::INFINITY, f64::NEG_INFINITY];
    let tracked = &actors[actor_index];
    let position = |f: usize| {
        let (world, place) = tracked
            .timeline
            .at(&tracked.model, clock.at(f as f64 / fps));
        place.pt(bone.map_or(V::default(), |id| world[id].1))
    };
    let origin = if following { position(0) } else { V::default() };
    let follow_reference = if *tracking != J::Null {
        camera(j, 0, center, radius, V::default(), sw, sh)?.target
    } else {
        origin
    };
    let mut damped = origin;
    for f in (if following && !legacy { 0 } else { start })..=end {
        crate::system::check_canceled()?;
        let follow = if legacy {
            (position(f.saturating_sub(1)) + position(f) * 2. + position(f.saturating_add(1)))
                * 0.25
                - origin
        } else if following {
            damped = damped.lerp(position(f), alpha);
            let delta = (damped - follow_reference).a();
            V::from(std::array::from_fn(|k| if axes[k] { delta[k] } else { 0. })) + offset
        } else {
            V::default()
        };
        if f < start {
            continue;
        }
        let mut view = camera(j, f, center, radius, follow, sw, sh)?;

        if let Some((id, bone)) = focus {
            let a = &actors[id];
            let (mut world, place) = a.timeline.at(&a.model, clock.at(f as f64 / fps));
            if let Some(state) = a.snapshots.get(f - start) {
                a.physics.pose(state, &mut world, place);
            }
            view.focus = view
                .space(place.pt(bone.map_or(V::default(), |id| world[id].1)))
                .2
                .max(NEAR);
        }
        let rig = Lights::preset(style, film.exposure, view.basis(), film.pbr).evaluate(keys, f)?;
        if !keys.is_empty() {
            view.lights = Some(rig);
        }
        for (name, file) in &mut tracks {
            let time = f as f64 / fps;
            let row = if *name == "camera_track" {
                view.track(f, time, unity)
            } else {
                let mut row = light_track(rig, f, time, unity);
                LocalLights::write_track(&resolved_lights(f)?, &mut row, unity);
                row
            };
            write!(
                file.file,
                "{}{}",
                if f == start { "" } else { "," },
                row.dump()
            )?;
        }
        fov_range = [fov_range[0].min(view.fov), fov_range[1].max(view.fov)];
        views.push(view);
    }
    let mut track_result = obj([]);
    let mut staged_tracks = vec![];
    for (name, mut file) in tracks {
        write!(file.file, "]}}")?;
        track_result[name] = st(&file.path.to_string_lossy());
        file.file.flush()?;
        staged_tracks.push(file.into_sealed());
    }
    if j["camera_out"] != J::Null {
        track_result["camera_summary"] = obj([
            ("start_pos", nums(track_vec(views[0].eye, unity).a())),
            (
                "end_pos",
                nums(track_vec(views.last().unwrap().eye, unity).a()),
            ),
            ("fov_range", nums(fov_range)),
        ]);
    }
    let mut movies = vec![];
    if video {
        for (i, p) in paths.iter().enumerate() {
            movies.push(Movie::open(p, j, w, h, fps, i == 0, codec)?)
        }
    }
    if seq {
        fs::create_dir_all(out)?;
    }
    let mut files = vec![];
    let mut publish_s = 0.;
    let png_write_us = std::sync::atomic::AtomicU64::new(0);
    let render = (|| -> R<()> {
        let mut pending = Vec::new();
        let count = end - start + 1;
        if !zero {
            let render_frame = |i: usize| -> R<Frame> {
                let f = start + i;
                let time = f as f64 / fps;
                let view = views[i];
                let mut frame = Frame::new(&render_names, sw, sh, &film);
                frame.prepare_environment(view, style, &film);
                frame.local = resolved_lights(f)?;
                let mut geometry = vec![];
                let mut node_offset = 0;
                for a in &actors {
                    let (mut world, place) = a.timeline.at(&a.model, clock.at(time));
                    let state = a.snapshots.get(i);
                    if let Some(state) = state {
                        a.physics.pose(state, &mut world, place);
                    }
                    if names.iter().any(|n| n != "pose2d") {
                        for (mid, mesh) in a.model.meshes.iter().enumerate() {
                            let mut positions = mesh
                                .skin(&world)
                                .into_iter()
                                .map(|p| place.pt(p))
                                .collect::<Vec<_>>();
                            if let Some(state) = state {
                                a.physics.cloth(state, mid, &world, place, &mut positions);
                            }
                            let normals = mesh
                                .skin_normals(&world)
                                .into_iter()
                                .map(|n| view.normal(place.normal(n)))
                                .collect::<Vec<_>>();
                            geometry.push(Geometry {
                                mesh,
                                paint: a.paint.as_ref(),
                                positions: positions.into(),
                                normals,
                                mid,
                                offset: node_offset,
                                winding: place.winding() * mesh.winding(&world),
                            });
                        }
                    }
                    frame.pose(a, &world, place, view);
                    node_offset += a.model.names.len()
                }
                if !geometry.is_empty() {
                    draw(
                        &mut frame, &geometry, view, style, &film, center, radius, lo[1],
                    )
                }
                effects.draw(i, time, view.right, view.up, |quad, sprite| {
                    frame.effect_quad(quad, sprite, view)
                });
                frame.resolve(&film, view, f, &geometry, style);
                if !chapters.is_empty() {
                    for (name, image) in &mut frame.images {
                        if name == "rgb" || (film.transparent && name == "alpha") {
                            for chapter in &chapters {
                                chapter.paint(image, time, name == "alpha");
                            }
                        }
                    }
                }
                Ok(frame)
            };
            let frame_workspace = (film.working_bytes(w, h, &render_names)
                + actors
                    .iter()
                    .map(|a| {
                        a.model
                            .meshes
                            .iter()
                            .map(|m| m.verts.len() * 96)
                            .sum::<usize>()
                    })
                    .sum::<usize>())
            .max(1);
            if seq {
                let completed = std::sync::Mutex::new(0);
                for handles in crate::parallel::collect(count, frame_workspace, |i| {
                    let images = render_frame(i)?.images;
                    let begin = std::time::Instant::now();
                    let alpha = images
                        .iter()
                        .find(|(n, _)| film.transparent && n == "alpha")
                        .map(|(_, img)| img);
                    let mut handles = Vec::new();
                    for (name, image) in images.iter().take(names.len()) {
                        let p = out.join(format!("{name}_{:04}.png", start + i));
                        handles.push(
                            image
                                .staged(&p, alpha.filter(|_| name == "rgb"))?
                                .seal_buffered()?,
                        );
                    }
                    png_write_us.fetch_add(
                        begin.elapsed().as_micros() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    let mut done = completed.lock().unwrap();
                    *done += 1;
                    crate::system::progress(*done, count);
                    Ok(handles)
                })? {
                    pending.extend(handles);
                }
            } else {
                crate::parallel::ordered(count, frame_workspace, render_frame, |index, frame| {
                    crate::system::check_canceled()?;
                    let alpha = if film.transparent {
                        Some(&frame.images.iter().find(|(n, _)| n == "alpha").unwrap().1)
                    } else {
                        None
                    };
                    let mut still_passes = Vec::new();
                    for (i, (name, image)) in frame.images.iter().take(names.len()).enumerate() {
                        if video {
                            movies[i]
                                .child
                                .stdin
                                .as_mut()
                                .ok_or("encoder closed")?
                                .write_all(&image.rgb)?
                        } else {
                            let output =
                                image.staged(&paths[i], alpha.filter(|_| name == "rgb"))?;
                            if single.is_some() && names.len() > 1 {
                                still_passes.push(output);
                            } else {
                                pending.push(output.seal()?);
                            }
                        }
                    }
                    // Issue independent durability barriers together after writing every AOV.
                    if !still_passes.is_empty() {
                        std::thread::scope(|scope| -> R<()> {
                            let flushes = still_passes
                                .into_iter()
                                .map(|out| scope.spawn(move || out.seal()))
                                .collect::<Vec<_>>();
                            for flush in flushes {
                                pending
                                    .push(flush.join().map_err(|_| "PNG flush worker panicked")??);
                            }
                            Ok(())
                        })?;
                    }
                    crate::system::progress(index + 1, count);
                    Ok(())
                })?;
            }
        }
        for m in &mut movies {
            drop(m.child.stdin.take());
            if !m.child.wait()?.success() {
                return fail("shot encoding failed; check codec and audio availability");
            }
        }
        for m in &mut movies {
            let o = m.out.take().unwrap();
            let p = o.path.clone();
            o.finish()?;
            files.push(p)
        }
        let publish_start = std::time::Instant::now();
        for image in pending.into_iter().chain(staged_tracks) {
            let path = image.path.clone();
            image.publish()?;
            files.push(path);
        }
        publish_s = publish_start.elapsed().as_secs_f64();
        Ok(())
    })();
    if let Err(e) = render {
        for p in files {
            let _ = fs::remove_file(p);
        }
        if new_dir {
            let _ = fs::remove_dir(out);
        }
        return Err(e);
    }
    let mut result = obj([
        ("frames", num(end - start + 1)),
        ("encoder", st(codec[0])),
        ("width", num(w)),
        ("height", num(h)),
        ("passes", arr(names.iter().map(|n| st(n)))),
        (
            "outputs",
            if seq {
                arr([st(&out.to_string_lossy())])
            } else {
                arr(paths.iter().map(|p| st(&p.to_string_lossy())))
            },
        ),
    ]);
    if seq {
        crate::system::png_times(png_write_us.into_inner() as f64 / 1e6, publish_s);
    }
    for (k, v) in track_result.obj()? {
        result[k.as_str()] = v.clone();
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn animated_ortho_scale() -> R<()> {
        let j=parse(br#"{"camera":{"projection":"ortho","distance":4},"camera_keys":[{"frame":0,"ortho_scale":2},{"frame":10,"ortho_scale":4}]}"#)?;
        let view = camera(&j, 5, V::default(), 1., V::default(), 120, 90)?;
        assert!(view.ortho);
        assert_eq!(view.focal, 30.);
        assert_eq!(view.project(V(0., 1., 2.)).1, 15.);
        Ok(())
    }
    #[test]
    fn unity_handedness_conversion() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[3,4,5],"target":[-2,1,0],"up":[0.2,1,0]}}"#)?;
        let v = camera(&j, 0, V::default(), 1., V::default(), 320, 240)?;
        let row = v.track(0, 0., true);
        assert_eq!(row["pos"].numbers::<3>()?, [3., 4., -5.]);
        let q = Q::from(row["rot_quat"].numbers::<4>()?);
        assert!((q.rot(V(0., 0., 1.)) - track_vec(-v.back, true)).len() < 1e-10);
        assert!((q.rot(V::Y) - track_vec(v.up, true)).len() < 1e-10);
        Ok(())
    }

    #[test]
    fn ssr_reflects_bright_source_onto_glossy_floor() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[0,1,3],"target":[0,1,0]},"ssr":0.9,"quality":"fast","tonemap":true}"#)?;
        let film = Film::new(&j, 16, 16)?;
        let view = camera(&j, 0, V::default(), 5., V::default(), 16, 16)?;
        let mut frame = Frame::new(&["rgb".into()], 16, 16, &film);
        for y in 0..16 {
            for x in 0..16 {
                let i = y * 16 + x;
                if y < 12 {
                    frame.z[i] = 1.0 / 6.0;
                    frame.hdr[i] = [3.0, 6.0, 4.0];
                    frame.normals[i] = [0, 0, 127];
                    frame.ssr_surf[i] = [240, 10];
                } else {
                    let floor_d = view.focal / (y as f64 + 0.5 - 8.0);
                    frame.z[i] = (1.0 / floor_d) as f32;
                    frame.hdr[i] = [0.0, 0.0, 0.0];
                    frame.normals[i] = [0, 127, 0];
                    frame.ssr_surf[i] = [10, 140];
                }
            }
        }
        frame.add_screen_space_reflections(view, &film, 16, 16, 1);
        let floor_px = frame.hdr[13 * 16 + 8];
        assert!(floor_px[0] > 0.1 && floor_px[1] > 0.2, "got {floor_px:?}");
        Ok(())
    }

    #[test]
    fn ssgi_bounces_green_floor_onto_matte_wall() -> R<()> {
        let j = parse(br#"{"camera":{"pos":[0,1,3],"target":[0,1,0]},"ssgi":1.0,"quality":"fast","tonemap":true}"#)?;
        let film = Film::new(&j, 16, 16)?;
        let view = camera(&j, 0, V::default(), 5., V::default(), 16, 16)?;
        let mut frame = Frame::new(&["rgb".into()], 16, 16, &film);
        for y in 0..16 {
            for x in 0..16 {
                let i = y * 16 + x;
                if y < 10 {
                    frame.z[i] = 1.0 / 3.5;
                    frame.hdr[i] = [0.0, 0.0, 0.0];
                    frame.normals[i] = [0, 0, 127];
                    frame.albedo[i] = [220, 220, 220];
                } else {
                    frame.z[i] = 1.0 / 3.2;
                    frame.hdr[i] = [0.0, 4.0, 0.0];
                    frame.normals[i] = [0, 127, 0];
                    frame.albedo[i] = [180, 180, 180];
                }
            }
        }
        frame.add_screen_space_gi(view, &film, 16, 16, 1);
        let wall_px = frame.hdr[8 * 16 + 8];
        assert!(wall_px[1] > 0.04 && wall_px[0] == 0.0, "got {wall_px:?}");
        Ok(())
    }

    #[test]
    fn parallel_opaque_visibility_raster_matches_reference_mesh() -> R<()> {
        let j = parse(
            br#"{
            "camera":{"pos":[0,1.2,3.5],"target":[0,0.8,0]},
            "quality":"balanced",
            "floor":false,
            "tonemap_mode":"agx",
            "ssr":0.5,
            "ssgi":0.4,
            "point_lights":[{"pos":[0.3,2.0,1.5],"color":[0.8,1.0,0.9],"intensity":2.5,"range":6.0}]
        }"#,
        )?;
        let film = Film::new(&j, 64, 48)?;
        let view = camera(&j, 0, V::default(), 5., V::default(), 64, 48)?;
        let mesh = crate::model::Mesh {
            targets: vec![],
            defaults: vec![],
            material: None,
            double_sided: false,
            uv: vec![],
            node: 0,
            verts: vec![
                V(-1.5, 0., -1.5),
                V(1.5, 0., -1.5),
                V(1.5, 0., 1.5),
                V(-1.5, 0., 1.5),
                V(-0.4, 0., 0.),
                V(0.4, 0., 0.),
                V(0.0, 1.3, 0.),
            ],
            normals: vec![
                V::Y,
                V::Y,
                V::Y,
                V::Y,
                V(0., 0., 1.),
                V(0., 0., 1.),
                V(0., 0., 1.),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3], [4, 5, 6]],
            weights: vec![],
            binds: vec![],
        };
        let geom = [Geometry {
            mesh: &mesh,
            paint: None,
            positions: std::borrow::Cow::Borrowed(&mesh.verts),
            normals: mesh.normals.clone(),
            mid: 0,
            offset: 0,
            winding: 1.,
        }];

        let local = LocalLights::parse(&j)?.resolve(0, |_, _| unreachable!())?;
        let mut seq_frame = Frame::new(&["rgb".into()], view.w, view.h, &film);
        seq_frame.prepare_environment(view, Style::legacy(), &film);
        seq_frame.local = local.clone();
        seq_frame.mesh(
            geom[0].mesh,
            &mesh.triangles,
            None,
            &geom[0].positions,
            &geom[0].normals,
            view,
            Style::legacy(),
            0,
            1.,
            0,
            0.,
            3.,
            &film,
            None,
        );
        seq_frame.resolve(&film, view, 0, &geom, Style::legacy());

        let mut par_frame = Frame::new(&["rgb".into()], view.w, view.h, &film);
        par_frame.prepare_environment(view, Style::legacy(), &film);
        par_frame.local = local;
        draw(
            &mut par_frame,
            &geom,
            view,
            Style::legacy(),
            &film,
            V::default(),
            3.,
            0.,
        );
        par_frame.resolve(&film, view, 0, &geom, Style::legacy());

        let seq_rgb = &seq_frame
            .images
            .iter()
            .find(|(n, _)| n == "rgb")
            .unwrap()
            .1
            .rgb;
        let par_rgb = &par_frame
            .images
            .iter()
            .find(|(n, _)| n == "rgb")
            .unwrap()
            .1
            .rgb;
        assert_eq!(seq_rgb, par_rgb);
        Ok(())
    }
}

fn build_hdr_mips(src: &[[f32; 3]], w: usize, h: usize) -> Vec<(usize, usize, Vec<[f32; 3]>)> {
    let mut mips = Vec::with_capacity(4);
    mips.push((w, h, src.to_vec()));
    for _ in 0..3 {
        let (sw, sh, prev) = mips.last().unwrap();
        if *sw <= 1 && *sh <= 1 {
            break;
        }
        let dw = (*sw).div_ceil(2);
        let dh = (*sh).div_ceil(2);
        let mut down = vec![[0.0_f32; 3]; dw * dh];
        for y in 0..dh {
            for x in 0..dw {
                let mut sum = [0.0_f32; 3];
                let mut cnt = 0.0_f32;
                for sy in 2 * y..(2 * y + 2).min(*sh) {
                    for sx in 2 * x..(2 * x + 2).min(*sw) {
                        let c = prev[sy * *sw + sx];
                        for k in 0..3 {
                            sum[k] += c[k];
                        }
                        cnt += 1.0;
                    }
                }
                down[y * dw + x] = sum.map(|v| v / cnt.max(1.0));
            }
        }
        mips.push((dw, dh, down));
    }
    mips
}

fn sample_mip(mips: &[(usize, usize, Vec<[f32; 3]>)], level: f64, fx: f64, fy: f64) -> [f32; 3] {
    let (w0, h0, _) = mips[0];
    let u = ((fx + 0.5) / w0.max(1) as f64).clamp(0.0, 1.0);
    let v = ((fy + 0.5) / h0.max(1) as f64).clamp(0.0, 1.0);
    let sample_lvl = |idx: usize| -> [f32; 3] {
        let &(mw, mh, ref buf) = &mips[idx];
        let x = (u * mw as f64 - 0.5).clamp(0.0, (mw - 1) as f64);
        let y = (v * mh as f64 - 0.5).clamp(0.0, (mh - 1) as f64);
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(mw - 1);
        let y1 = (y0 + 1).min(mh - 1);
        let tx = (x - x0 as f64) as f32;
        let ty = (y - y0 as f64) as f32;
        let c00 = buf[y0 * mw + x0];
        let c10 = buf[y0 * mw + x1];
        let c01 = buf[y1 * mw + x0];
        let c11 = buf[y1 * mw + x1];
        std::array::from_fn(|k| {
            (c00[k] * (1.0 - tx) + c10[k] * tx) * (1.0 - ty)
                + (c01[k] * (1.0 - tx) + c11[k] * tx) * ty
        })
    };
    let max_idx = mips.len() - 1;
    let l0 = (level.floor() as usize).min(max_idx);
    let l1 = (l0 + 1).min(max_idx);
    if l0 == l1 {
        return sample_lvl(l0);
    }
    let frac = (level - l0 as f64).clamp(0.0, 1.0) as f32;
    let a = sample_lvl(l0);
    let b = sample_lvl(l1);
    std::array::from_fn(|k| a[k] * (1.0 - frac) + b[k] * frac)
}
