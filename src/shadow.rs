use crate::{material::Materials, math::V};

pub struct Shadow {
    axis: [V; 3],
    lo: V,
    scale: [f64; 2],
    size: usize,
    depth: Vec<f32>,
    texel: f64,
}

impl Shadow {
    pub fn new(size: usize, key: V, points: impl Iterator<Item = V>, region: [V; 8]) -> Self {
        let right = if key.1.abs() > 0.999999 {
            V(1., 0., 0.)
        } else {
            V::Y
        }
        .cross(key)
        .unit();
        let up = key.cross(right);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in points {
            for (i, a) in [right, up, key].iter().enumerate() {
                let x = p.dot(*a);
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x)
            }
        }
        // Fit receiver XY only: even casters behind the camera can project into the view.
        for (i, axis) in [right, up].iter().enumerate() {
            let projected = region.iter().map(|p| p.dot(*axis));
            lo[i] = lo[i].max(projected.clone().fold(f64::INFINITY, f64::min));
            hi[i] = hi[i].min(projected.fold(f64::NEG_INFINITY, f64::max));
        }
        let scale = [0, 1].map(|i| (size - 4) as f64 / (hi[i] - lo[i]).max(0.0001));
        Self {
            axis: [right, up, key],
            lo: lo.into(),
            scale,
            size,
            depth: vec![f32::NEG_INFINITY; size * size],
            texel: 1. / scale[0].min(scale[1]),
        }
    }
    fn project(&self, p: V) -> V {
        V(
            2. + (p.dot(self.axis[0]) - self.lo.0) * self.scale[0],
            2. + (p.dot(self.axis[1]) - self.lo.1) * self.scale[1],
            p.dot(self.axis[2]) - self.lo.2,
        )
    }
    pub fn caster(
        &mut self,
        verts: &[V],
        tris: &[[usize; 3]],
        paint: Option<&Materials>,
        mid: usize,
    ) {
        let pts: Vec<_> = verts.iter().map(|&p| self.project(p)).collect();
        let mask = paint.filter(|m| m.alpha_test(mid));
        for &tri in tris {
            let [a, b, c] = tri.map(|i| pts[i]);
            let e = b - a;
            let f = c - a;
            let det = e.0 * f.1 - e.1 * f.0;
            if det.abs() < 1e-9 {
                continue;
            }
            let dz_dx = (f.1 * e.2 - e.1 * f.2) / det;
            let dz_dy = (e.0 * f.2 - f.0 * e.2) / det;
            for y in a.1.min(b.1).min(c.1).floor().max(0.) as usize
                ..a.1.max(b.1).max(c.1).ceil().min(self.size as f64) as usize
            {
                let cy = y as f64 + 0.5;
                let mut left = f64::INFINITY;
                let mut right = f64::NEG_INFINITY;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    if (u.1 > cy) != (v.1 > cy) {
                        let x = u.0 + (cy - u.1) * (v.0 - u.0) / (v.1 - u.1);
                        left = left.min(x);
                        right = right.max(x);
                    }
                }
                let start = (left - 0.5).ceil().max(0.) as usize;
                let end = (right + 0.5).floor().min(self.size as f64) as usize;
                if start >= end {
                    continue;
                }
                let dy = cy - a.1;
                let dx = start as f64 + 0.5 - a.0;
                let z = a.2 + dx * dz_dx + dy * dz_dy;
                let row = &mut self.depth[y * self.size + start..y * self.size + end];
                if let Some(m) = mask {
                    for (i, depth) in row.iter_mut().enumerate() {
                        let x = dx + i as f64;
                        if m.opaque(
                            mid,
                            tri,
                            (x * f.1 - dy * f.0) / det,
                            (e.0 * dy - e.1 * x) / det,
                        ) {
                            *depth = depth.max((z + i as f64 * dz_dx) as f32);
                        }
                    }
                } else {
                    for (i, depth) in row.iter_mut().enumerate() {
                        *depth = depth.max((z + i as f64 * dz_dx) as f32);
                    }
                }
            }
        }
    }
    pub fn visibility(&self, p: V, n: V) -> f64 {
        let cosine = n.dot(self.axis[2]);
        let n = if cosine < 0. { -n } else { n };
        let slope = (1. - cosine.powi(2)).max(0.).sqrt();
        let a = self.project(p + n * (self.texel * 0.65 * slope));
        let x = a.0.floor() as isize;
        let y = a.1.floor() as isize;
        if x < 2 || y < 2 || x >= self.size as isize - 2 || y >= self.size as isize - 2 {
            return 1.;
        }
        let bias = self.texel * 0.18;
        let dz = [0, 1].map(|i| -n.dot(self.axis[i]) / (self.scale[i] * cosine.abs().max(0.12)));
        // Fixed rotated Poisson disk in light space stays stable as the camera moves.
        let taps = [
            (0., 0.),
            (-0.64, -0.43),
            (0.45, -0.89),
            (-0.31, 0.56),
            (0.91, 0.22),
            (-1.33, 0.42),
            (0.22, 1.42),
            (1.25, -0.8),
            (-0.53, -1.41),
        ];
        let mut lit = 0;
        for (dx, dy) in taps {
            let sx = (a.0 + dx) as usize;
            let sy = (a.1 + dy) as usize;
            let plane = (sx as f64 + 0.5 - a.0) * dz[0] + (sy as f64 + 0.5 - a.1) * dz[1];
            lit += i32::from(a.2 + plane + bias >= self.depth[sy * self.size + sx] as f64);
        }
        lit as f64 / taps.len() as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_field_retains_small_offscreen_caster_in_large_scene() {
        let receiver = std::array::from_fn(|i| {
            V(
                if i & 1 == 0 { -1. } else { 1. },
                if i & 2 == 0 { -1. } else { 1. },
                (i >> 2) as f64,
            )
        });
        let mut map = Shadow::new(
            128,
            V(0., 0., 1.),
            [V(-30., -30., -30.), V(30., 30., 30.)].into_iter(),
            receiver,
        );
        let verts = [V(-0.08, -0.08, 3.), V(0.08, -0.08, 3.), V(0., 0.12, 3.)];
        map.caster(&verts, &[[0, 1, 2]], None, 0);
        let normal = V(0., 0., 1.);
        assert_eq!(map.visibility(V::default(), normal), 0.);
        assert_eq!(map.visibility(V(0.15, 0., 0.), normal), 1.);
        assert_eq!(map.visibility(V(0., 0., 3.), normal), 1.);
    }
}
