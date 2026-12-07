use crate::{
    R,
    assemble::{Sample, accessor, nearest, tree},
    fail,
    json::*,
    math::V,
    model::{Mesh, Model},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Attribute {
    target: Option<usize>,
    name: String,
    width: usize,
    values: Vec<[f64; 4]>,
}
struct Geometry {
    p: Vec<V>,
    f: Vec<[usize; 3]>,
    attrs: Vec<Attribute>,
    skin: Vec<Vec<(usize, f64)>>,
    normals: Vec<V>,
}
fn normals(p: &[V], f: &[[usize; 3]]) -> Vec<V> {
    let mut n = vec![V::default(); p.len()];
    for &[a, b, c] in f {
        let d = (p[b] - p[a]).cross(p[c] - p[a]);
        for i in [a, b, c] {
            n[i] = n[i] + d
        }
    }
    n.into_iter().map(V::unit).collect()
}
fn weights(a: &[(usize, f64)], b: &[(usize, f64)], t: f64) -> Vec<(usize, f64)> {
    let mut m = BTreeMap::new();
    for (list, k) in [(a, 1. - t), (b, t)] {
        for &(id, w) in list {
            *m.entry(id).or_insert(0.) += k * w
        }
    }
    let mut v: Vec<_> = m.into_iter().filter(|p| p.1 > 0.).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.truncate(4);
    let sum = v.iter().map(|p| p.1).sum::<f64>();
    for p in &mut v {
        p.1 /= sum
    }
    v
}
impl Geometry {
    fn read(m: &Model, mesh: &Mesh, prim: &J, skin: bool) -> R<Self> {
        let mut attrs = vec![];
        for (target, set) in std::iter::once((None, &prim["attributes"])).chain(
            prim["targets"]
                .list()?
                .iter()
                .enumerate()
                .map(|(k, t)| (Some(k), t)),
        ) {
            for (name, a) in set.obj()? {
                if target.is_none()
                    && (matches!(name.as_str(), "POSITION" | "NORMAL" | "TANGENT")
                        || name.starts_with("JOINTS_")
                        || name.starts_with("WEIGHTS_"))
                {
                    continue;
                }
                let (width, values) = m.attribute(a.u()?, mesh.verts.len())?;
                attrs.push(Attribute {
                    target,
                    name: name.clone(),
                    width,
                    values,
                });
            }
        }
        Ok(Self {
            p: mesh.verts.clone(),
            normals: vec![],
            f: mesh.triangles.clone(),
            attrs,
            skin: if skin {
                mesh.weights.iter().map(|w| weights(w, &[], 0.)).collect()
            } else {
                vec![]
            },
        })
    }
    fn remap(&mut self, ids: &[usize]) {
        for a in &mut self.attrs {
            a.values = ids.iter().map(|&i| a.values[i]).collect()
        }
        if !self.skin.is_empty() {
            self.skin = ids.iter().map(|&i| self.skin[i].clone()).collect()
        }
        if !self.normals.is_empty() {
            self.normals = ids.iter().map(|&i| self.normals[i]).collect()
        }
        self.p = ids.iter().map(|&i| self.p[i]).collect()
    }
    fn atlas(&mut self) {
        self.normals = normals(&self.p, &self.f);
        let ids: Vec<_> = self.f.iter().flatten().copied().collect();
        self.remap(&ids);
        let grid = (self.f.len() as f64).sqrt().ceil();
        let mut uv = vec![];
        for (i, f) in self.f.iter_mut().enumerate() {
            *f = [3 * i, 3 * i + 1, 3 * i + 2];
            for (u, v) in [(0.04, 0.04), (0.96, 0.04), (0.04, 0.96)] {
                uv.push([
                    ((i % grid as usize) as f64 + u) / grid,
                    ((i / grid as usize) as f64 + v) / grid,
                    0.,
                    0.,
                ])
            }
        }
        self.set_uv(uv)
    }
    fn set_uv(&mut self, uv: Vec<[f64; 4]>) {
        self.attrs.retain(|a| a.name != "TEXCOORD_0");
        self.attrs.push(Attribute {
            target: None,
            name: "TEXCOORD_0".into(),
            width: 2,
            values: uv,
        })
    }
    fn simplify(&mut self, target: usize, protect: f64, iters: usize) -> R<()> {
        let mut quad = vec![[0.; 10]; self.p.len()];
        for &f in &self.f {
            let [a, b, c] = f.map(|i| self.p[i]);
            let n = (b - a).cross(c - a).unit();
            let plane = [n.0, n.1, n.2, -n.dot(a)];
            for i in f {
                let mut k = 0;
                for u in 0..4 {
                    for v in u..4 {
                        quad[i][k] += plane[u] * plane[v];
                        k += 1
                    }
                }
            }
        }
        let mut seam = vec![false; self.p.len()];
        let mut locations = BTreeMap::new();
        for (i, p) in self.p.iter().enumerate() {
            if let Some(old) = locations.insert(p.a().map(f64::to_bits), i) {
                seam[i] = true;
                seam[old] = true
            }
        }
        let mut smooth = 0;
        let mut exhausted = false;
        loop {
            let mut incident = vec![vec![]; self.p.len()];
            let mut edges = BTreeMap::<_, (usize, usize)>::new();
            let mut protected = seam.clone();
            let mut boundary = vec![false; self.p.len()];
            let mut boundary_degree = vec![0usize; self.p.len()];
            let mut singular = vec![false; self.p.len()];
            for (k, &f) in self.f.iter().enumerate() {
                for i in 0..3 {
                    let (a, b) = (f[i], f[(i + 1) % 3]);
                    incident[a].push(k);
                    let e = edges.entry((a.min(b), a.max(b))).or_insert((0, k));
                    e.0 += 1;
                    if e.0 == 2 {
                        let normal = |t: [usize; 3]| {
                            let [a, b, c] = t.map(|v| self.p[v]);
                            (b - a).cross(c - a).unit()
                        };
                        if normal(self.f[e.1]).dot(normal(f)) < 0.7 {
                            protected[a] = true;
                            protected[b] = true
                        }
                    }
                }
            }
            for (&(a, b), &(count, _)) in &edges {
                if count > 2 {
                    singular[a] = true;
                    singular[b] = true;
                }
                if count == 1 {
                    boundary_degree[a] += 1;
                    boundary_degree[b] += 1
                }
                if count != 2 {
                    boundary[a] = true;
                    boundary[b] = true;
                    protected[a] = true;
                    protected[b] = true
                }
            }
            if self.f.len() <= target || exhausted {
                if smooth >= iters {
                    break;
                }
                smooth += 1;
                let n = normals(&self.p, &self.f);
                let mut next = self.p.clone();
                for (i, faces) in incident.iter().enumerate() {
                    if protected[i] || faces.is_empty() {
                        continue;
                    }
                    let mut sum = V::default();
                    let mut count = 0;
                    for &k in faces {
                        for j in self.f[k] {
                            if j != i {
                                sum = sum + (self.p[j] - self.p[i]);
                                count += 1
                            }
                        }
                    }
                    let d = sum * (0.25 / count as f64);
                    next[i] = self.p[i] + d - n[i] * n[i].dot(d)
                }
                // Backtrack the simultaneous tangent step if a skinny face would invert.
                for _ in 0..12 {
                    let safe = self.f.iter().all(|&f| {
                        let [a, b, c] = f.map(|i| self.p[i]);
                        let [x, y, z] = f.map(|i| next[i]);
                        let n = (b - a).cross(c - a);
                        n.dot(n) == 0. || n.dot((y - x).cross(z - x)) > 0.
                    });
                    if safe {
                        self.p = next;
                        break;
                    }
                    for (p, old) in next.iter_mut().zip(&self.p) {
                        *p = p.lerp(*old, 0.5)
                    }
                }
                continue;
            }
            let mut candidates = Vec::with_capacity(edges.len());
            for ((a, b), (count, _)) in edges {
                if singular[a]
                    || singular[b]
                    || boundary_degree[a] > 2
                    || boundary_degree[b] > 2
                    || (incident[a].len() == 1 && incident[b].len() == 1)
                {
                    continue;
                }
                if count > 2 || boundary[a] != boundary[b] || (boundary[a] && count != 1) {
                    continue;
                }
                let q = std::array::from_fn::<_, 10, _>(|i| quad[a][i] + quad[b][i]);
                let x = self.p[a];
                let y = self.p[b];
                let cost = |p: V| {
                    let [x, y, z] = p.a();
                    q[0] * x * x
                        + 2. * x * (q[1] * y + q[2] * z + q[3])
                        + q[4] * y * y
                        + 2. * y * (q[5] * z + q[6])
                        + q[7] * z * z
                        + 2. * q[8] * z
                        + q[9]
                };
                let (l, r, mid) = (cost(x), cost(y), cost(x.lerp(y, 0.5)));
                let curvature = 2. * (l + r - 2. * mid);
                let t = if curvature > 1e-14 {
                    (0.5 + (l - r) / (2. * curvature)).clamp(0., 1.)
                } else {
                    0.5
                };
                let d = y - x;
                let factor = if protected[a]
                    || protected[b]
                    || (!self.skin.is_empty() && (self.skin[a].len() > 1 || self.skin[b].len() > 1))
                {
                    protect
                } else {
                    1.
                };
                candidates.push((
                    (cost(x.lerp(y, t)).max(0.) + d.dot(d) * 0.001) * factor,
                    a,
                    b,
                    t,
                    count,
                ));
            }
            candidates.sort_unstable_by(|a, b| {
                a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2))
            });
            let mut locked = vec![false; self.p.len()];
            let mut parent: Vec<_> = (0..self.p.len()).collect();
            let mut left = self.f.len();
            for (_, a, b, t, count) in candidates {
                if left <= target {
                    break;
                }
                if locked[a] || locked[b] || left <= count {
                    continue;
                }
                let neighbors = |i: usize| {
                    incident[i]
                        .iter()
                        .flat_map(|&k| self.f[k])
                        .filter(|&v| v != i)
                        .collect::<BTreeSet<_>>()
                };
                let (na, nb) = (neighbors(a), neighbors(b));
                if na.intersection(&nb).count() != count {
                    continue;
                }
                let new = self.p[a].lerp(self.p[b], t);
                let mut seen = BTreeSet::new();
                let valid = incident[a].iter().chain(&incident[b]).all(|&k| {
                    let f = self.f[k];
                    if f.contains(&a) && f.contains(&b) {
                        return true;
                    }
                    let mut ids = f.map(|i| if i == b { a } else { i });
                    ids.sort();
                    if !seen.insert(ids) {
                        return false;
                    }
                    let [x, y, z] = f.map(|i| self.p[i]);
                    let [u, v, w] = f.map(|i| if i == a || i == b { new } else { self.p[i] });
                    (y - x).cross(z - x).dot((v - u).cross(w - u)) > 0.
                });
                if !valid {
                    continue;
                }
                for &i in na.union(&nb) {
                    locked[i] = true
                }
                parent[b] = a;
                self.p[a] = new;
                left -= count;
                seam[a] |= seam[b];
                for k in 0..10 {
                    quad[a][k] += quad[b][k]
                }
                for attr in &mut self.attrs {
                    for k in 0..attr.width {
                        attr.values[a][k] += (attr.values[b][k] - attr.values[a][k]) * t
                    }
                }
                if !self.skin.is_empty() {
                    self.skin[a] = weights(&self.skin[a], &self.skin[b], t)
                }
            }
            if self.f.len() == left {
                if iters == 0 {
                    break;
                }
                exhausted = true;
                continue;
            }
            for f in &mut self.f {
                *f = f.map(|i| parent[i])
            }
            self.f
                .retain(|f| f[0] != f[1] && f[0] != f[2] && f[1] != f[2]);
            crate::system::check_canceled()?;
            crate::tick()?
        }
        self.compact();
        Ok(())
    }
    fn compact(&mut self) {
        let mut ids = vec![];
        let mut remap = vec![usize::MAX; self.p.len()];
        for i in self.f.iter_mut().flatten() {
            if remap[*i] == usize::MAX {
                remap[*i] = ids.len();
                ids.push(*i)
            }
            *i = remap[*i]
        }
        self.remap(&ids)
    }
    fn write(&self, doc: &mut J, bin: &mut Vec<u8>, prim: &mut J) -> R<()> {
        let mut attrs = obj([]);
        let mut targets = prim["targets"].clone();
        attrs["POSITION"] = crate::assemble::vector_accessor(doc, bin, &self.p, true)?;
        let generated;
        let n = if self.normals.is_empty() {
            generated = normals(&self.p, &self.f);
            &generated
        } else {
            &self.normals
        };
        attrs["NORMAL"] = crate::assemble::vector_accessor(doc, bin, n, false)?;
        for a in &self.attrs {
            if a.name == "POSITION"
                && let Some(k) = a.target
                && let J::Arr(ts) = &mut targets
            {
                let values = a
                    .values
                    .iter()
                    .map(|v| V(v[0], v[1], v[2]))
                    .collect::<Vec<_>>();
                ts[k]["POSITION"] = crate::assemble::vector_accessor(doc, bin, &values, true)?;
                continue;
            }
            let bytes: Vec<_> = a
                .values
                .iter()
                .flat_map(|row| {
                    row[..a.width]
                        .iter()
                        .flat_map(|x| (*x as f32).to_le_bytes())
                })
                .collect();
            let id = accessor(
                doc,
                bin,
                &bytes,
                ["", "SCALAR", "VEC2", "VEC3", "VEC4"][a.width],
                self.p.len(),
                5126,
            )?;
            if let Some(k) = a.target {
                if let J::Arr(v) = &mut targets {
                    v[k][&a.name[..]] = id
                }
            } else {
                attrs[&a.name[..]] = id
            }
        }
        if !self.skin.is_empty() {
            let (mut joints, mut ws) = (vec![], vec![]);
            for row in &self.skin {
                for i in 0..4 {
                    let (j, w) = row.get(i).copied().unwrap_or_default();
                    joints.extend(u16::try_from(j)?.to_le_bytes());
                    ws.extend((w as f32).to_le_bytes())
                }
            }
            attrs["JOINTS_0"] = accessor(doc, bin, &joints, "VEC4", self.p.len(), 5123)?;
            attrs["WEIGHTS_0"] = accessor(doc, bin, &ws, "VEC4", self.p.len(), 5126)?;
        }
        let ix: Vec<_> = self
            .f
            .iter()
            .flatten()
            .flat_map(|i| (*i as u32).to_le_bytes())
            .collect();
        prim["indices"] = accessor(doc, bin, &ix, "SCALAR", self.f.len() * 3, 5125)?;
        prim["attributes"] = attrs;
        prim["mode"] = num(4);
        if targets != J::Null {
            prim["targets"] = targets
        }
        Ok(())
    }
}

