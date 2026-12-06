use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Clip, Model, World},
};
struct Beat {
    start: f64,
    end: f64,
    clip: usize,
    speed: f64,
    repeat: bool,
    from: [f64; 4],
    to: [f64; 4],
    ease: J,
    fade: f64,
}
pub struct Timeline {
    base: M,
    clips: Vec<Clip>,
    beats: Vec<Beat>,
    travel: [[f64; 3]; 2],
}
fn interpolate(a: Tr, b: Tr, t: f64) -> Tr {
    Tr {
        t: a.t.lerp(b.t, t),
        q: a.q.slerp(b.q, t),
        s: a.s.lerp(b.s, t),
    }
}
impl Timeline {
    pub fn new(j: &J, m: &Model) -> R<Self> {
        let base = crate::assemble::transform(j)?.mat();
        let initial = j["clip"].s().unwrap_or("@rest");
        let mut names = vec![initial];
        let mut clips = vec![m.clip(initial)?];
        let mut beats: Vec<Beat> = vec![];
        let mut last = [0.; 4];
        for b in j["beats"].list()? {
            let (start, end) = (b["t0"].f()?, b["t1"].f()?);
            let speed = b["speed"].opt_f(1.)?;
            let mut fade = b["crossfade_s"].opt_f(0.)?;
            if start < 0. || end <= start || speed < 0. || fade < 0. || fade > end - start {
                return fail("invalid beat times, speed or crossfade_s");
            }
            if let Some(prev) = beats.last() {
                if start <= prev.start || end <= prev.end {
                    return fail("beat start and end times must increase");
                }
                fade = fade.max(prev.end - start);
            }
            let from = if b["from"] == J::Null {
                last
            } else {
                b["from"].numbers()?
            };
            last = if b["to"] == J::Null {
                from
            } else {
                b["to"].numbers()?
            };
            if !((end - start) * speed).is_finite()
                || (0..4).any(|i| !(last[i] - from[i]).is_finite())
            {
                return fail("beat movement or playback time exceeds numeric range");
            }
            let name = b["clip"].s()?;
            let clip = if let Some(i) = names.iter().position(|s| *s == name) {
                i
            } else {
                clips.push(m.clip(name)?);
                names.push(name);
                clips.len() - 1
            };
            crate::timeline::ease(&b["ease"], 0.5)?;
            beats.push(Beat {
                start,
                end,
                clip,
                speed,
                repeat: if b["loop"] == J::Null {
                    false
                } else {
                    b["loop"].flag()?
                },
                from,
                to: last,
                ease: b["ease"].clone(),
                fade,
            });
        }
        let mut travel = [[0.0_f64; 3]; 2];
        for b in &beats {
            for p in [b.from, b.to] {
                for i in 0..3 {
                    travel[0][i] = travel[0][i].min(p[i]);
                    travel[1][i] = travel[1][i].max(p[i]);
                }
            }
        }
        Ok(Self {
            base,
            clips,
            beats,
            travel,
        })
    }
    pub fn bounds(&self, p: V, lo: &mut [f64; 3], hi: &mut [f64; 3]) {
        let mut include = |p: V| {
            for (i, x) in self.base.pt(p).a().into_iter().enumerate() {
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        };
        include(p);
        // The swept horizontal circle bounds every intermediate yaw, including crossfades.
        if self.beats.is_empty() {
            return;
        }
        let r = p.0.hypot(p.2);
        let [a, b] = self.travel;
        for x in [a[0] - r, b[0] + r] {
            for y in [a[1], b[1]] {
                for z in [a[2] - r, b[2] + r] {
                    include(V(x, p.1 + y, z));
                }
            }
        }
    }
    pub fn duration(&self) -> f64 {
        self.beats.last().map_or(self.clips[0].duration, |b| b.end)
    }
    fn sample(&self, i: usize, t: f64) -> (usize, f64, Tr) {
        if i == 0 {
            return (0, t, Tr::default());
        }
        let b = &self.beats[i - 1];
        let u = (t - b.start).clamp(0., b.end - b.start);
        let d = self.clips[b.clip].duration;
        let progress =
            crate::timeline::ease(&b.ease, u / (b.end - b.start)).expect("validated beat ease");
        let time = if b.repeat && d > 0. {
            (u * b.speed) % d
        } else {
            (u * b.speed).min(d)
        };
        let angle = yaw(b.from[3], b.to[3], progress).to_radians() * 0.5;
        let pos = |v: [f64; 4]| V(v[0], v[1], v[2]);
        (
            b.clip,
            time,
            Tr {
                t: pos(b.from).lerp(pos(b.to), progress),
                q: Q(V::Y * angle.sin(), angle.cos()),
                ..Tr::default()
            },
        )
    }
    pub fn at(&self, m: &Model, t: f64) -> (World, M) {
        if self.beats.is_empty() {
            return (self.clips[0].world(m, t), self.base);
        }
        let i = self.beats.partition_point(|b| b.start <= t);
        let mut first = i;
        while first > 0 {
            let b = &self.beats[first - 1];
            if t >= b.start + b.fade {
                break;
            }
            first -= 1;
        }
        let (id, time, mut place) = self.sample(first, t);
        let clip = &self.clips[id];
        if first == i {
            return (clip.world(m, time), self.base.mul(place.mat()));
        }
        // Compose active fades in time order, in local bone space before forward kinematics.
        let mut pose = clip.pose(m, time);
        let mut morph = clip.world_pose(m, time, &pose).morph;
        for index in first + 1..=i {
            let b = &self.beats[index - 1];
            let mix = crate::timeline::smoothstep((t - b.start) / b.fade);
            let (id, time, next) = self.sample(index, t);
            let clip = &self.clips[id];
            for (old, new) in pose.iter_mut().zip(clip.pose(m, time)) {
                *old = interpolate(*old, new, mix);
            }
            place = interpolate(place, next, mix);
            for (node, weights) in &mut morph {
                if let Some(mesh) = m.meshes.iter().find(|v| v.node == *node) {
                    for (a, b) in weights
                        .iter_mut()
                        .zip(clip.weights(*node, time, &mesh.defaults))
                    {
                        *a += (b - *a) * mix;
                    }
                }
            }
        }
        let mut world = m.world(&pose);
        world.morph = morph;
        (world, self.base.mul(place.mat()))
    }
}

fn yaw(from: f64, to: f64, t: f64) -> f64 {
    from + ((to - from + 180.).rem_euclid(360.) - 180.) * t
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortest_turn() {
        assert_eq!(yaw(170., -170., 0.5), 180.);
        assert_eq!(yaw(-170., 170., 0.5), -180.);
    }
}
