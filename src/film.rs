use crate::{R, fail, image::Image, json::*, math::V};
use std::{
    borrow::Cow,
    process::{Command, Stdio},
};

#[derive(Clone, Copy)]
struct Sky {
    horizon: Option<[u8; 3]>,
    horizon_y: f64,
    clouds: f64,
    stars: f64,
    seed: f64,
}
fn sky_hash(x: i32, y: i32) -> f64 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    h ^= h >> 15;
    h = h.wrapping_mul(0xc2b2_ae3d);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f64 / 16_777_215.0
}
fn sky_noise(u: f64, v: f64) -> f64 {
    let (xi, yi) = (u.floor() as i32, v.floor() as i32);
    let (fx, fy) = (u - u.floor(), v - v.floor());
    let (ux, uy) = (fx * fx * (3. - 2. * fx), fy * fy * (3. - 2. * fy));
    let a = sky_hash(xi, yi) + (sky_hash(xi + 1, yi) - sky_hash(xi, yi)) * ux;
    let b = sky_hash(xi, yi + 1) + (sky_hash(xi + 1, yi + 1) - sky_hash(xi, yi + 1)) * ux;
    a + (b - a) * uy
}
fn sky_fbm4(mut u: f64, mut v: f64) -> f64 {
    let (mut sum, mut amp) = (0., 0.52);
    for _ in 0..4 {
        sum += amp * sky_noise(u, v);
        let nu = u * 1.98 - v * 0.42 + 1.7;
        let nv = u * 0.42 + v * 1.98 - 2.3;
        u = nu;
        v = nv;
        amp *= 0.5;
    }
    sum
}
pub struct Film {
    pub ss: usize,
    pub shadow: usize,
    pub ao: bool,
    ao_strength: f64,
    contact: bool,
    pub floor: bool,
    pub floor_y: Option<f64>,
    pub pbr: bool,
    pub tone: bool,
    agx: bool,
    pub exposure: f64,
    pub transparent: bool,
    pub ssr: Option<f64>,
    pub ssgi: Option<f64>,
    ca: Option<f64>,
    sharpen: Option<f64>,
    gradient: Option<[[u8; 3]; 2]>,
    sky: Option<Sky>,
    background: Option<Image>,
    fog: Option<([u8; 3], f64, f64, f64)>,
    bloom: Option<(f64, f64, usize)>,
    dof: Option<(Option<f64>, f64)>,
    balance: Option<[[f32; 3]; 3]>,
    vignette: Option<[f32; 3]>,
    grain: Option<[f32; 2]>,
}
fn flag(j: &J, default: bool) -> R<bool> {
    if *j == J::Null { Ok(default) } else { j.flag() }
}
fn color(j: &J) -> R<[u8; 3]> {
    let c = j.numbers::<3>()?;
    if c.iter().any(|x| !(0.0..=255.).contains(x)) {
        return fail("background/fog RGB range 0..255");
    }
    Ok(c.map(|x| x.round() as u8))
}
pub fn hdr_options(j: &J) -> bool {
    [
        "look_preset",
        "tonemap_mode",
        "color_balance",
        "grain",
        "vignette",
        "material_overrides",
        "point_lights",
        "spot_lights",
    ]
    .iter()
    .any(|&k| j[k] != J::Null)
        || j["contact_shadows"] == J::Bool(true)
        || !matches!(j["ssr"], J::Null | J::Bool(false))
        || !matches!(j["ssgi"], J::Null | J::Bool(false))
        || !matches!(j["bloom"], J::Null | J::Bool(false))
        || j["light_keys"].list().is_ok_and(|keys| {
            keys.iter()
                .any(|k| k["point_lights"] != J::Null || k["spot_lights"] != J::Null)
        })
}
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
impl Film {
    pub fn new(j: &J, w: usize, h: usize) -> R<Self> {
        let j = apply_look_preset(j)?;
        let j = j.as_ref();
        let quality = j["quality"].s().unwrap_or("fast");
        let enhanced = matches!(quality, "balanced" | "high");
        if !matches!(quality, "fast" | "high" | "balanced") {
            return fail("unknown quality preset");
        }
        let high = quality == "high";
        let ss = j["ssaa"].opt_u(if high { 2 } else { 1 })?;
        if !matches!(ss, 1 | 2) {
            return fail("ssaa must be 1 or 2");
        }
        crate::render_types::dimensions(w * ss, h * ss)?;
        let shadows = flag(&j["shadows"], enhanced)?;
        let lighting = j["lighting"]
            .s()
            .unwrap_or(if enhanced { "studio" } else { "legacy" });
        let agx = match j["tonemap_mode"].s().unwrap_or("aces") {
            "aces" => false,
            "agx" => true,
            _ => return fail("unknown tonemap_mode"),
        };
        let advanced = hdr_options(j);
        let tone = flag(&j["tonemap"], lighting != "legacy" || advanced)?;
        let contact = flag(&j["contact_shadows"], high && shadows)?;
        let pbr = tone || lighting != "legacy" || j["exposure"] != J::Null || advanced;
        let exposure = j["exposure"].opt_f(1.)?;
        if exposure < 0. {
            return fail("exposure must be nonnegative");
        }
        let mut gradient = None;
        let mut sky = None;
        let mut background = None;
        let mut transparent = false;
        match if crate::shot::tracks_only(j) {
            &J::Null
        } else {
            &j["background"]
        } {
            J::Null => (),
            J::Str(s) if s == "transparent" => {
                transparent = true;
                gradient = Some([[0; 3]; 2])
            }
            c @ J::Arr(_) => gradient = Some([color(c)?; 2]),
            b @ J::Obj(_) if b["image"] != J::Null => {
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
                        b["image"].s()?,
                        "-frames:v",
                        "1",
                        "-filter_threads",
                        "1",
                        "-vf",
                        &format!("crop=w='max(1,min(iw,ih*{w}/{h}))':h='max(1,min(ih,iw*{h}/{w}))':exact=1,scale={w}:{h}"),
                        "-threads",
                        "1",
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "pipe:1",
                    ])
                    .stdout(Stdio::piped())
                    .spawn()?;
                if let Err(e) = crate::system::encoder(&child) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
                let out = child.wait_with_output()?;
                if !out.status.success() || out.stdout.len() != w * h * 3 {
                    return fail("background image decode failed");
                }
                background = Some(Image {
                    w,
                    h,
                    rgb: out.stdout,
                });
            }
            b @ J::Obj(_) => {
                gradient = Some([color(&b["top"])?, color(&b["bottom"])?]);
                let horizon = if b["horizon"] != J::Null {
                    Some(color(&b["horizon"])?)
                } else {
                    None
                };
                let horizon_y = b["horizon_y"].opt_f(0.62)?;
                let clouds = b["clouds"].opt_f(0.0)?;
                let stars = b["stars"].opt_f(0.0)?;
                let seed = b["seed"].opt_f(0.0)?;
                if !(0.0..=1.).contains(&horizon_y)
                    || !(0.0..=1.).contains(&clouds)
                    || !(0.0..=1.).contains(&stars)
                    || !seed.is_finite()
                {
                    return fail("invalid sky parameters");
                }
                if horizon.is_some() || clouds > 0. || stars > 0. {
                    sky = Some(Sky {
                        horizon,
                        horizon_y,
                        clouds,
                        stars,
                        seed,
                    });
                }
            }
            _ => return fail("invalid background"),
        }
        let fog = if j["fog"] != J::Null {
            let f = &j["fog"];
            let a = f["start"].f()?;
            let b = f["end"].f()?;
            let density = f["density"].opt_f(0.0)?;
            if b <= a || !(0.0..=8.).contains(&density) {
                return fail("fog end must exceed start and density 0..=8");
            }
            Some((color(&f["color"])?, a, b, density))
        } else {
            None
        };
        let bloom = match &j["bloom"] {
            J::Null if !high => None,
            J::Bool(false) => None,
            b => {
                let r = b["radius"].opt_u(6)?;
                let t = b["threshold"].opt_f(0.85)?;
                let i = b["intensity"].opt_f(if *b == J::Null { 0.14 } else { 0.35 })?;
                if !(1..=64).contains(&r) || t < 0. || i < 0. {
                    return fail("invalid bloom radius, threshold or intensity");
                }
                Some((t, i, r))
            }
        };
        let dof = if j["dof"] != J::Null {
            let d = &j["dof"];
            let focus = if d["focus_actor"] != J::Null || d["focus_bone"] != J::Null {
                None
            } else {
                d["focus_distance"].f().ok()
            };
            let aperture = d["aperture"].opt_f(2.)?;
            if focus.is_some_and(|v| v <= 0.) || aperture < 0. {
                return fail("invalid focus distance or aperture");
            }
            Some((focus, aperture))
        } else {
            None
        };
        let balance = if j["color_balance"] != J::Null {
            let mut b = [[1.; 3]; 3];
            for (i, key) in ["lift", "gamma", "gain"].iter().enumerate() {
                let v = &j["color_balance"][key];
                if *v != J::Null {
                    b[i] = v.numbers::<3>()?.map(|c| c as f32);
                }
                if b[i]
                    .iter()
                    .any(|&c| !c.is_finite() || c < 0. || (i == 1 && c == 0.))
                {
                    return fail("invalid color_balance value");
                }
            }
            Some(b)
        } else {
            None
        };
        let ao_strength = j["ao_strength"].opt_f(1.)?;
        if !(0.0..=3.).contains(&ao_strength) {
            return fail("ao_strength must be 0..=3");
        }
        let ssr = match &j["ssr"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(0.75),
            J::Num(v) => {
                if !(0.0..=1.).contains(v) {
                    return fail("ssr must be 0..=1");
                }
                if *v == 0. { None } else { Some(*v) }
            }
            _ => return fail("invalid ssr value"),
        };
        let ssgi = match &j["ssgi"] {
            J::Null | J::Bool(false) => None,
            J::Bool(true) => Some(0.75),
            J::Num(v) => {
                if !(0.0..=2.).contains(v) {
                    return fail("ssgi must be 0..=2");
                }
                if *v == 0. { None } else { Some(*v) }
            }
            _ => return fail("invalid ssgi value"),
        };
        let ca = match &j["chromatic_aberration"] {
            J::Null => None,
            J::Num(v) => {
                if !(0.0..=5.).contains(v) {
                    return fail("chromatic_aberration must be 0..=5");
                }
                if *v == 0. { None } else { Some(*v) }
            }
            _ => return fail("invalid chromatic_aberration value"),
        };
        let sharpen = match &j["sharpen"] {
            J::Null => None,
            J::Num(v) => {
                if !(0.0..=1.).contains(v) {
                    return fail("sharpen must be 0..=1");
                }
                if *v == 0. { None } else { Some(*v) }
            }
            _ => return fail("invalid sharpen value"),
        };
        let vignette = if j["vignette"] != J::Null {
            let v = &j["vignette"];
            let strength = if let J::Num(n) = v {
                *n
            } else {
                v["strength"].opt_f(0.3)?
            };
            let radius = v["radius"].opt_f(0.55)?;
            let softness = v["softness"].opt_f(0.45)?;
            if !(0.0..=1.).contains(&strength) || radius < 0. || softness <= 0. {
                return fail("invalid vignette strength, radius or softness");
            }
            Some([strength, radius, softness].map(|x| x as f32))
        } else {
            None
        };
        let grain = if j["grain"] != J::Null {
            let v = &j["grain"];
            let strength = v["strength"].opt_f(0.02)?;
            let size = v["size"].opt_f(1.)?;
            if !(0.0..=1.).contains(&strength) || size < 1. {
                return fail("invalid grain strength or size");
            }
            Some([strength as f32, size as f32])
        } else {
            None
        };
        Ok(Self {
            ss,
            shadow: if shadows {
                if high { 1024 } else { 512 }
            } else {
                0
            },
            ao: flag(&j["ssao"], high)?,
            ao_strength,
            contact,
            floor: flag(
                &j["floor"],
                shadows && matches!(j["lighting"].s().unwrap_or("studio"), "studio" | "dramatic"),
            )?,
            floor_y: j["floor_y"].f().ok(),
            pbr,
            tone,
            agx,
            exposure,
            transparent,
            ssr,
            ssgi,
            ca,
            sharpen,
            gradient,
            sky,
            background,
            fog,
            bloom,
            dof,
            balance,
            vignette,
            grain,
        })
    }
    pub fn working_bytes(&self, w: usize, h: usize, passes: &[String]) -> usize {
        let has_rgb = passes.iter().any(|p| p == "rgb");
        let has_n = self.ao || self.ssr.is_some() || self.ssgi.is_some();
        let mut channels = 4
            + 3 * usize::from(has_n)
            + 2 * usize::from(self.ssr.is_some())
            + 3 * usize::from(self.ssgi.is_some());
        for p in passes {
            channels += match p.as_str() {
                "rgb" if self.pbr => 12,
                "depth" | "alpha" => 1,
                _ => 3,
            }
        }
        let raster = channels * self.ss * self.ss + 10 * usize::from(self.ss > 1);
        let post = 7
            + 3 * passes.len()
            + if has_rgb {
                12 + 12 * usize::from(self.dof.is_some() || self.bloom.is_some())
                    + 12 * usize::from(self.occludes())
            } else {
                0
            };
        w * h * (raster.max(post) + 3 * usize::from(self.background.is_some()))
            + self.shadow * self.shadow * 4
    }
    pub fn occludes(&self) -> bool {
        self.ao || self.contact
    }
    fn tone_color(&self, rgb: [f32; 3]) -> [f32; 3] {
        if !self.tone {
            return rgb;
        }
        if self.agx {
            return agx(rgb);
        }
        rgb.map(|v| {
            let v = v.clamp(0., 1e15);
            (v * (2.51 * v + 0.03) / (v * (2.43 * v + 0.59) + 0.14)).clamp(0., 1.)
        })
    }

    fn background_rows(&self, w: usize, h: usize, mut put: impl FnMut(usize, [u8; 3])) {
        if let Some(sky) = self.sky {
            let [a, b] = self.gradient.unwrap_or([[42, 48, 57]; 2]);
            let hor = sky.horizon.unwrap_or(b);
            let inv_h = 1. / (h - 1).max(1) as f64;
            let inv_w = 1. / (w - 1).max(1) as f64;
            for y in 0..h {
                let ty = y as f64 * inv_h;
                let dh = ty - sky.horizon_y;
                let band = if dh < 0. { 0.24 } else { 0.18 };
                let h_glow = if sky.horizon.is_some() {
                    (-(dh / band).powi(2)).exp()
                } else {
                    0.
                };
                let fade_hor = ((sky.horizon_y - ty) / 0.14).clamp(0., 1.);
                let star_fade = ((sky.horizon_y - ty) / 0.35).clamp(0., 1.);
                let py = (sky.horizon_y + 0.08 - ty).max(0.04);
                for x in 0..w {
                    let tx = x as f64 * inv_w;
                    let mut rgb = std::array::from_fn(|k| {
                        let base = a[k] as f64 * (1. - ty) + b[k] as f64 * ty;
                        base * (1. - h_glow) + hor[k] as f64 * h_glow
                    });
                    let mut cloud_mask = 0.;
                    if sky.clouds > 0. && ty < sky.horizon_y + 0.08 {
                        let u = (tx - 0.5) / py * 1.15 + sky.seed;
                        let v = 0.72 / py + sky.seed * 0.63;
                        let warp_u = u + (sky_fbm4(u * 0.65, v * 0.65) - 0.5) * 0.85;
                        let warp_v = v + (sky_fbm4(u * 0.65 + 4.1, v * 0.65 - 3.2) - 0.5) * 0.85;
                        let n = sky_fbm4(warp_u, warp_v);
                        let thresh = 0.54 - sky.clouds * 0.20;
                        cloud_mask = ((n - thresh) / 0.28).clamp(0., 1.) * fade_hor;
                        let light_n = sky_fbm4(warp_u, warp_v + 0.18);
                        let under_glow = (0.45 + 0.75 * (n - light_n).max(0.) * 3.).clamp(0., 1.);
                        for k in 0..3 {
                            let dark = b[k] as f64 * 0.62 + 6.;
                            let lit = hor[k] as f64 * 1.15 + 14.;
                            let c_col = dark + (lit - dark) * under_glow;
                            rgb[k] =
                                rgb[k] * (1. - cloud_mask * 0.72) + c_col * (cloud_mask * 0.72);
                        }
                    }
                    if sky.stars > 0. && ty < sky.horizon_y - 0.04 {
                        let sx = (x / 2) as i32 + (sky.seed * 31.0) as i32;
                        let sy = (y / 2) as i32 + (sky.seed * 17.0) as i32;
                        let cell_r = sky_hash(sx * 3 + 11, sy * 5 - 7);
                        let sub_x = (x % 2) == ((cell_r * 13.0) as usize & 1);
                        let sub_y = (y % 2) == ((cell_r * 29.0) as usize & 1);
                        if sub_x && sub_y && cell_r > 1. - sky.stars * 0.014 {
                            let tw = ((cell_r - (1. - sky.stars * 0.014))
                                / (sky.stars * 0.014).max(1e-4))
                            .clamp(0., 1.)
                                * star_fade
                                * (1. - cloud_mask * 0.92);
                            let temp = sky_hash(sx + 97, sy - 41);
                            let star_rgb = [
                                (150. + 65. * temp) * tw,
                                (165. + 35. * temp) * tw,
                                (225. - 35. * temp) * tw,
                            ];
                            for k in 0..3 {
                                rgb[k] += star_rgb[k];
                            }
                        }
                    }
                    put(y * w + x, rgb.map(|v| v.clamp(0., 255.).round() as u8));
                }
            }
            return;
        }
        for y in 0..h {
            if let Some(b) = &self.background {
                let row = &b.rgb[y * b.h / h * b.w * 3..];
                for x in 0..w {
                    let k = x * b.w / w * 3;
                    put(y * w + x, [row[k], row[k + 1], row[k + 2]]);
                }
            } else {
                let [a, b] = self.gradient.unwrap_or([[42, 48, 57]; 2]);
                let t = y as f64 / (h - 1).max(1) as f64;
                let color = std::array::from_fn(|k| {
                    (a[k] as f64 * (1. - t) + b[k] as f64 * t).round() as u8
                });
                for x in 0..w {
                    put(y * w + x, color);
                }
            }
        }
    }
    pub fn backdrop(&self, img: &mut Image) {
        self.background_rows(img.w, img.h, |i, c| {
            img.rgb[3 * i..3 * i + 3].copy_from_slice(&c)
        });
    }
    pub fn hdr_backdrop(&self, w: usize, h: usize) -> Vec<[f32; 3]> {
        let mut hdr = vec![[0.; 3]; w * h];
        let linear = srgb_table();
        self.background_rows(w, h, |i, c| hdr[i] = c.map(|v| linear[v as usize]));
        hdr
    }
    pub fn environment_colors(&self) -> Option<[V; 2]> {
        if self.transparent {
            return None;
        }
        let linear = srgb_table();
        if let Some(ends) = self.gradient {
            return Some(ends.map(|rgb| rgb.map(|v| linear[v as usize] as f64).into()));
        }
        self.background.as_ref().map(|img| {
            [0, img.h - 1].map(|y| {
                let mut sum = [0.; 3];
                for x in 0..16 {
                    let i = 3 * (y * img.w + (2 * x + 1) * img.w / 32);
                    for k in 0..3 {
                        sum[k] += linear[img.rgb[i + k] as usize] as f64 / 16.;
                    }
                }
                sum.into()
            })
        })
    }

    pub fn post(
        &self,
        img: &mut Image,
        hdr: &mut Vec<[f32; 3]>,
        z: &[f32],
        normals: &[[i8; 3]],
        emission: &[[f32; 3]],
        view: FilmView,
    ) {
        let (w, h) = (img.w, img.h);
        if hdr.is_empty() {
            if !self.ao && self.fog.is_none() && self.bloom.is_none() && self.dof.is_none() {
                return;
            }
            let linear = srgb_table();
            *hdr = img
                .rgb
                .chunks_exact(3)
                .map(|c| [c[0], c[1], c[2]].map(|v| linear[v as usize]))
                .collect();
        }
        let fog = self
            .fog
            .map(|(c, a, b, density)| (c.map(|v| srgb_table()[v as usize]), a, b, density));
        if self.ao || self.contact || fog.is_some() {
            crate::parallel::rows(hdr, w, |y, row| {
                for (x, color) in row.iter_mut().enumerate() {
                    let i = y * w + x;
                    if z[i] <= 0. {
                        continue;
                    }
                    let d = 1. / z[i] as f64;
                    let mut visibility = 1.;
                    if self.ao && self.ao_strength > 0. {
                        let n = normals[i].map(|v| v as f64 / 127.);
                        let unit = if view.ortho {
                            1. / view.focal
                        } else {
                            d / view.focal
                        };
                        if (self.ao_strength - 1.).abs() < 1e-6 {
                            let radius = (w.min(h) as f64 * 0.013).clamp(2., 16.);
                            for (dx, dy) in [
                                (1., 0.),
                                (-0.75, 0.65),
                                (0.1, -0.92),
                                (0.46, 0.61),
                                (-0.56, -0.32),
                                (0.4, -0.24),
                                (-0.15, 0.32),
                                (-0.17, -0.12),
                            ] {
                                let dx = (radius * dx).round() as isize;
                                let dy = (radius * dy).round() as isize;
                                let (xx, yy) = (x as isize + dx, y as isize + dy);
                                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                    continue;
                                }
                                let iz = z[yy as usize * w + xx as usize];
                                if iz <= 0. {
                                    continue;
                                }
                                let dz = (d - 1. / iz as f64) / unit;
                                let length = (dx.pow(2) as f64 + dy.pow(2) as f64 + dz * dz)
                                    .sqrt()
                                    .max(0.01);
                                let facing =
                                    (n[0] * dx as f64 - n[1] * dy as f64 + n[2] * dz) / length;
                                visibility -= 0.085
                                    * (facing - 0.12).max(0.)
                                    * (1. - length / (radius * 4.)).max(0.);
                            }
                        } else {
                            let ign = (52.9829189_f64
                                * (0.06711056 * x as f64 + 0.00583715 * y as f64).fract())
                            .fract();
                            let (sin_a, cos_a) = (ign * std::f64::consts::TAU).sin_cos();
                            let r_near = (w.min(h) as f64 * 0.008).clamp(2., 10.);
                            let r_far = (w.min(h) as f64 * 0.026).clamp(5., 34.);
                            let taps = [
                                (r_near, 1., 0.),
                                (r_near, -0.5, 0.866),
                                (r_near, -0.5, -0.866),
                                (r_near, 0.35, 0.62),
                                (r_near, -0.68, -0.18),
                                (r_near, 0.22, -0.71),
                                (r_far, 0.92, 0.38),
                                (r_far, -0.78, 0.62),
                                (r_far, 0.14, -0.98),
                                (r_far, -0.45, -0.89),
                                (r_far, 0.64, -0.55),
                                (r_far, -0.95, -0.12),
                            ];
                            for (radius, ox, oy) in taps {
                                let rx = ox * cos_a - oy * sin_a;
                                let ry = ox * sin_a + oy * cos_a;
                                let dx = (radius * rx).round() as isize;
                                let dy = (radius * ry).round() as isize;
                                if dx == 0 && dy == 0 {
                                    continue;
                                }
                                let (xx, yy) = (x as isize + dx, y as isize + dy);
                                if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                    continue;
                                }
                                let iz = z[yy as usize * w + xx as usize];
                                if iz <= 0. {
                                    continue;
                                }
                                let dz = (d - 1. / iz as f64) / unit;
                                let length = (dx.pow(2) as f64 + dy.pow(2) as f64 + dz * dz)
                                    .sqrt()
                                    .max(0.01);
                                let facing =
                                    (n[0] * dx as f64 - n[1] * dy as f64 + n[2] * dz) / length;
                                visibility -= 0.055
                                    * self.ao_strength
                                    * (facing - 0.10).max(0.)
                                    * (1. - length / (radius * 4.)).max(0.);
                            }
                            visibility = visibility.clamp(0.14, 1.);
                        }
                    }
                    if self.contact && contact_hit(z, w, h, x, y, d, &view) {
                        visibility *= 0.72;
                    }
                    let (fog_rgb, t) = fog.map_or(([0.; 3], 0.), |(c, a, b, density)| {
                        let u = ((d - a) / (b - a)).clamp(0., 1.);
                        let f = if density > 0. {
                            (1. - (-u * density).exp()) / (1. - (-density).exp())
                        } else {
                            u
                        };
                        (c, f as f32)
                    });
                    let e = emission.get(i).copied().unwrap_or([0.; 3]);
                    for k in 0..3 {
                        color[k] = ((color[k] - e[k]).max(0.) * visibility as f32 + e[k])
                            * (1. - t)
                            + fog_rgb[k] * t;
                    }
                }
            });
        }
        if let Some((f, aperture)) = self.dof {
            let src = hdr.clone();
            let focus = f.unwrap_or(view.focus);
            crate::parallel::rows(hdr, w, |y, row| {
                for (x, pixel) in row.iter_mut().enumerate() {
                    let i = y * w + x;
                    let r = ((1. - focus * z[i] as f64).abs() * aperture)
                        .min(12.)
                        .round() as isize;
                    if r < 1 {
                        continue;
                    }
                    let mut sum = [0.; 3];
                    let mut count = 0;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let xx = x as isize + dx * r;
                            let yy = y as isize + dy * r;
                            if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                                continue;
                            }
                            let j = yy as usize * w + xx as usize;
                            if z[j] > z[i] * 1.1 + 0.0001 {
                                continue;
                            }
                            count += 1;
                            for k in 0..3 {
                                sum[k] += src[j][k];
                            }
                        }
                    }
                    *pixel = sum.map(|c| c / count as f32);
                }
            });
        }
        if let Some((threshold, intensity, radius)) = self.bloom
            && intensity > 0.
        {
            bloom(
                hdr,
                w,
                h,
                threshold as f32,
                intensity as f32,
                radius,
                |i, halo| {
                    if z[i] > 0. {
                        halo
                    } else {
                        self.tone_color(halo).map(|c| c * view.exposure as f32)
                    }
                },
            );
        }
        img.rgb.resize(w * h * 3, 0);
        crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
            for (x, dst) in row.chunks_exact_mut(3).enumerate() {
                let i = y * w + x;
                let mut c = hdr[i];
                // Backplates are already display-referred and their supplied RGB must round-trip.
                if z[i] > 0. {
                    c = self.tone_color(c);
                }
                if self.pbr && z[i] > 0. {
                    c = c.map(|v| v * view.exposure as f32);
                }
                if let Some([lift, gamma, gain]) = self.balance {
                    for k in 0..3 {
                        c[k] = (c[k] + (lift[k] - 1.) * (1. - c[k]))
                            .max(0.)
                            .powf(1. / gamma[k])
                            * gain[k];
                    }
                }
                if let Some([strength, radius, softness]) = self.vignette {
                    let dx = (2. * (x as f32 + 0.5) / w as f32) - 1.;
                    let dy = (2. * (y as f32 + 0.5) / h as f32) - 1.;
                    let t = ((0.5 * (dx * dx + dy * dy)).sqrt() - radius) / softness;
                    let t = t.clamp(0., 1.);
                    c = c.map(|v| v * (1. - strength * t * t * (3. - 2. * t)));
                }
                if let Some([strength, size]) = self.grain {
                    let mut h = (x as f32 / size) as u32
                        ^ ((y as f32 / size) as u32).wrapping_mul(0x85ebca6b)
                        ^ (view.frame as u32).wrapping_mul(0xc2b2ae35);
                    h ^= h >> 16;
                    h = h.wrapping_mul(0x7feb352d);
                    h ^= h >> 15;
                    h = h.wrapping_mul(0x846ca68b);
                    h ^= h >> 16;
                    let noise = (h as f32 / u32::MAX as f32 - 0.5) * strength;
                    c = c.map(|v| v + noise * v.max(0.).sqrt());
                }
                dst.copy_from_slice(&c.map(|v| crate::material::display(v as f64, false)));
            }
        });
        *hdr = Vec::new();
        if let Some(ca) = self.ca
            && ca > 0.
            && w > 1
            && h > 1
        {
            let src = img.rgb.clone();
            let sample = |fx: f64, fy: f64, ch: usize| -> u8 {
                let x = fx.clamp(0., (w - 1) as f64);
                let y = fy.clamp(0., (h - 1) as f64);
                let x0 = x.floor() as usize;
                let y0 = y.floor() as usize;
                let x1 = (x0 + 1).min(w - 1);
                let y1 = (y0 + 1).min(h - 1);
                let tx = x - x0 as f64;
                let ty = y - y0 as f64;
                let c00 = src[(y0 * w + x0) * 3 + ch] as f64;
                let c10 = src[(y0 * w + x1) * 3 + ch] as f64;
                let c01 = src[(y1 * w + x0) * 3 + ch] as f64;
                let c11 = src[(y1 * w + x1) * 3 + ch] as f64;
                let v =
                    (c00 * (1. - tx) + c10 * tx) * (1. - ty) + (c01 * (1. - tx) + c11 * tx) * ty;
                v.round().clamp(0., 255.) as u8
            };
            let cx = w as f64 * 0.5;
            let cy = h as f64 * 0.5;
            crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
                let dy = (y as f64 + 0.5 - cy) / cy;
                for (x, dst) in row.chunks_exact_mut(3).enumerate() {
                    let dx = (x as f64 + 0.5 - cx) / cx;
                    let r2 = dx * dx + dy * dy;
                    let sx = dx * r2 * ca * 1.4;
                    let sy = dy * r2 * ca * 1.4;
                    dst[0] = sample(x as f64 - sx, y as f64 - sy, 0);
                    dst[2] = sample(x as f64 + sx, y as f64 + sy, 2);
                }
            });
        }
        if let Some(sharp) = self.sharpen
            && sharp > 0.
            && w > 2
            && h > 2
        {
            let src = img.rgb.clone();
            let gain = sharp as f32 * 0.85;
            let lum = |i: usize| -> f32 {
                0.2126 * src[i * 3] as f32
                    + 0.7152 * src[i * 3 + 1] as f32
                    + 0.0722 * src[i * 3 + 2] as f32
            };
            crate::parallel::rows(&mut img.rgb, w * 3, |y, row| {
                let ym = y.saturating_sub(1);
                let yp = (y + 1).min(h - 1);
                for (x, dst) in row.chunks_exact_mut(3).enumerate() {
                    let xm = x.saturating_sub(1);
                    let xp = (x + 1).min(w - 1);
                    let lc = lum(y * w + x);
                    let avg = 0.25
                        * (lum(ym * w + x) + lum(yp * w + x) + lum(y * w + xm) + lum(y * w + xp));
                    let delta = ((lc - avg) * gain).clamp(-28.0, 28.0);
                    for ch in 0..3 {
                        dst[ch] = (src[(y * w + x) * 3 + ch] as f32 + delta)
                            .round()
                            .clamp(0., 255.) as u8;
                    }
                }
            });
        }
    }
}

