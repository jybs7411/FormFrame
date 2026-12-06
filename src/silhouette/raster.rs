use super::mask::{Panel, Reference, spans};
use crate::{math::*, model::*};
#[derive(Clone)]
pub(super) struct Surface {
    pub ids: Vec<u8>,
    depth: Vec<f64>,
    order: Vec<usize>,
}
impl Surface {
    pub fn new(s: usize) -> Self {
        Self {
            ids: vec![0; s * s],
            depth: vec![f64::NEG_INFINITY; s * s],
            order: vec![usize::MAX; s * s],
        }
    }
}
pub(super) fn draw(
    out: &mut Surface,
    vs: &[V],
    ids: &[u8],
    triangles: impl Iterator<Item = (usize, [usize; 3])>,
    panel: &Panel,
    s: usize,
) {
    let p = &panel.p;
    let ortho = p[2] == [0., 0., 0., 1.];
    let axis = |r: [f64; 4]| V(r[0], r[1], r[2]);
    let back = axis(p[1]).cross(axis(p[0])).unit();
    let pts: Vec<_> = vs
        .iter()
        .map(|&v| projected(p, v).map(|(x, y, w)| (x, y, if ortho { v.dot(back) } else { 1. / w })))
        .collect();
    for (order, tri) in triangles {
        let [Some(a), Some(b), Some(c)] = tri.map(|i| pts[i]) else {
            continue;
        };
        let denom = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
        if denom.abs() < 1e-12 {
            continue;
        }
        let labels = tri.map(|i| ids[i]);
        spans([a, b, c], panel.viewport, |y, l, r| {
            let cy = y as f64 + 0.5;
            for x in l..r {
                let cx = x as f64 + 0.5 - c.0;
                let u = ((b.1 - c.1) * cx + (c.0 - b.0) * (cy - c.1)) / denom;
                let v = ((c.1 - a.1) * cx + (a.0 - c.0) * (cy - c.1)) / denom;
                let w = 1. - u - v;
                let z = u * a.2 + v * b.2 + w * c.2;
                let i = y * s + x;
                if z > out.depth[i] || (z == out.depth[i] && order < out.order[i]) {
                    out.depth[i] = z;
                    out.order[i] = order;
                    let [u, v, w] = if ortho {
                        [u, v, w]
                    } else {
                        [u * a.2, v * b.2, w * c.2]
                    };
                    out.ids[i] = if labels[0] == labels[1] && u + v >= w
                        || labels[0] == labels[2] && u + w >= v
                    {
                        labels[0]
                    } else if labels[1] == labels[2] && v + w >= u {
                        labels[1]
                    } else if u >= v && u >= w {
                        labels[0]
                    } else if v >= w {
                        labels[1]
                    } else {
                        labels[2]
                    };
                }
            }
        });
    }
}

struct Moving {
    indices: Vec<usize>,
    labels: Vec<u8>,
    tris: Vec<(usize, [usize; 3])>,
    fixed: Vec<std::ops::Range<usize>>,
    offset: usize,
}
pub(super) struct Partition(Vec<Moving>);
pub(super) struct Subtree<'a> {
    moving: &'a [Moving],
    base: Vec<Surface>,
}
impl Partition {
    pub fn new(
        parent: &[Option<usize>],
        order: &[usize],
        bone: usize,
        meshes: &[Mesh],
        labels: &[Vec<u8>],
    ) -> Self {
        let mut subtree = vec![false; parent.len()];
        for &i in order {
            subtree[i] = i == bone || parent[i].is_some_and(|p| subtree[p]);
        }
        let mut moving = vec![];
        let mut offset = 0;
        for (m, ids) in meshes.iter().zip(labels) {
            let dynamic: Vec<_> = (0..m.verts.len())
                .map(|i| {
                    if m.binds.is_empty() || m.weights[i].is_empty() {
                        subtree[m.node]
                    } else {
                        m.weights[i]
                            .iter()
                            .any(|&(j, k)| k != 0. && subtree[m.binds[j].0])
                    }
                })
                .collect();
            let mut map = vec![usize::MAX; m.verts.len()];
            let mut indices = vec![];
            let mut tris = vec![];
            let mut fixed: Vec<std::ops::Range<usize>> = vec![];
            for (j, &t) in m.triangles.iter().enumerate() {
                if t.iter().any(|&i| dynamic[i]) {
                    tris.push((
                        offset + j,
                        t.map(|i| {
                            if map[i] == usize::MAX {
                                map[i] = indices.len();
                                indices.push(i)
                            }
                            map[i]
                        }),
                    ))
                } else {
                    if let Some(span) = fixed.last_mut()
                        && span.end == j
                    {
                        span.end += 1
                    } else {
                        fixed.push(j..j + 1)
                    }
                }
            }
            moving.push(Moving {
                fixed,
                offset,
                labels: indices.iter().map(|&i| ids[i]).collect(),
                indices,
                tris,
            });
            offset += m.triangles.len();
        }
        Self(moving)
    }
    pub fn bytes(&self) -> usize {
        self.0
            .iter()
            .map(|d| {
                d.indices.capacity() * 8
                    + d.labels.capacity()
                    + d.tris.capacity() * 32
                    + d.fixed.capacity() * 16
                    + 128
            })
            .sum()
    }
    pub fn cache(
        &self,
        meshes: &[Mesh],
        labels: &[Vec<u8>],
        w: &World,
        r: &Reference,
    ) -> Subtree<'_> {
        let mut base: Vec<_> = r.panels.iter().map(|_| Surface::new(r.size)).collect();
        for ((d, m), ids) in self.0.iter().zip(meshes).zip(labels) {
            if d.fixed.is_empty() {
                continue;
            }
            let vs = m.skin(w);
            for (buf, p) in base.iter_mut().zip(&r.panels) {
                let fixed = d
                    .fixed
                    .iter()
                    .flat_map(|span| span.clone())
                    .map(|j| (d.offset + j, m.triangles[j]));
                draw(buf, &vs, ids, fixed, p, r.size)
            }
        }
        Subtree {
            moving: &self.0,
            base,
        }
    }
}
impl Subtree<'_> {
    pub fn skin(&self, meshes: &[Mesh], w: &World) -> Vec<Vec<V>> {
        self.moving
            .iter()
            .zip(meshes)
            .map(|(d, m)| m.skin_indices(w, d.indices.iter().copied()))
            .collect()
    }
    pub fn render(&self, k: usize, verts: &[Vec<V>], p: &Panel, size: usize) -> Vec<u8> {
        let mut buf = self.base[k].clone();
        for (d, vs) in self.moving.iter().zip(verts) {
            draw(&mut buf, vs, &d.labels, d.tris.iter().copied(), p, size)
        }
        buf.ids
    }
}
