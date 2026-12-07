use super::NEAR;
use crate::{
    R, fail,
    json::*,
    math::*,
    render_types::{LIGHT_FIELDS, Lights},
};

#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) target: V,
    pub(super) shake: V,
    pub(super) fov: f64,
    pub(super) lights: Option<Lights>,
    pub(super) eye: V,
    pub(super) right: V,
    pub(super) up: V,
    pub(super) back: V,
    pub(super) focal: f64,
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) range: [f64; 2],
    pub(super) focus: f64,
    pub(super) ortho: bool,
}

impl View {
    pub(super) fn space(self, p: V) -> V {
        let d = p - self.eye;
        V(d.dot(self.right), d.dot(self.up), -d.dot(self.back))
    }

    pub(super) fn project(self, v: V) -> V {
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

    pub(super) fn world_normal(self, n: V) -> V {
        self.right * n.0 + self.up * n.1 + self.back * n.2
    }

    pub(super) fn key(self) -> V {
        self.lights.map_or_else(
            || self.world_normal(V(-0.5, 0.75, 0.45)).unit(),
            |l| l.dir[0],
        )
    }

    pub(super) fn normal(self, n: V) -> V {
        V(n.dot(self.right), n.dot(self.up), n.dot(self.back))
    }

    pub(super) fn shadow_region(self) -> [V; 8] {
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

    pub(super) fn basis(self) -> M {
        M([self.right, self.up, self.back], V::default())
    }

    pub(super) fn track(self, frame: usize, time: f64, unity: bool) -> J {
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

pub(super) fn camera(
    j: &J,
    frame: usize,
    center: V,
    radius: f64,
    follow: V,
    w: usize,
    h: usize,
) -> R<View> {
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

pub fn tracks_only(j: &J) -> bool {
    j["passes"].items().is_ok_and(|p| p.is_empty())
}

pub(super) fn track_vec(v: V, unity: bool) -> V {
    if unity { V(v.0, v.1, -v.2) } else { v }
}

pub(super) fn light_track(l: Lights, frame: usize, time: f64, unity: bool) -> J {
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
