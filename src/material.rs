use crate::render_types::{Environment, Lights, LocalLight, Style};
use crate::{R, fail, json::*, math::V, model::Model};
mod procedural;
pub(crate) use procedural::fbm;
use procedural::{Finish, Rule};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::{Command, Stdio},
};

pub(crate) struct Texture {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}
impl Texture {
    fn decode(bytes: &[u8], limit: usize) -> R<Self> {
        let mut child = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-max_pixels",
                "16777216",
                "-i",
                "pipe:0",
                "-frames:v",
                "1",
                "-filter_threads",
                "1",
                "-vf",
                &format!(
                    "scale='min({limit},iw)':'min({limit},ih)':force_original_aspect_ratio=decrease"
                ),
                "-pix_fmt",
                "rgba",
                "-threads",
                "1",
                "-c:v",
                "pam",
                "-f",
                "image2pipe",
                "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let result = (|| -> R<Vec<u8>> {
            crate::system::encoder(&child)?;
            let mut input = child.stdin.take().ok_or("texture input pipe")?;
            let output = child.stdout.take().ok_or("texture output pipe")?;
            std::thread::scope(|scope| -> R<_> {
                let send = scope.spawn(move || input.write_all(bytes));
                let mut pam = Vec::new();
                output
                    .take((limit * limit * 4 + 1024) as u64)
                    .read_to_end(&mut pam)?;
                send.join().map_err(|_| "texture input failed")??;
                Ok(pam)
            })
        })();
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        let pam = result?;
        if !status.success() {
            return fail(
                "material image decoding failed; check image encoding or use appearance=clay",
            );
        }
        let end = pam
            .windows(7)
            .position(|w| w == b"ENDHDR\n")
            .ok_or("invalid PAM texture header")?
            + 7;
        let header = std::str::from_utf8(&pam[..end])?;
        let dim = |name: &str| -> R<usize> {
            Ok(header
                .lines()
                .find_map(|s| s.strip_prefix(name))
                .ok_or("missing texture dimension")?
                .parse()?)
        };
        let (w, h) = (dim("WIDTH ")?, dim("HEIGHT ")?);
        if !(1..=limit).contains(&w) || !(1..=limit).contains(&h) || pam.len() - end != w * h * 4 {
            return fail("invalid RGBA texture dimensions");
        }
        Ok(Self {
            w,
            h,
            rgba: pam[end..].to_vec(),
        })
    }
}
#[derive(Clone, Copy)]
struct Map {
    image: usize,
    wrap: [usize; 2],
    uv: usize,
}
struct Paint {
    finish: Option<Finish>,
    blend: bool,
    factor: [f64; 4],
    legacy: [f64; 4],
    maps: [Option<Map>; 5],
    uv: Vec<Vec<[f64; 2]>>,
    cut: f64,
    metallic: f64,
    rough: f64,
    emission: [f64; 3],
    scale: f64,
    strength: f64,
}
impl Texture {
    pub(crate) fn sprite(path: &std::path::Path, limit: usize, budget: &mut usize) -> R<Self> {
        let scratch = 2 * (4 * limit * limit + 1024);
        let available = budget
            .checked_sub(scratch)
            .ok_or("VFX texture exceeds working memory estimate")?;
        let bytes = crate::buffers::read_file(path, available.min(64 << 20) as u64)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.get(12..16) != Some(b"IHDR")
            || bytes.len() < 33
        {
            return fail("VFX texture must be a PNG");
        }
        // PAM always has four channels. Preserve the input mask semantics, including PNG tRNS.
        let mut alpha = matches!(bytes[25], 4 | 6);
        let mut chunks = &bytes[8..];
        while !alpha && chunks.len() >= 12 {
            match &chunks[4..8] {
                b"tRNS" => alpha = true,
                b"IDAT" => break,
                _ => {}
            }
            let size = u32::from_be_bytes(chunks[..4].try_into()?) as usize;
            chunks = chunks.get(size + 12..).ok_or("invalid PNG chunk length")?;
        }
        let mut tex = Self::decode(&bytes, limit)?;
        if !alpha {
            let linear = srgb_table();
            for pixel in tex.rgba.chunks_exact_mut(4) {
                let luminance = 0.2126 * linear[pixel[0] as usize]
                    + 0.7152 * linear[pixel[1] as usize]
                    + 0.0722 * linear[pixel[2] as usize];
                pixel[3] = (255. * luminance).round() as u8;
            }
        }
        *budget -= tex.rgba.len();
        Ok(tex)
    }
    pub(crate) fn sprite_sample(&self, u: f64, v: f64) -> [f64; 4] {
        self.sample([u, v], [33071; 2], true)
    }
    fn sample(&self, coords: [f64; 2], wrap: [usize; 2], srgb: bool) -> [f64; 4] {
        let axis = |i: usize, n: usize| {
            let u = match wrap[i] {
                33071 => coords[i].clamp(0., 1.),
                33648 => 1. - (coords[i].rem_euclid(2.) - 1.).abs(),
                _ => coords[i] - coords[i].floor(),
            };
            let x = u * n as f64 - 0.5;
            let index = |k: isize| {
                if wrap[i] == 10497 {
                    if k < 0 {
                        n - 1
                    } else if k as usize >= n {
                        0
                    } else {
                        k as usize
                    }
                } else {
                    k.clamp(0, n as isize - 1) as usize
                }
            };
            (
                index(x.floor() as isize),
                index(x.floor() as isize + 1),
                x - x.floor(),
            )
        };
        let (x, u, s) = axis(0, self.w);
        let (y, v, t) = axis(1, self.h);
        let linear = srgb_table();
        std::array::from_fn(|c| {
            let at = |i, j| {
                let b: u8 = self.rgba[4 * (self.w * j + i) + c];
                if srgb && c < 3 {
                    linear[b as usize]
                } else {
                    b as f64 / 255.
                }
            };
            (at(x, y) * (1. - s) + at(u, y) * s) * (1. - t)
                + (at(x, v) * (1. - s) + at(u, v) * s) * t
        })
    }
}
fn srgb_table() -> &'static [f64; 256] {
    static LINEAR: std::sync::OnceLock<[f64; 256]> = std::sync::OnceLock::new();
    LINEAR.get_or_init(|| std::array::from_fn(|i| decode(i as f64 / 255.)))
}
pub(crate) fn decode(x: f64) -> f64 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(x: f64) -> f64 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
}
pub fn display(x: f64, tone: bool) -> u8 {
    let y = if tone {
        (x * (2.51 * x + 0.03) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0., 1.)
    } else {
        x.clamp(0., 1.)
    };
    (encode(y) * 255.).round() as u8
}
pub struct Surface {
    pub base: [f64; 3],
    pub rough: f64,
    pub metal: f64,
    pub ao: f64,
    pub emission: [f64; 3],
    pub n: V,
    pub dielectric: f64,
    sheen: f64,
}
impl Surface {
    pub fn clay() -> Self {
        Self {
            base: [0.74, 0.65, 0.49],
            rough: 0.75,
            metal: 0.,
            ao: 1.,
            emission: [0.; 3],
            n: V(0., 0., 1.),
            dielectric: 0.04,
            sheen: 0.,
        }
    }
    pub fn shade(
        &self,
        p: V,
        n: V,
        eye: V,
        key: V,
        visibility: f64,
        style: Style,
        lights: Option<Lights>,
        local: &[LocalLight],
        local_shadows: &[Option<crate::shadow::LocalShadow>],
        environment: &Environment,
    ) -> [f32; 3] {
        let nv = n.dot(eye).clamp(0.001, 1.);
        let mut nl = n.dot(key).max(0.);
        if style.shading == "toon" || style.lighting == "toon" {
            nl = (nl * 4.).round() / 4.
        }
        let fill = lights
            .map_or(V::default(), |l| {
                let mut fill = V::default();
                for i in 1..3 {
                    let mut dot = n.dot(l.dir[i]).max(0.);
                    if style.shading == "toon" || style.lighting == "toon" {
                        dot = (dot * 4.).round() / 4.;
                    }
                    fill = fill + l.color[i] * (dot * l.intensity[i]);
                }
                fill
            })
            .a();
        let reflection = n * (2. * nv) - eye;
        let h = (eye + key).unit();
        let nh = n.dot(h).max(0.);
        let a2 = self.rough.max(0.08).powi(4);
        let d = a2 / (1. + nh * nh * (a2 - 1.)).max(0.00001).powi(2);
        let env = environment.sample(reflection, self.rough).a();
        let f0 = self
            .base
            .map(|base| self.dielectric + (base - self.dielectric) * self.metal);
        let grazing = (1. - nv).powi(5);
        let rough_a = self.rough.max(0.08).powi(2);
        let mut local_rgb = [0.; 3];
        for (li, light) in local.iter().enumerate() {
            let Some((l, l_spec, radiance, spec_norm)) =
                light.incident_surface(p, reflection, rough_a)
            else {
                continue;
            };
            let nl = n.dot(l);
            if nl <= 0. {
                continue;
            }
            let vis = local_shadows
                .get(li)
                .and_then(|s| s.as_ref())
                .map_or(1., |s| s.visibility(p, n));
            if vis <= 0. {
                continue;
            }
            let h = (eye + l_spec).unit();
            let nh = n.dot(h).max(0.);
            let nl_spec = n.dot(l_spec).max(0.01);
            let spec = spec_norm * a2
                / ((1. - nh * nh + nh * nh * a2).max(1e-8).powi(2)
                    * 4.
                    * (nv + nl_spec - nv * nl_spec).max(0.03));
            let fh = (1. - eye.dot(h).clamp(0., 1.)).powi(5);
            for i in 0..3 {
                let f = f0[i] + (1. - f0[i]) * fh;
                local_rgb[i] += vis
                    * radiance.a()[i]
                    * (nl * (self.base[i] * (1. - self.metal) * (1. - f) + self.sheen * grazing)
                        + nl_spec * f * spec);
            }
        }
        std::array::from_fn(|i| {
            let fres = f0[i] + (1. - f0[i]) * grazing;
            let ambient = (0.17 + 0.16 * (1. + n.1))
                * self.ao
                * if style.lighting == "dramatic" {
                    0.45
                } else {
                    1.
                };
            let ambient_gain = lights.map_or(1., |l| {
                l.ambient.a()[i] / crate::render_types::Lights::pbr_ambient(style)
            });
            let direct =
                visibility * nl * lights.map_or(1., |l| l.intensity[0] / 1.6 * l.color[0].a()[i]);
            (self.base[i] * (1. - self.metal) * (ambient * ambient_gain + direct * 1.6 + fill[i])
                + fres * (env[i] * self.ao + direct * d / (4. * (nv + nl - nv * nl).max(0.03)))
                + self.sheen * grazing * (ambient * ambient_gain + direct)
                + local_rgb[i]
                + self.emission[i]) as f32
        })
    }
}
pub struct Materials {
    paints: Vec<Paint>,
    images: BTreeMap<usize, Texture>,
}
impl Materials {
    pub fn validate_overrides(j: &J) -> R<()> {
        Rule::parse(j).map(|_| ())
    }
    pub fn procedural(&self, id: usize, p: V, surface: &mut Surface, n: &mut V) -> bool {
        if let Some(finish) = &self.paints[id].finish {
            finish.apply(surface, p, n);
            return true;
        }
        false
    }
    pub fn load(m: &Model, j: &J) -> R<Self> {
        Self::load_budget(m, j, 64 << 20)
    }
    pub fn load_budget(m: &Model, j: &J, remaining: usize) -> R<Self> {
        let limit = j["texture_max"].opt_u(512)?;
        crate::validate::texture_limit(limit)?;
        let mut bytes_used = 0;
        let mut images = BTreeMap::new();
        let mut sources = BTreeMap::new();
        let mut paints = vec![];
        let rules = Rule::parse(j)?;
        for mesh in &m.meshes {
            let mat = if let Some(id) = mesh.material {
                m.doc["materials"]
                    .items()?
                    .get(id)
                    .ok_or("invalid material index")?
            } else {
                &J::Null
            };
            let pbr = &mat["pbrMetallicRoughness"];
            let factor = pbr["baseColorFactor"].numbers::<4>().unwrap_or([1.; 4]);
            let mut legacy = factor;
            for v in &mut legacy[..3] {
                *v = if *v <= 0.0031308 {
                    12.92 * *v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                }
            }
            let mut uv = vec![];
            let mut sets = vec![];
            let mut maps = [None; 5];
            let advanced = crate::film::hdr_options(j)
                || j["lighting"].s().is_ok_and(|s| s != "legacy")
                || j["exposure"] != J::Null
                || j["tonemap"] == J::Bool(true)
                || matches!(j["quality"].s(), Ok("balanced" | "high"));
            for (slot, info) in [
                &pbr["baseColorTexture"],
                &mat["normalTexture"],
                &pbr["metallicRoughnessTexture"],
                &mat["occlusionTexture"],
                &mat["emissiveTexture"],
            ]
            .into_iter()
            .enumerate()
            {
                if *info == J::Null || (slot != 0 && !advanced) {
                    continue;
                }
                let tex = info["index"].u()?;
                let mut wrap = [10497; 2];
                let t = m.doc["textures"]
                    .items()?
                    .get(tex)
                    .ok_or("invalid texture index")?;
                let id = t["source"].u()?;
                if let Some(s) = t["sampler"]
                    .u()
                    .ok()
                    .and_then(|i| m.doc["samplers"].items().ok()?.get(i))
                {
                    wrap = [s["wrapS"].opt_u(10497)?, s["wrapT"].opt_u(10497)?]
                }
                if !sources.contains_key(&id) {
                    if sources.len() >= 32 {
                        return fail("start texture budget exceeds 32 images; use appearance=clay");
                    }
                    let img = m.doc["images"]
                        .items()?
                        .get(id)
                        .ok_or("invalid image index")?;
                    let view = m.doc["bufferViews"]
                        .items()?
                        .get(img["bufferView"].u()?)
                        .ok_or("invalid texture buffer view")?;
                    let offset = view["byteOffset"].opt_u(0)?;
                    let bytes = m
                        .bin
                        .get(
                            offset
                                ..offset
                                    .checked_add(view["byteLength"].u()?)
                                    .ok_or("texture size overflow")?,
                        )
                        .ok_or("short texture buffer")?;
                    sources.insert(id, bytes);
                }
                let set = info["texCoord"].opt_u(0)?;
                let index = if let Some(i) = sets.iter().position(|&x| x == set) {
                    i
                } else {
                    let acc = mesh
                        .uv
                        .iter()
                        .find(|p| p.0 == set)
                        .ok_or("texture missing TEXCOORD attribute")?
                        .1;
                    uv.push(m.uv(acc, mesh.verts.len())?);
                    sets.push(set);
                    sets.len() - 1
                };
                maps[slot] = Some(Map {
                    image: id,
                    wrap,
                    uv: index,
                });
            }
            let cut = match mat["alphaMode"].s().unwrap_or("OPAQUE") {
                "MASK" => mat["alphaCutoff"].opt_f(0.5)?,
                _ => 0.,
            };
            paints.push(Paint {
                finish: if rules.is_empty() {
                    None
                } else {
                    let mesh_name = m.doc["nodes"]
                        .items()?
                        .get(mesh.node)
                        .and_then(|n| n["mesh"].u().ok())
                        .and_then(|i| m.doc["meshes"].items().ok()?.get(i))
                        .and_then(|m| m["name"].s().ok())
                        .unwrap_or("");
                    Finish::matched(
                        &rules,
                        [
                            mat["name"].s().unwrap_or(""),
                            &m.names[mesh.node],
                            mesh_name,
                        ],
                    )?
                },
                blend: mat["alphaMode"].s().ok() == Some("BLEND"),
                factor,
                legacy,
                maps,
                scale: mat["normalTexture"]["scale"].opt_f(1.)?,
                strength: mat["occlusionTexture"]["strength"].opt_f(1.)?,
                uv,
                cut,
                metallic: pbr["metallicFactor"].opt_f(1.)?,
                rough: pbr["roughnessFactor"].opt_f(1.)?,
                emission: mat["emissiveFactor"].numbers().unwrap_or([0.; 3]),
            })
        }
        let sources = sources.into_iter().collect::<Vec<_>>();
        let mut cursor = 0;
        while cursor < sources.len() {
            let capacity = (remaining - bytes_used) / (4 * limit * limit);
            if capacity == 0 {
                return Err(
                    format!("decoded textures exceed {} MiB", (remaining >> 20).max(64)).into(),
                );
            }
            let count = capacity
                .min(crate::system::threads())
                .min(sources.len() - cursor);
            crate::parallel::ordered(
                count,
                limit * limit * 4 + 12_000_000,
                |i| Texture::decode(sources[cursor + i].1, limit),
                |i, t| {
                    bytes_used += t.rgba.len();
                    images.insert(sources[cursor + i].0, t);
                    Ok(())
                },
            )?;
            cursor += count;
        }
        Ok(Self { paints, images })
    }
    pub fn lit(&self, id: usize, c: [u8; 3], highlight: f64) -> [u8; 3] {
        let m = &self.paints[id];
        let gloss = highlight.clamp(0., 1.).powf(4. + 28. * (1. - m.rough))
            * (0.04 + 0.5 * m.metallic)
            * (1. - 0.8 * m.rough);
        std::array::from_fn(|i| {
            (c[i] as f64 + 255. * (m.emission[i] + gloss)).clamp(0., 255.) as u8
        })
    }
    pub fn footprint(&self) -> usize {
        self.images.values().map(|i| i.rgba.len()).sum::<usize>()
            + self
                .paints
                .iter()
                .map(|p| p.uv.iter().map(|v| v.len() * 16).sum::<usize>())
                .sum::<usize>()
    }
    pub fn texture_bytes(&self) -> usize {
        self.images.values().map(|t| t.rgba.len()).sum()
    }
    pub fn count(&self) -> usize {
        self.images.len()
    }
    pub fn pixel(&self, id: usize, tri: [usize; 3], v: f64, q: f64, shade: f64) -> Option<[u8; 3]> {
        self.pixel_rgba(id, tri, v, q, shade).map(|(rgb, _)| rgb)
    }
    pub fn is_blend(&self, id: usize) -> bool {
        self.paints[id].blend
    }
    pub fn surface_alpha(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> f64 {
        let p = &self.paints[id];
        (self.sample(p, 0, tri, v, q, false)[3] * p.factor[3]).clamp(0., 1.)
    }
    pub fn pixel_rgba(
        &self,
        id: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        shade: f64,
    ) -> Option<([u8; 3], f64)> {
        let p = &self.paints[id];
        let c = self.sample(p, 0, tri, v, q, false);
        if c[3] * p.factor[3] < p.cut {
            return None;
        }
        Some((
            std::array::from_fn(|i| {
                (shade * c[i] * 255. * p.legacy[i]).round().clamp(0., 255.) as u8
            }),
            (c[3] * p.factor[3]).clamp(0., 1.),
        ))
    }
    fn sample(
        &self,
        p: &Paint,
        slot: usize,
        tri: [usize; 3],
        v: f64,
        q: f64,
        srgb: bool,
    ) -> [f64; 4] {
        let Some(map) = p.maps[slot] else {
            return [1.; 4];
        };
        let [a, b, c] = tri.map(|i| p.uv[map.uv][i]);
        self.images[&map.image].sample(
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * v + (c[i] - a[i]) * q),
            map.wrap,
            srgb,
        )
    }
    pub fn alpha_test(&self, id: usize) -> bool {
        self.paints[id].cut > 0.
    }
    pub fn opaque(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> bool {
        let p = &self.paints[id];
        p.cut == 0. || self.sample(p, 0, tri, v, q, false)[3] * p.factor[3] >= p.cut
    }
    pub fn emits(&self, id: usize) -> bool {
        let p = &self.paints[id];
        p.finish
            .as_ref()
            .and_then(|f| f.emission)
            .unwrap_or(p.emission)
            .iter()
            .any(|&v| v > 0.)
    }
    pub fn emission(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> [f64; 3] {
        let p = &self.paints[id];
        if let Some(rgb) = p.finish.as_ref().and_then(|f| f.emission) {
            return rgb;
        }
        let rgb = self.sample(p, 4, tri, v, q, true);
        std::array::from_fn(|i| rgb[i] * p.emission[i])
    }
    pub fn basis(&self, id: usize, tri: [usize; 3], xyz: [V; 3]) -> Option<(V, V)> {
        let p = &self.paints[id];
        let uv = &p.uv[p.maps[1]?.uv];
        let [a, b, c] = tri.map(|i| uv[i]);
        let (u, v, s, t) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
        let det = u * t - v * s;
        if det.abs() < 1e-12 {
            return None;
        }
        let e = xyz[1] - xyz[0];
        let f = xyz[2] - xyz[0];
        Some(((e * t - f * v) * (1. / det), (f * u - e * s) * (1. / det)))
    }
    pub fn surface(&self, id: usize, tri: [usize; 3], v: f64, q: f64) -> Option<Surface> {
        let p = &self.paints[id];
        let base = self.sample(p, 0, tri, v, q, true);
        if base[3] * p.factor[3] < p.cut {
            return None;
        }
        let mr = self.sample(p, 2, tri, v, q, false);
        let n = if p.maps[1].is_some() {
            let c = self.sample(p, 1, tri, v, q, false);
            V(
                (2. * c[0] - 1.) * p.scale,
                (2. * c[1] - 1.) * p.scale,
                2. * c[2] - 1.,
            )
        } else {
            V(0., 0., 1.)
        };
        Some(Surface {
            base: std::array::from_fn(|i| base[i] * p.factor[i]),
            rough: mr[1] * p.rough,
            metal: mr[2] * p.metallic,
            emission: self.emission(id, tri, v, q),
            ao: 1. + p.strength * (self.sample(p, 3, tri, v, q, false)[0] - 1.),
            n,
            dielectric: 0.04,
            sheen: 0.,
        })
    }
}

// Shared edges belong to one triangle so a translucent quad has no doubly painted seam.
pub fn includes_edge(dx: f64, dy: f64, area: f64) -> bool {
    if dy == 0. {
        (dx > 0.) == (area > 0.)
    } else {
        (dy < 0.) == (area > 0.)
    }
}
pub fn over(dst: &mut [u8], src: [u8; 3], alpha: f64) {
    for (dst, src) in dst.iter_mut().zip(src) {
        *dst = (src as f64 * alpha + *dst as f64 * (1. - alpha)).round() as u8;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translucent_over() {
        let mut d = [0, 100, 200];
        over(&mut d, [240, 90, 0], 0.25);
        assert_eq!(d, [60, 98, 150]);
    }
    #[test]
    fn bilinear_wrap_and_color_space() {
        let tex = Texture {
            w: 2,
            h: 1,
            rgba: vec![64, 0, 0, 255, 192, 0, 0, 255],
        };
        let sample = |u, wrap, linear| tex.sample([u, 0.5], [wrap, 10497], linear)[0];
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-10, "{a} vs {b}");
        near(sample(0.0, 10497, false), 128. / 255.);
        near(sample(-0.1, 33071, false), 64. / 255.);
        near(sample(1.1, 33071, false), 192. / 255.);
        near(sample(1.25, 33648, false), 192. / 255.);
        near(sample(-0.25, 33648, false), 64. / 255.);
        near(sample(-0.25, 10497, false), 192. / 255.);
        near(
            sample(0.5, 10497, true),
            (decode(64. / 255.) + decode(192. / 255.)) * 0.5,
        );
    }
}
