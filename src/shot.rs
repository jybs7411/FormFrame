use crate::{
    Output, R, fail,
    film::Film,
    image::Image,
    json::*,
    material::{Materials, Surface},
    math::*,
    model::Model,
    render_types::{Environment, LIGHT_FIELDS, Lights, LocalLights, Style},
    shadow::Shadow,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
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
    environment: Option<crate::render_types::Environment>,
    z: Vec<f32>,
    normals: Vec<[i8; 3]>,
}
impl Frame {
    fn new(names: &[String], w: usize, h: usize, film: &Film) -> Self {
        let hdr = if film.pbr && names.iter().any(|n| n == "rgb") {
            film.hdr_backdrop(w, h)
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
            hdr,
            has_emitter: false,
            emission: Vec::new(),
            local: Vec::new(),
            environment: None,
            normals: if film.ao { vec![[0; 3]; w * h] } else { vec![] },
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
                        if !blend && film.ao {
                            let n = if normal.2 < 0. { -normal } else { normal };
                            self.normals[i] = n.a().map(|v| (127. * v).round() as i8)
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
        let use_ao = film.ao && !self.normals.is_empty();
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
            let mut normals = if film.ao { vec![[0; 3]; w * h] } else { vec![] };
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
            if film.ao {
                crate::parallel::rows(&mut normals, w, |y, row| {
                    for (x, n) in row.iter_mut().enumerate() {
                        *n = self.normals[closest(samples(y * w + x))];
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
    let shadows = if film.shadow > 0 {
        let mut map = Shadow::new(
            film.shadow,
            view.key(),
            geometry.iter().flat_map(|g| g.positions.iter().copied()),
            view.shadow_region(),
        );
        for g in geometry {
            if g.paint.is_some_and(|p| p.is_blend(g.mid)) {
                continue;
            }
            map.caster(&g.positions, &g.mesh.triangles, g.paint, g.mid)
        }
        Some(map)
    } else {
        None
    };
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
    let mut raster = |g: &Geometry, triangles: &[[usize; 3]]| {
        frame.mesh(
            g.mesh,
            triangles,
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
        )
    };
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
            raster(g, &g.mesh.triangles);
        }
    }
    blended.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (i, (_, index, k)) in blended.into_iter().enumerate() {
        if i % 256 == 0 && crate::tick().is_err() {
            return;
        }
        let g = &geometry[index];
        raster(g, &g.mesh.triangles[k..=k]);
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
}