fn external(g: &mut Geometry, mode: &str, j: &J, target: usize, unwrap: bool, dst: &Path) -> R<()> {
    let mut objfile = crate::Output::staged(dst.with_extension("input.obj").as_path(), "obj")?;
    {
        let mut w = std::io::BufWriter::new(&mut objfile.file);
        for p in &g.p {
            writeln!(w, "v {} {} {}", p.0, p.1, p.2)?
        }
        for &[a, b, c] in &g.f {
            writeln!(w, "f {} {} {}", a + 1, b + 1, c + 1)?
        }
        w.flush()?
    }
    let folder = dst.parent().unwrap_or(Path::new("."));
    let out = crate::Output::staged(&dst.with_extension("mesh.glb"), "glb")?;
    let intermediate;
    let mut input = &objfile.tmp;
    let mut script = String::new();
    if mode == "instant_meshes" {
        let path = tool_path(j)?;
        if !path.is_file() {
            return fail(&format!(
                "install Instant Meshes at {} or set tool_path",
                path.display()
            ));
        }
        intermediate = crate::Output::staged(&dst.with_extension("remesh.obj"), "obj")?;
        let result = crate::system::child_output(
            Command::new(path)
                .args(["-r", "6", "-p", "3", "-f", &target.to_string(), "-o"])
                .arg(&intermediate.tmp)
                .arg(input)
                .stdin(Stdio::null()),
        )?;
        if !result.status.success() {
            return fail(&format!(
                "Instant Meshes failed: {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        input = &intermediate.tmp;
    } else {
        script = format!(
            " | remesh(voxel_size={}) | decimate(faces={target})",
            j["voxel_size"].opt_f(0.)?
        )
    }
    if unwrap {
        script.push_str(" | unwrap()")
    }
    if j["smooth_iters"].opt_u(1)? > 0 {
        script.push_str(" | smooth()")
    }
    let job = obj([
        (
            "args",
            arr([
                st("eval"),
                st("--strict"),
                st("--out"),
                st(&out.tmp.to_string_lossy()),
                st("-"),
            ]),
        ),
        ("cwd", st(&folder.to_string_lossy())),
        (
            "stdin",
            st(&format!(
                "part = load({}){script}",
                st(&input
                    .file_name()
                    .ok_or("missing OBJ name")?
                    .to_string_lossy())
                .dump()
            )),
        ),
    ]);
    let result = crate::forma::execute(&job)?;
    if result["exit_code"].u()? != 0 {
        return fail(&format!("Forma remesh failed: {}", result.dump()));
    }
    let mesh = Model::load(&out.tmp)?;
    let part = mesh.meshes.first().ok_or("external remesh empty")?;
    if mesh.meshes.len() != 1 {
        return fail("external remesh produced multiple primitives");
    }
    let mut samples: Vec<_> =
        g.p.iter()
            .enumerate()
            .map(|(vertex, &p)| Sample { p, mesh: 0, vertex })
            .collect();
    tree(&mut samples, 0);
    let ids: Vec<_> = part
        .verts
        .iter()
        .map(|&p| {
            let mut best = (f64::INFINITY, samples[0]);
            nearest(&samples, p, 0, &mut best);
            best.1.vertex
        })
        .collect();
    g.remap(&ids);
    g.p = part.verts.clone();
    g.normals = part.normals.clone();
    g.f = part.triangles.clone();
    if unwrap {
        let id = part
            .uv
            .iter()
            .find(|p| p.0 == 0)
            .ok_or("Forma did not produce UVs")?
            .1;
        g.set_uv(
            mesh.uv(id, g.p.len())?
                .iter()
                .map(|uv| [uv[0], uv[1], 0., 0.])
                .collect(),
        )
    }
    Ok(())
}
// Rebuild referenced core glTF data. Unknown extensions may address tables by index.
fn compact_buffers(doc: &mut J, bin: &[u8]) -> R<Vec<u8>> {
    fn remap(id: &mut J, old: &[J], used: &mut BTreeMap<usize, usize>, new: &mut Vec<J>) -> R<()> {
        if *id == J::Null {
            return Ok(());
        }
        let i = id.u()?;
        let entry = old.get(i).ok_or("invalid resource reference")?;
        *id = num(*used.entry(i).or_insert_with(|| {
            new.push(entry.clone());
            new.len() - 1
        }));
        Ok(())
    }
    let old = std::mem::take(&mut doc["accessors"]);
    let mut used = BTreeMap::new();
    let mut acc = vec![];
    let mut keep = |a: &mut J| remap(a, old.items()?, &mut used, &mut acc);
    if let J::Arr(ms) = &mut doc["meshes"] {
        for m in ms {
            if let J::Arr(ps) = &mut m["primitives"] {
                for p in ps {
                    if let J::Obj(attrs) = &mut p["attributes"] {
                        for a in attrs.values_mut() {
                            keep(a)?
                        }
                    }
                    if let J::Arr(ts) = &mut p["targets"] {
                        for t in ts {
                            if let J::Obj(attrs) = t {
                                for a in attrs.values_mut() {
                                    keep(a)?
                                }
                            }
                        }
                    }
                    if p["indices"] != J::Null {
                        keep(&mut p["indices"])?
                    }
                }
            }
        }
    }
    if let J::Arr(ss) = &mut doc["skins"] {
        for skin in ss {
            if skin["inverseBindMatrices"] != J::Null {
                keep(&mut skin["inverseBindMatrices"])?
            }
        }
    }
    if let J::Arr(animations) = &mut doc["animations"] {
        for a in animations {
            if let J::Arr(ss) = &mut a["samplers"] {
                for s in ss {
                    keep(&mut s["input"])?;
                    keep(&mut s["output"])?
                }
            }
        }
    }
    let old = std::mem::take(&mut doc["bufferViews"]);
    let mut used = BTreeMap::new();
    let mut views = vec![];
    let mut view = |v: &mut J| remap(v, old.items()?, &mut used, &mut views);
    for a in &mut acc {
        view(&mut a["bufferView"])?
    }
    if let J::Arr(images) = &mut doc["images"] {
        for image in images {
            if image["bufferView"] != J::Null {
                view(&mut image["bufferView"])?
            }
        }
    }
    let mut bytes = vec![];
    for v in &mut views {
        let start = v["byteOffset"].opt_u(0)?;
        let len = v["byteLength"].u()?;
        let off = crate::buffers::append(
            &mut bytes,
            bin.get(start..start + len).ok_or("invalid retained view")?,
        )?;
        v["byteOffset"] = num(off)
    }
    doc["accessors"] = J::Arr(acc);
    doc["bufferViews"] = J::Arr(views);
    Ok(bytes)
}
pub fn tool_path(j: &J) -> R<PathBuf> {
    Ok(if let Ok(p) = j["tool_path"].s() {
        PathBuf::from(p)
    } else {
        crate::forma::binary()?
            .parent()
            .and_then(Path::parent)
            .ok_or("missing tools directory")?
            .join(if cfg!(windows) {
                "instant_meshes/Instant Meshes.exe"
            } else {
                "instant_meshes/Instant Meshes"
            })
    })
}
pub fn execute(m: &Model, j: &J) -> R<J> {
    let mode = j["mode"].s().unwrap_or("skin_aware");
    let ratio = j["ratio"].opt_f(0.5)?;
    let protect = j["joint_protect"].opt_f(4.)?;
    let iters = j["smooth_iters"].opt_u(1)?;
    let skin = j["preserve_skin"] != J::Bool(false);
    let unwrap = if j["unwrap_uv"] == J::Null {
        mode == "voxel"
    } else {
        j["unwrap_uv"].flag()?
    };
    if !matches!(mode, "skin_aware" | "instant_meshes" | "voxel")
        || !(0.05..=1.).contains(&ratio)
        || protect < 1.
        || iters > 10
        || j["voxel_size"].opt_f(0.)? < 0.
    {
        return fail("invalid retopo options");
    }
    let before: usize = m.meshes.iter().map(|s| s.triangles.len()).sum();
    if before == 0 {
        return fail("retopo needs triangles");
    }
    let goal = j["target_faces"].opt_u(((before as f64 * ratio).round() as usize).max(1))?;
    if goal == 0 {
        return fail("target_faces must be positive");
    }
    let dst = Path::new(j["output"].s()?);
    let mut doc = m.doc.clone();
    let mut bin = m.bin.clone();
    let (mut after, mut va, mut vb) = (0, 0, 0);
    let mut group = BTreeMap::<usize, Vec<&Mesh>>::new();
    for mesh in &m.meshes {
        group.entry(mesh.node).or_default().push(mesh)
    }
    let mut uses = vec![0; m.doc["meshes"].items()?.len()];
    for n in m.doc["nodes"].items()? {
        if let Ok(mid) = n["mesh"].u() {
            *uses.get_mut(mid).ok_or("invalid mesh reference")? += 1
        }
    }
    let grid = (m.meshes.len() as f64).sqrt().ceil() as usize;
    let mut chart = 0;
    for (node, meshes) in group {
        let mid = m.doc["nodes"].items()?[node]["mesh"].u()?;
        let mut data = m.doc["meshes"].items()?[mid].clone();
        if let J::Arr(ps) = &mut data["primitives"] {
            for (mesh, prim) in meshes.iter().zip(ps) {
                let mut g = Geometry::read(m, mesh, prim, skin)?;
                let target =
                    ((goal as f64 * g.f.len() as f64 / before as f64).round() as usize).max(1);
                vb += g.p.len();
                if mode == "skin_aware" {
                    g.simplify(target, protect, iters)?;
                    if unwrap {
                        g.atlas()
                    }
                } else {
                    external(&mut g, mode, j, target, unwrap, dst)?
                }
                if g.f.is_empty() {
                    return fail("empty retopology result");
                }
                if unwrap && grid > 1 {
                    for a in g.attrs.iter_mut().filter(|a| a.name == "TEXCOORD_0") {
                        for uv in &mut a.values {
                            uv[0] = (uv[0] + (chart % grid) as f64) / grid as f64;
                            uv[1] = (uv[1] + (chart / grid) as f64) / grid as f64;
                        }
                    }
                }
                chart += 1;
                va += g.p.len();
                after += g.f.len();
                g.write(&mut doc, &mut bin, prim)?;
            }
        }
        uses[mid] -= 1;
        let id = if uses[mid] == 0 {
            let J::Arr(ms) = &mut doc["meshes"] else {
                return fail("missing meshes");
            };
            ms[mid] = data;
            mid
        } else {
            doc["meshes"].push(data)?
        };
        if let J::Arr(ns) = &mut doc["nodes"] {
            ns[node]["mesh"] = num(id);
            if !skin && let J::Obj(n) = &mut ns[node] {
                n.remove("skin");
            }
        }
    }
    if doc["extensionsUsed"]
        .list()?
        .iter()
        .all(|e| e.s().ok() == Some("KHR_mesh_quantization"))
    {
        bin = compact_buffers(&mut doc, &bin)?;
    }
    let out = crate::model::write_glb(doc, &bin, &[], dst)?;
    Model::load(&out.tmp)?;
    out.finish()?;
    Ok(obj([
        ("faces_before", num(before)),
        ("faces_after", num(after)),
        ("verts_before", num(vb)),
        ("verts_after", num(va)),
        (
            "reduction_pct",
            J::Num(100. * (1. - after as f64 / before as f64)),
        ),
        ("mode", st(mode)),
        (
            "skin_preserved",
            J::Bool(skin && m.meshes.iter().any(|m| !m.binds.is_empty())),
        ),
        ("uv_generated", J::Bool(unwrap)),
    ]))
}