pub struct FilmView {
    pub focus: f64,
    pub focal: f64,
    pub ortho: bool,
    pub key: V,
    pub exposure: f64,
    pub frame: usize,
}

fn srgb_table() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| crate::material::decode(i as f64 / 255.) as f32))
}

fn contact_hit(
    z: &[f32],
    w: usize,
    h: usize,
    x: usize,
    y: usize,
    depth: f64,
    view: &FilmView,
) -> bool {
    let scale = if view.ortho { 1. } else { depth };
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let px = (x as f64 + 0.5 - cx) * scale / view.focal;
    let py = (cy - y as f64 - 0.5) * scale / view.focal;
    let step = (8. * scale / view.focal).clamp(0.025, 0.22) / 6.;
    for i in 1..=6 {
        let t = step * i as f64;
        let ray_depth = depth - view.key.2 * t;
        if ray_depth <= 0.001 {
            break;
        }
        let f = if view.ortho {
            view.focal
        } else {
            view.focal / ray_depth
        };
        let sx = (cx + (px + view.key.0 * t) * f).floor() as isize;
        let sy = (cy - (py + view.key.1 * t) * f).floor() as isize;
        if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
            break;
        }
        if sx as usize == x && sy as usize == y {
            continue;
        }
        let iz = z[sy as usize * w + sx as usize];
        if iz > 0. {
            let gap = ray_depth - 1. / iz as f64;
            if gap > step * 0.35 && gap < step * 3. {
                return true;
            }
        }
    }
    false
}

