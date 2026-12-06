use crate::{R, fail, json::*, math::*, model::*};
pub(crate) fn turn(m: &Model, p: &mut [Tr], w: &crate::model::World, bone: usize, delta: Q) {
    let parent = m.parent[bone].map_or(Q::default(), |i| w[i].decomp().q);
    p[bone].q = (parent.inv() * delta * parent * p[bone].q).unit()
}
fn aim(m: &Model, p: &mut [Tr], bone: usize, child: usize, to: V) {
    let w = m.world(p);
    let parent = m.parent[bone].map_or(Tr::default().mat(), |i| w[i]);
    let a = parent.inv_dir(w[child].1 - w[bone].1);
    let b = parent.inv_dir(to);
    p[bone].q = (Q::arc(a, b) * p[bone].q).unit();
}
pub fn pole_local(j: &J) -> R<bool> {
    match &j["pole_space"] {
        J::Null => Ok(false),
        v => match v.s()? {
            "world" => Ok(false),
            "local" => Ok(true),
            _ => fail("pole_space must be world or local"),
        },
    }
}
pub fn ik(m: &Model, p: &mut [Tr], ids: [usize; 3], goal: V, pole: V, prefer_pole: bool) {
    let [a, b, c] = ids;
    let w = m.world(p);
    let (x, y, z) = (w[a].1, w[b].1, w[c].1);
    let keep = w[c].decomp().q;
    let (l, h) = ((y - x).len(), (z - y).len());
    if l.min(h) < 1e-9 {
        return;
    }
    let mut d = (goal - x).unit();
    if d.len() < 0.5 {
        d = (z - x).unit();
        if d.len() < 0.5 {
            d = V::Y
        }
    }
    let dist = (goal - x).len().clamp((l - h).abs() + 1e-10, l + h - 1e-10);
    let mut bend = (y - x) - d * (y - x).dot(d);
    if prefer_pole || bend.len() < 1e-7 {
        bend = pole - d * pole.dot(d)
    }
    if bend.len() < 1e-8 {
        bend = d.perp()
    }
    let along = (l * l + dist * dist - h * h) / (2. * dist);
    let elbow = x + d * along + bend.unit() * (l * l - along * along).max(0.).sqrt();
    aim(m, p, a, b, elbow - x);
    let w = m.world(p);
    aim(m, p, b, c, x + d * dist - w[b].1);
    let w = m.world(p);
    turn(m, p, &w, c, keep * w[c].decomp().q.inv());
}

pub(crate) fn weight(v: &J) -> R<f64> {
    let w = v.opt_f(1.)?;
    if !(0.0..=1.).contains(&w) {
        return fail("weight or strength outside 0..1");
    }
    Ok(w)
}
pub(crate) fn range(j: &J, n: usize) -> R<(usize, usize)> {
    let a = j["from_frame"].opt_u(0)?;
    let b = j["to_frame"].opt_u(n - 1)?;
    if a > b || b >= n {
        return fail("frame range outside output clip");
    }
    Ok((a, b))
}
pub(crate) fn vec3(v: &J) -> R<V> {
    Ok(if *v == J::Null {
        V::default()
    } else {
        v.numbers::<3>()?.into()
    })
}
pub(crate) fn axis(v: V, deg: f64) -> Q {
    let (s, c) = (deg.to_radians() * 0.5).sin_cos();
    Q(v * s, c)
}