fn agx(rgb: [f32; 3]) -> [f32; 3] {
    // AgX's inset primaries and log range compress bright colors toward neutral.
    let dot = |row: [f32; 3], c: [f32; 3]| row[0] * c[0] + row[1] * c[1] + row[2] * c[2];
    let inset = [
        [0.84248, 0.07843, 0.07922],
        [0.04233, 0.87847, 0.07917],
        [0.04238, 0.07843, 0.87914],
    ];
    let outset = [
        [1.19688, -0.09802, -0.09903],
        [-0.05290, 1.15190, -0.09896],
        [-0.05297, -0.09804, 1.15107],
    ];
    let sigmoid = inset.map(|row| {
        let x = ((dot(row, rgb).max(1e-10).log2() + 12.47393) / 16.5).clamp(0., 1.);
        let x2 = x * x;
        let x4 = x2 * x2;
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
            - 0.00232
    });
    outset.map(|row| dot(row, sigmoid).max(0.).powf(2.2))
}

fn bloom(
    hdr: &mut [[f32; 3]],
    w: usize,
    h: usize,
    threshold: f32,
    intensity: f32,
    radius: usize,
    composite: impl Fn(usize, [f32; 3]) -> [f32; 3] + Sync,
) {
    let mut levels: Vec<(usize, usize, Vec<[f32; 3]>)> = Vec::new();
    let max_levels = (1 + radius.ilog2() as usize).min(4);
    for level in 0..max_levels {
        let (sw, sh, src) = levels
            .last()
            .map_or((w, h, &*hdr), |(w, h, p)| (*w, *h, p.as_slice()));
        let (dw, dh) = (sw.div_ceil(2), sh.div_ceil(2));
        let mut down = vec![[0.; 3]; dw * dh];
        crate::parallel::rows(&mut down, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let mut sum = [0.; 3];
                for sy in 2 * y..(2 * y + 2).min(sh) {
                    for sx in 2 * x..(2 * x + 2).min(sw) {
                        let c = src[sy * sw + sx];
                        let gain = if level == 0 {
                            let peak = c[0].max(c[1]).max(c[2]);
                            (1. - threshold / peak.max(1e-12)).max(0.)
                        } else {
                            1.
                        };
                        for k in 0..3 {
                            sum[k] += c[k] * gain;
                        }
                    }
                }
                let n = (2.min(sh - 2 * y) * 2.min(sw - 2 * x)) as f32;
                *p = sum.map(|v| v / n);
            }
        });
        let stride = (radius >> max_levels).max(1);
        let mut tmp = vec![[0.; 3]; dw * dh];
        crate::parallel::rows(&mut tmp, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                let index = y * dw;
                *p = std::array::from_fn(|k| {
                    0.25 * (down[index + x.saturating_sub(stride)][k]
                        + 2. * down[index + x][k]
                        + down[index + (x + stride).min(dw - 1)][k])
                });
            }
        });
        crate::parallel::rows(&mut down, dw, |y, row| {
            for (x, p) in row.iter_mut().enumerate() {
                *p = std::array::from_fn(|k| {
                    0.25 * (tmp[y.saturating_sub(stride) * dw + x][k]
                        + 2. * tmp[y * dw + x][k]
                        + tmp[(y + stride).min(dh - 1) * dw + x][k])
                });
            }
        });
        levels.push((dw, dh, down));
        if dw == 1 && dh == 1 {
            break;
        }
    }
    let gain = intensity / levels.len() as f32;
    while let Some((sw, sh, src)) = levels.pop() {
        let final_level = levels.is_empty();
        let (dw, dh, dst, factor) = match levels.last_mut() {
            Some((w, h, p)) => (*w, *h, p.as_mut_slice(), 1.),
            None => (w, h, &mut *hdr, gain),
        };
        crate::parallel::rows(dst, dw, |y, row| {
            let sy = ((y as f32 + 0.5) * sh as f32 / dh as f32 - 0.5).clamp(0., (sh - 1) as f32);
            let top = sy as usize;
            let bottom = (top + 1).min(sh - 1);
            let ty = sy - top as f32;
            for (x, p) in row.iter_mut().enumerate() {
                let sx =
                    ((x as f32 + 0.5) * sw as f32 / dw as f32 - 0.5).clamp(0., (sw - 1) as f32);
                let left = sx as usize;
                let right = (left + 1).min(sw - 1);
                let tx = sx - left as f32;
                let halo = std::array::from_fn(|k| {
                    let a = src[top * sw + left][k] * (1. - tx) + src[top * sw + right][k] * tx;
                    let b =
                        src[bottom * sw + left][k] * (1. - tx) + src[bottom * sw + right][k] * tx;
                    factor * (a * (1. - ty) + b * ty)
                });
                let halo = if final_level {
                    composite(y * dw + x, halo)
                } else {
                    halo
                };
                for k in 0..3 {
                    p[k] += halo[k];
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(frame: usize) -> FilmView {
        FilmView {
            focus: 1.,
            focal: 80.,
            ortho: false,
            key: V(1., 0., 0.),
            exposure: 1.,
            frame,
        }
    }
    fn process(options: &str, rgb: Vec<[f32; 3]>, w: usize, z: &[f32], frame: usize) -> Vec<u8> {
        let h = rgb.len() / w;
        let mut im = Image::new(w, h);
        let f = Film::new(&parse(options.as_bytes()).unwrap(), w, h).unwrap();
        let mut hdr = rgb;
        f.post(&mut im, &mut hdr, z, &[], &[], view(frame));
        im.rgb
    }
    #[test]
    fn hdr_bloom_uses_scene_threshold_and_wide_colored_halo() {
        let (w, h) = (65, 63);
        let mut hdr = vec![[1.; 3]; w * h];
        let i = (h / 2) * w + w / 2;
        let mut white = hdr.clone();
        bloom(&mut white, w, h, 1.5, 1., 12, |_, c| c);
        assert_eq!(white, hdr);
        hdr[i] = [16., 0., 0.];
        bloom(&mut hdr, w, h, 1.5, 1., 12, |_, c| c);
        assert!(hdr[i][0] > 16. && hdr[i + 6][0] > 1. && hdr[i + 12][0] > 1.);
        assert_eq!(hdr[i + 12][1..], [1., 1.]);
    }
    #[test]
    fn agx_rolls_off_hdr_and_desaturates_bright_red() {
        let radiance = vec![
            [0.; 3],
            [0.18; 3],
            [1.; 3],
            [2.; 3],
            [8., 0., 0.],
            [64., 0., 0.],
        ];
        let z = [1.; 6];
        let agx = process(r#"{"tonemap_mode":"agx"}"#, radiance.clone(), 6, &z, 0);
        let aces = process(r#"{"tonemap_mode":"aces"}"#, radiance, 6, &z, 0);
        assert_eq!(agx[0], 0);
        assert!(agx[3] > agx[0] && agx[6] > agx[3] && agx[9] > agx[6]);
        assert!(agx[16] > agx[13] && agx[17] > agx[14]);
        assert_ne!(agx, aces);
    }
    #[test]
    fn balance_vignette_and_grain_are_frame_deterministic() {
        let w = 41;
        let plane = vec![[0.25; 3]; w * w];
        let z = vec![1.; plane.len()];
        let cv = r#"{"vignette":{"strength":0.8,"radius":0.2,"softness":0.4},"color_balance":{"gain":[0.5,1,1.5],"gamma":[1,1,2],"lift":[1,1,1.1]}}"#;
        let base = process(cv, plane.clone(), w, &z, 7);
        let middle = 3 * (w / 2 * w + w / 2);
        assert!(
            base[0] < base[middle]
                && base[middle] < base[middle + 1]
                && base[middle + 1] < base[middle + 2]
        );
        let g = r#"{"grain":{"strength":0.2,"size":2}}"#;
        let a = process(g, plane.clone(), w, &z, 7);
        assert_eq!(a, process(g, plane.clone(), w, &z, 7));
        assert_ne!(a, process(g, plane, w, &z, 8));
        assert_eq!(&a[0..3], &a[3..6]);
    }
    #[test]
    fn contact_ray_hits_nearby_occluders_towards_light_only() {
        let w = 64;
        let mut z = vec![1.; w * w];
        let i = 32 * w + 32;
        z[i + 4] = 1. / 0.98;
        assert!(contact_hit(&z, w, w, 32, 32, 1., &view(0)));
        let mut left = view(0);
        left.key = -left.key;
        assert!(!contact_hit(&z, w, w, 32, 32, 1., &left));
        z[i + 4] = 1. / 0.2;
        assert!(!contact_hit(&z, w, w, 32, 32, 1., &view(0)));
    }
    #[test]
    fn uncovered_backplate_preserves_display_bytes() {
        let f = Film::new(
            &parse(br#"{"background":[255,1,37],"quality":"balanced"}"#).unwrap(),
            3,
            1,
        )
        .unwrap();
        let mut im = Image::new(3, 1);
        let mut hdr = f.hdr_backdrop(3, 1);
        f.post(&mut im, &mut hdr, &[0.; 3], &[], &[], view(0));
        assert_eq!(im.rgb, [255, 1, 37].repeat(3));
    }
    #[test]
    fn zero_exposure_removes_emitter_halo_from_display_backplate() {
        let w = 25;
        let film = Film::new(&parse(br#"{"tonemap_mode":"agx","background":[32,16,4],"bloom":{"threshold":1,"radius":8,"intensity":4}}"#).unwrap(),w,1).unwrap();
        let mut hdr = film.hdr_backdrop(w, 1);
        let mut z = vec![0.; w];
        hdr[w / 2] = [16., 0., 0.];
        z[w / 2] = 1.;
        let mut off = Image::new(w, 1);
        let mut on = Image::new(w, 1);
        film.post(&mut on, &mut hdr.clone(), &z, &[], &[], view(0));
        film.post(
            &mut off,
            &mut hdr,
            &z,
            &[],
            &[],
            FilmView {
                exposure: 0.,
                ..view(0)
            },
        );
        assert_eq!(&off.rgb[w / 2 * 3..w / 2 * 3 + 3], &[0; 3]);
        assert_eq!(&off.rgb[(w / 2 + 1) * 3..(w / 2 + 2) * 3], &[32, 16, 4]);
        assert!(on.rgb[(w / 2 + 1) * 3] > 32);
    }
    #[test]
    fn contact_preserves_emission_while_shading_reflected_light() {
        let w = 64;
        let f = Film::new(
            &parse(br#"{"contact_shadows":true,"tonemap":false}"#).unwrap(),
            w,
            w,
        )
        .unwrap();
        let mut im = Image::new(w, w);
        let mut hdr = vec![[0.25, 0.25, 0.]; w * w];
        let mut z = vec![1.; w * w];
        let i = 32 * w + 32;
        z[i + 4] = 1. / 0.98;
        let mut emission = vec![[0.; 3]; w * w];
        emission[i] = [0.25, 0., 0.];
        f.post(&mut im, &mut hdr, &z, &[], &emission, view(0));
        assert_eq!(im.rgb[3 * i], crate::material::display(0.25, false));
        assert!(im.rgb[3 * i + 1] < im.rgb[3 * i]);
    }
    #[test]
    fn procedural_sky_and_exp_fog_vary_across_backdrop_and_depth() {
        let f = Film::new(
            &parse(
                br#"{
                "tonemap":false,
                "exposure":1.0,
                "background":{"top":[4,8,18],"bottom":[16,24,42],"horizon":[40,56,82],"horizon_y":0.6,"clouds":0.5,"stars":0.6,"seed":1.2},
                "fog":{"color":[30,45,70],"start":10.0,"end":60.0,"density":2.5}
            }"#,
            )
            .unwrap(),
            64,
            64,
        )
        .unwrap();
        let mut im = Image::new(64, 64);
        f.backdrop(&mut im);
        let top_row_min = (0..64).map(|x| im.rgb[x * 3 + 2]).min().unwrap();
        let top_row_max = (0..64).map(|x| im.rgb[x * 3 + 2]).max().unwrap();
        let hor_blue = im.rgb[(38 * 64 + 32) * 3 + 2];
        assert!(top_row_max > top_row_min);
        assert!(hor_blue > 45);
        let mut hdr = vec![[0.01, 0.01, 0.01]; 4];
        let z = [1. / 10.0_f32, 1. / 35.0_f32, 1. / 60.0_f32, 0.0];
        let mut out = Image::new(4, 1);
        f.post(&mut out, &mut hdr, &z, &[], &[], view(0));
        assert!(out.rgb[3 + 2] > out.rgb[2]);
        assert!(out.rgb[6 + 2] >= out.rgb[3 + 2]);
    }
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
