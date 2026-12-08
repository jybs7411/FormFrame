//! Temporal continuity & world interaction: multi-GLB `beats` + `chain_root`, `state_out` →
//! `initial_state`, `material_keys` (CPU + GPU when available), `proximity_triggers` + `events_out`,
//! `actors[].ik_targets` / `clip-edit` `ik_targets`, trigger-driven `look_at`, and `sample_fps`.
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}
impl Val {
    fn get(&self, k: &str) -> &Val {
        match self {
            Val::Obj(m) => m.get(k).unwrap_or(&Val::Null),
            _ => &Val::Null,
        }
    }
    fn f(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn s(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => panic!("expected string, got {self:?}"),
        }
    }
    fn a(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
        }
    }
    fn v3(&self) -> [f64; 3] {
        let a = self.a();
        [a[0].f(), a[1].f(), a[2].f()]
    }
}
struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn str(&mut self) -> String {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                let e = self.b[self.i];
                self.i += 1;
                s.push(match e {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    other => other,
                });
            } else {
                s.push(c);
            }
        }
        String::from_utf8(s).unwrap()
    }
    fn val(&mut self) -> Val {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        return Val::Obj(m);
                    }
                    let k = self.str();
                    self.ws();
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Val::Arr(a);
                    }
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'"' => Val::Str(self.str()),
            b't' => {
                self.i += 4;
                Val::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Val::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Val::Null
            }
            _ => {
                let s = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                Val::Num(
                    std::str::from_utf8(&self.b[s..self.i])
                        .unwrap()
                        .parse()
                        .unwrap(),
                )
            }
        }
    }
}
fn parse_json(s: &str) -> Val {
    Parser {
        b: s.as_bytes(),
        i: 0,
    }
    .val()
}
fn read_json(p: &Path) -> Val {
    parse_json(&fs::read_to_string(p).unwrap())
}

fn binary_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_formframe"))
}
fn temp_dir(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test_temporal_continuity")
        .join(name);
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}
fn run_raw(cwd: &Path, json: &str) -> (i32, Val) {
    let mut child = Command::new(binary_path())
        .current_dir(cwd)
        .args(["submit", "--standalone", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(json.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    (out.status.code().unwrap_or(1), parse_json(&stdout))
}
fn run(cwd: &Path, json: &str) -> Val {
    let (code, v) = run_raw(cwd, json);
    assert_eq!(code, 0, "formframe failed for job {json}\n -> {v:?}");
    assert_eq!(v.get("error"), &Val::Null, "unexpected error: {v:?}");
    v.get("result").clone()
}

fn decode_png_rgb(path: &Path) -> (usize, usize, Vec<[u8; 3]>) {
    let data = fs::read(path).unwrap();
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
    let mut chunks = &data[8..];
    let (mut w, mut h, mut channels) = (0usize, 0usize, 3usize);
    let mut stream = Vec::new();
    while !chunks.is_empty() {
        let n = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let kind = &chunks[4..8];
        let payload = &chunks[8..8 + n];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(payload[..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(payload[4..8].try_into().unwrap()) as usize;
                channels = if payload[9] == 6 { 4 } else { 3 };
            }
            b"IDAT" => stream.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        chunks = &chunks[12 + n..];
    }
    let mut blocks = &stream[2..];
    let mut raw = Vec::new();
    loop {
        let flag = blocks[0];
        let n = u16::from_le_bytes(blocks[1..3].try_into().unwrap()) as usize;
        raw.extend_from_slice(&blocks[5..5 + n]);
        blocks = &blocks[5 + n..];
        if flag & 1 == 1 {
            break;
        }
    }
    let stride = 1 + w * channels;
    assert_eq!(
        raw.len(),
        h * stride,
        "only stored (uncompressed) PNG supported"
    );
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for p in raw[y * stride + 1..(y + 1) * stride].chunks_exact(channels) {
            px.push([p[0], p[1], p[2]]);
        }
    }
    (w, h, px)
}
fn center_luma(path: &Path) -> f64 {
    let (w, h, px) = decode_png_rgb(path);
    let mut sum = 0.;
    let mut n = 0.;
    for y in h * 3 / 8..h * 5 / 8 {
        for x in w * 3 / 8..w * 5 / 8 {
            let p = px[y * w + x];
            sum += 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
            n += 1.;
        }
    }
    sum / n
}
fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

// ---------------------------------------------------------------------------------------------
// Minimal glTF writer: skinned boxes per bone + translation/rotation animations, or a static prop.
struct Bone {
    name: &'static str,
    parent: Option<usize>,
    t: [f32; 3],
}
struct Chan {
    bone: usize,
    path: &'static str,
    times: Vec<f32>,
    vals: Vec<Vec<f32>>,
}
struct Anim {
    name: &'static str,
    chans: Vec<Chan>,
}
struct Bin(Vec<u8>, Vec<String>, Vec<String>);
impl Bin {
    fn view(&mut self, bytes: &[u8]) -> usize {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        let off = self.0.len();
        self.0.extend_from_slice(bytes);
        self.1.push(format!(
            r#"{{"buffer":0,"byteOffset":{off},"byteLength":{}}}"#,
            bytes.len()
        ));
        self.1.len() - 1
    }
    fn acc(&mut self, bytes: &[u8], ctype: u32, count: usize, ty: &str, extra: &str) -> usize {
        let v = self.view(bytes);
        self.2.push(format!(
            r#"{{"bufferView":{v},"componentType":{ctype},"count":{count},"type":"{ty}"{extra}}}"#
        ));
        self.2.len() - 1
    }
}
fn f32s(v: impl IntoIterator<Item = f32>) -> Vec<u8> {
    v.into_iter().flat_map(f32::to_le_bytes).collect()
}
fn box_verts(lo: [f32; 3], hi: [f32; 3], base: u16, out: &mut Vec<[f32; 3]>, tris: &mut Vec<u16>) {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    out.extend([
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ]);
    for t in [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ] {
        tris.extend(t.map(|i| base + i));
    }
}
fn write_gltf(
    dir: &Path,
    name: &str,
    bones: &[Bone],
    parts: &[(usize, [f32; 3], [f32; 3])],
    anims: &[Anim],
    material: &str,
    color: [f32; 3],
) {
    let world = |i: usize| {
        let mut p = [0f32; 3];
        let mut k = Some(i);
        while let Some(b) = k {
            for c in 0..3 {
                p[c] += bones[b].t[c];
            }
            k = bones[b].parent;
        }
        p
    };
    let (mut verts, mut tris, mut joints, mut weights) = (vec![], vec![], vec![], vec![]);
    for &(bone, lo, hi) in parts {
        let base = verts.len() as u16;
        box_verts(lo, hi, base, &mut verts, &mut tris);
        for _ in 0..8 {
            joints.push([bone as u8, 0, 0, 0]);
            weights.push([1f32, 0., 0., 0.]);
        }
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in &verts {
        for c in 0..3 {
            lo[c] = lo[c].min(v[c]);
            hi[c] = hi[c].max(v[c]);
        }
    }
    let mut bin = Bin(vec![], vec![], vec![]);
    let pos = bin.acc(
        &f32s(verts.iter().flatten().copied()),
        5126,
        verts.len(),
        "VEC3",
        &format!(
            r#","min":[{},{},{}],"max":[{},{},{}]"#,
            lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
        ),
    );
    let jnt = bin.acc(&joints.concat(), 5121, verts.len(), "VEC4", "");
    let wgt = bin.acc(
        &f32s(weights.iter().flatten().copied()),
        5126,
        verts.len(),
        "VEC4",
        "",
    );
    let idx = bin.acc(
        &tris
            .iter()
            .flat_map(|i| i.to_le_bytes())
            .collect::<Vec<_>>(),
        5123,
        tris.len(),
        "SCALAR",
        "",
    );
    let ibm = bin.acc(
        &f32s((0..bones.len()).flat_map(|i| {
            let w = world(i);
            [
                1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., -w[0], -w[1], -w[2], 1.,
            ]
        })),
        5126,
        bones.len(),
        "MAT4",
        "",
    );
    let mut anim_json = vec![];
    for a in anims {
        let mut samplers = vec![];
        let mut channels = vec![];
        for (ci, c) in a.chans.iter().enumerate() {
            let tmax = c.times.iter().cloned().fold(0f32, f32::max);
            let input = bin.acc(
                &f32s(c.times.iter().copied()),
                5126,
                c.times.len(),
                "SCALAR",
                &format!(r#","min":[0],"max":[{tmax}]"#),
            );
            let ty = if c.path == "rotation" { "VEC4" } else { "VEC3" };
            let output = bin.acc(
                &f32s(c.vals.iter().flatten().copied()),
                5126,
                c.vals.len(),
                ty,
                "",
            );
            samplers.push(format!(
                r#"{{"input":{input},"output":{output},"interpolation":"LINEAR"}}"#
            ));
            channels.push(format!(
                r#"{{"sampler":{ci},"target":{{"node":{},"path":"{}"}}}}"#,
                c.bone + 1,
                c.path
            ));
        }
        anim_json.push(format!(
            r#"{{"name":"{}","samplers":[{}],"channels":[{}]}}"#,
            a.name,
            samplers.join(","),
            channels.join(",")
        ));
    }
    let mut nodes = vec![r#"{"name":"Body","mesh":0,"skin":0}"#.to_owned()];
    for (i, b) in bones.iter().enumerate() {
        let kids: Vec<String> = bones
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent == Some(i))
            .map(|(k, _)| (k + 1).to_string())
            .collect();
        nodes.push(format!(
            r#"{{"name":"{}","translation":[{},{},{}]{}}}"#,
            b.name,
            b.t[0],
            b.t[1],
            b.t[2],
            if kids.is_empty() {
                String::new()
            } else {
                format!(r#","children":[{}]"#, kids.join(","))
            }
        ));
    }
    let roots: Vec<String> = std::iter::once("0".to_owned())
        .chain(
            bones
                .iter()
                .enumerate()
                .filter(|(_, b)| b.parent.is_none())
                .map(|(i, _)| (i + 1).to_string()),
        )
        .collect();
    let bin_name = format!("{name}.bin");
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[{}]}}],"nodes":[{}],
"skins":[{{"joints":[{}],"inverseBindMatrices":{ibm}}}],
"materials":[{{"name":"{material}","pbrMetallicRoughness":{{"baseColorFactor":[{},{},{},1],"metallicFactor":0,"roughnessFactor":0.8}}}}],
"meshes":[{{"name":"{name}_mesh","primitives":[{{"attributes":{{"POSITION":{pos},"JOINTS_0":{jnt},"WEIGHTS_0":{wgt}}},"indices":{idx},"material":0}}]}}],
"animations":[{}],
"buffers":[{{"byteLength":{},"uri":"{bin_name}"}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        roots.join(","),
        nodes.join(","),
        (1..=bones.len())
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(","),
        color[0],
        color[1],
        color[2],
        anim_json.join(","),
        bin.0.len(),
        bin.1.join(","),
        bin.2.join(","),
    );
    fs::write(dir.join(&bin_name), &bin.0).unwrap();
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

const HIPS: usize = 0;
const UPPER: usize = 5;
fn hero_bones(extra_tail: bool) -> Vec<Bone> {
    let mut b = vec![
        Bone {
            name: "hips",
            parent: None,
            t: [0., 1., 0.],
        },
        Bone {
            name: "spine",
            parent: Some(0),
            t: [0., 0.2, 0.],
        },
        Bone {
            name: "chest",
            parent: Some(1),
            t: [0., 0.2, 0.],
        },
        Bone {
            name: "neck",
            parent: Some(2),
            t: [0., 0.15, 0.],
        },
        Bone {
            name: "head",
            parent: Some(3),
            t: [0., 0.12, 0.],
        },
        Bone {
            name: "upper_arm.R",
            parent: Some(2),
            t: [-0.2, 0.05, 0.],
        },
        Bone {
            name: "forearm.R",
            parent: Some(5),
            t: [-0.3, 0., 0.],
        },
        Bone {
            name: "hand.R",
            parent: Some(6),
            t: [-0.25, 0., 0.],
        },
        Bone {
            name: "upper_arm.L",
            parent: Some(2),
            t: [0.2, 0.05, 0.],
        },
    ];
    if extra_tail {
        b.push(Bone {
            name: "tail",
            parent: Some(0),
            t: [0., -0.05, -0.15],
        });
    }
    b
}
fn hero_parts() -> Vec<(usize, [f32; 3], [f32; 3])> {
    vec![
        (0, [-0.15, 0.85, -0.1], [0.15, 1.2, 0.1]),
        (2, [-0.18, 1.2, -0.1], [0.18, 1.5, 0.1]),
        (4, [-0.1, 1.5, -0.1], [0.1, 1.75, 0.12]),
        (5, [-0.5, 1.42, -0.04], [-0.2, 1.48, 0.04]),
        (6, [-0.75, 1.42, -0.04], [-0.5, 1.48, 0.04]),
        (7, [-0.85, 1.41, -0.05], [-0.75, 1.49, 0.05]),
        (8, [0.2, 1.42, -0.04], [0.5, 1.48, 0.04]),
    ]
}
/// hero.gltf: "Walk" moves hips +Z 0→1 m over 1 s; arm hangs at rest (horizontal).
/// pack.gltf (extra `tail` bone → name-mapped retarget path): "Strafe" moves hips +X 0→0.5 m
/// and raises upper_arm.R 60° about +Z.
fn build_assets(dir: &Path) {
    write_gltf(
        dir,
        "hero",
        &hero_bones(false),
        &hero_parts(),
        &[Anim {
            name: "Walk",
            chans: vec![Chan {
                bone: HIPS,
                path: "translation",
                times: vec![0., 1.],
                vals: vec![vec![0., 1., 0.], vec![0., 1., 1.]],
            }],
        }],
        "HeroMat",
        [0.7, 0.55, 0.45],
    );
    let (s, c) = (30f32.to_radians().sin(), 30f32.to_radians().cos());
    write_gltf(
        dir,
        "pack",
        &hero_bones(true),
        &hero_parts(),
        &[Anim {
            name: "Strafe",
            chans: vec![
                Chan {
                    bone: HIPS,
                    path: "translation",
                    times: vec![0., 1.],
                    vals: vec![vec![0., 1., 0.], vec![0.5, 1., 0.]],
                },
                Chan {
                    bone: UPPER,
                    path: "rotation",
                    times: vec![0., 1.],
                    vals: vec![vec![0., 0., -s, c], vec![0., 0., -s, c]],
                },
            ],
        }],
        "HeroMat",
        [0.7, 0.55, 0.45],
    );
    // Static lamp prop (one bone, no clip) with the emissive target material.
    write_gltf(
        dir,
        "lamp",
        &[Bone {
            name: "lamp_root",
            parent: None,
            t: [0., 0., 0.],
        }],
        &[(0, [-0.4, 0.1, -0.4], [0.4, 0.9, 0.4])],
        &[],
        "lamp_diff_3",
        [0.16, 0.17, 0.17],
    );
}
fn state_shot(dir: &Path, name: &str, end: usize, body: &str) -> Val {
    let state = format!("{name}.json");
    let res = run(
        dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"{name}_cam.json","fps":30,"start_frame":0,"end_frame":{end},"state_out":"{state}",{body}}}"#
        ),
    );
    assert!(res.get("state_out").s().ends_with(&state));
    read_json(&dir.join(state))
}
fn actor<'a>(state: &'a Val, key: &str) -> &'a Val {
    state
        .get("actors")
        .a()
        .iter()
        .find(|a| a.get("key").s() == key)
        .unwrap_or_else(|| panic!("actor {key} missing in {state:?}"))
}
fn bone(state: &Val, key: &str, name: &str) -> [f64; 3] {
    actor(state, key).get("bones").get(name).v3()
}

#[test]
fn multi_glb_beats_chain_root_continuity_and_blend() {
    let dir = temp_dir("chain");
    build_assets(&dir);
    let beats = |chain: bool, fade: f64| {
        format!(
            r#""actors":[{{"model":"hero.gltf","label":"hero","beats":[{{"t0":0,"t1":1,"clip":"Walk"}},{{"t0":1,"t1":2,"clip":"Strafe","model":"pack.gltf","chain_root":{chain},"crossfade_s":{fade}}}]}}]"#
        )
    };
    let hips = |end: usize, chain: bool, fade: f64, tag: &str| {
        let s = state_shot(
            &dir,
            &format!("chain_{tag}_{end}"),
            end,
            &beats(chain, fade),
        );
        (actor(&s, "hero").get("root").get("pos").v3(), s)
    };
    // Hard cut (no crossfade): the chained origin continues exactly from the Walk end point.
    let (p29, _) = hips(29, true, 0., "hard");
    let (p30, s30) = hips(30, true, 0., "hard");
    let (p31, _) = hips(31, true, 0., "hard");
    let (p60, s60) = hips(60, true, 0., "hard");
    assert!(dist(p29, [0., 1., 29. / 30.]) < 1e-4, "p29={p29:?}");
    assert!(dist(p30, [0., 1., 1.]) < 1e-4, "p30={p30:?}");
    assert!(dist(p31, [0.5 / 30., 1., 1.]) < 1e-4, "p31={p31:?}");
    assert!(dist(p60, [0.5, 1., 1.]) < 1e-4, "p60={p60:?}");
    assert!(dist(p29, p30) < 0.05 && dist(p30, p31) < 0.05);
    assert_eq!(actor(&s30, "hero").get("clip").s(), "Strafe");
    assert_eq!(actor(&s60, "hero").get("clip").s(), "Strafe");
    // Control: without chain_root the second beat restarts at the origin (1 m pop).
    let (c29, _) = hips(29, false, 0., "ctrl");
    let (c30, _) = hips(30, false, 0., "ctrl");
    assert!(
        dist(c29, c30) > 0.9,
        "control should jump: {c29:?} -> {c30:?}"
    );

    // Crossfaded chain: root stays continuous and the external-GLB arm pose blends in smoothly.
    let mut hand_y = vec![];
    let mut roots = vec![];
    let frames = [29usize, 30, 33, 36, 40];
    for end in frames {
        let (p, s) = hips(end, true, 0.2, "fade");
        roots.push(p);
        hand_y.push(bone(&s, "hero", "hand.R")[1]);
    }
    // Max authored root speed is 1 m/s (1/30 m per frame); allow that per elapsed frame.
    for (k, w) in roots.windows(2).enumerate() {
        let gap = (frames[k + 1] - frames[k]) as f64;
        assert!(
            dist(w[0], w[1]) <= gap / 30. + 1e-6,
            "root pop during crossfade: {roots:?}"
        );
    }
    assert!(
        (hand_y[0] - 1.45).abs() < 1e-3,
        "walk arm at rest: {hand_y:?}"
    );
    assert!(
        hand_y[1] < hand_y[2] && hand_y[2] < hand_y[3],
        "arm must rise monotonically during the crossfade: {hand_y:?}"
    );
    // Fully blended: arm raised 60° → hand 0.55*sin60 above the shoulder.
    let raised = 1.45 + 0.55 * 60f64.to_radians().sin();
    assert!(
        (hand_y[3] - raised).abs() < 1e-3 && (hand_y[4] - raised).abs() < 1e-3,
        "{hand_y:?}"
    );
}

#[test]
fn state_out_initial_state_inherit_continuity() {
    let dir = temp_dir("state");
    build_assets(&dir);
    let scene = r#""point_lights":[{"id":"lamp","pos":[0,2,1],"range":6}],
        "light_keys":[{"frame":0,"point_lights":[{"id":"lamp","intensity":1.0,"color":[1,1,1]}]},{"frame":30,"point_lights":[{"id":"lamp","intensity":7.5,"color":[1,0.5,0.2]}]}],
        "material_keys":[{"frame":0,"match":"lamp_diff_3","emissive":[0,0,0]},{"frame":30,"match":"lamp_diff_3","emissive":[2,1,0]}],
        "proximity_triggers":[{"id":"door","actor":"hero","pos":[0,1,1],"radius":0.3,"actions":[{"light_id":"lamp","intensity":7.5}]}]"#;
    // Cut A renders pixels (materials loaded) and saves the world at its last frame.
    let a = run(
        &dir,
        &format!(
            r#"{{"op":"shot","output":"cut_a.png","frame":30,"size":48,"fps":30,"quality":"fast","lighting":"studio",
            "state_out":"cut_a_state.json","events_out":"cut_a_events.json",
            "actors":[{{"model":"hero.gltf","label":"hero","clip":"Walk"}},{{"model":"lamp.gltf","label":"lamp","offset":[1.5,0,1]}}],{scene}}}"#
        ),
    );
    assert!(a.get("state_out").s().ends_with("cut_a_state.json"));
    let sa = read_json(&dir.join("cut_a_state.json"));
    let root_a = actor(&sa, "hero").get("root").get("pos").v3();
    assert!(dist(root_a, [0., 1., 1.]) < 1e-4, "{root_a:?}");
    let light = |s: &Val| {
        s.get("lights")
            .a()
            .iter()
            .find(|l| l.get("id").s() == "lamp")
            .unwrap()
            .clone()
    };
    assert!((light(&sa).get("intensity").f() - 7.5).abs() < 1e-9);
    let mat = |s: &Val| {
        s.get("materials")
            .a()
            .iter()
            .find(|m| m.get("match").s() == "lamp_diff_3")
            .unwrap()
            .get("emissive")
            .v3()
    };
    assert!(dist(mat(&sa), [2., 1., 0.]) < 1e-9, "{:?}", mat(&sa));
    let trig_a = &sa.get("triggers").a()[0];
    assert_eq!(trig_a.get("inside"), &Val::Bool(true));

    // Cut B: no light intensity/colour, no material_keys → inherited; hero continues from cut A.
    let body_b = r#""initial_state":"cut_a_state.json",
        "actors":[{"model":"hero.gltf","label":"hero","clip":"Walk","inherit_state":true},{"model":"lamp.gltf","label":"lamp","offset":[1.5,0,1]}],
        "point_lights":[{"id":"lamp","pos":[0,2,1],"range":6}],
        "proximity_triggers":[{"id":"door","actor":"hero","pos":[0,1,1],"radius":0.3,"actions":[{"light_id":"lamp","intensity":7.5}]}],
        "events_out":"cut_b_events.json""#;
    let b0 = state_shot(&dir, "cut_b0", 0, body_b);
    let root_b = actor(&b0, "hero").get("root").get("pos").v3();
    assert!(
        dist(root_a, root_b) < 1e-6,
        "cut boundary pop: {root_a:?} vs {root_b:?}"
    );
    assert!((light(&b0).get("intensity").f() - 7.5).abs() < 1e-9);
    assert!(dist(light(&b0).get("color").v3(), [1., 0.5, 0.2]) < 1e-9);
    let b0_mats = b0.get("materials").a();
    assert!(
        b0_mats.iter().any(|m| m.get("match").s() == "lamp_diff_3"
            && dist(m.get("emissive").v3(), [2., 1., 0.]) < 1e-9),
        "material emission must be inherited: {b0_mats:?}"
    );
    let trig_b = &b0.get("triggers").a()[0];
    assert_eq!(trig_b.get("inside"), &Val::Bool(true));
    assert!((trig_b.get("level").f() - 1.).abs() < 1e-9);
    // Already inside at the cut: no duplicate "enter" event (no double click SFX).
    let ev_b = read_json(&dir.join("cut_b_events.json"));
    assert!(
        ev_b.get("events")
            .a()
            .iter()
            .all(|e| e.get("kind").s() != "enter")
    );
    // Continues walking: after one more second the hips advanced another metre.
    let b30 = state_shot(
        &dir,
        "cut_b30",
        30,
        &body_b.replace("cut_b_events", "cut_b30_events"),
    );
    let root_b30 = actor(&b30, "hero").get("root").get("pos").v3();
    assert!(dist(root_b30, [0., 1., 2.]) < 1e-4, "{root_b30:?}");
    // inherit_state without initial_state is rejected with a hint.
    let (code, v) = run_raw(
        &dir,
        r#"{"op":"shot","passes":[],"camera_out":"x.json","actors":[{"model":"hero.gltf","inherit_state":true}]}"#,
    );
    assert_eq!(code, 1);
    assert!(v.get("error").s().contains("initial_state"), "{v:?}");
}

fn material_key_job(renderer: &str, out: &str, lighting: &str) -> String {
    format!(
        r#"{{"op":"shot","renderer":"{renderer}","output":"{out}","format":"png_seq","start_frame":0,"end_frame":3,"fps":30,"size":64,
        "quality":"fast","lighting":"{lighting}","floor":false,
        "actors":[{{"model":"lamp.gltf"}}],
        "camera":{{"pos":[0,0.5,2.2],"target":[0,0.5,0],"fov_deg":40}},
        "material_keys":[{{"frame":0,"match":"lamp_diff_3","emissive":[0,0,0],"color":[0.16,0.17,0.17],"curve":"step"}},
                         {{"frame":2,"match":"lamp_diff_3","emissive":[6,6,5],"color":[0.16,0.17,0.17]}}]}}"#
    )
}
#[test]
fn material_keys_drive_emission_cpu_and_gpu() {
    let dir = temp_dir("material_keys");
    build_assets(&dir);
    let check = |res: &Val, out: &str| {
        let l: Vec<f64> = (0..4)
            .map(|f| center_luma(&dir.join(out).join(format!("rgb_{f:04}.png"))))
            .collect();
        assert!(
            (l[0] - l[1]).abs() < 1.0,
            "step key holds frame 0 value: {l:?}"
        );
        assert!(
            l[2] > l[0] + 60.,
            "emission must light the lamp at frame 2: {l:?}"
        );
        assert!((l[2] - l[3]).abs() < 1.0, "{l:?}");
        assert!(res.get("frames").f() == 4.);
        eprintln!(
            "material_keys {} ({:?}) center luma per frame: {l:?}",
            res.get("renderer").s(),
            res.get("gpu_device")
        );
        l
    };
    // An unchanged key (frame 0 repeats the authored glTF values) must not alter the look.
    let baseline = |renderer: &str, lighting: &str| -> (String, f64) {
        let out = format!("base_{renderer}_{lighting}.png");
        let res = run(
            &dir,
            &format!(
                r#"{{"op":"shot","renderer":"{renderer}","output":"{out}","frame":0,"size":64,"quality":"fast","lighting":"{lighting}",
                "floor":false,"actors":[{{"model":"lamp.gltf"}}],"camera":{{"pos":[0,0.5,2.2],"target":[0,0.5,0],"fov_deg":40}}}}"#
            ),
        );
        (
            res.get("renderer").s().to_owned(),
            center_luma(&dir.join(out)),
        )
    };
    for lighting in ["studio", "legacy"] {
        let cpu_out = format!("cpu_{lighting}");
        let cpu = run(&dir, &material_key_job("cpu", &cpu_out, lighting));
        assert_eq!(cpu.get("renderer").s(), "cpu");
        let cpu_l = check(&cpu, &cpu_out);
        let (_, cpu_base) = baseline("cpu", lighting);
        assert!(
            (cpu_l[0] - cpu_base).abs() < 0.5,
            "unchanged key altered the CPU look ({lighting}): {cpu_base} vs {cpu_l:?}"
        );
        let gpu_out = format!("gpu_{lighting}");
        let gpu = run(&dir, &material_key_job("auto", &gpu_out, lighting));
        if gpu.get("renderer").s() == "gpu" {
            let gpu_l = check(&gpu, &gpu_out);
            let (r, gpu_base) = baseline("gpu", lighting);
            assert_eq!(r, "gpu");
            assert!(
                (gpu_l[0] - gpu_base).abs() < 0.5,
                "unchanged key altered the GPU look ({lighting}): {gpu_base} vs {gpu_l:?}"
            );
            if lighting == "studio" {
                for (c, g) in cpu_l.iter().zip(&gpu_l) {
                    assert!(
                        (c - g).abs() < 12.,
                        "CPU/GPU emission parity: {cpu_l:?} vs {gpu_l:?}"
                    );
                }
            }
        } else {
            eprintln!(
                "GPU unavailable ({:?}); material_keys GPU check skipped",
                gpu.get("renderer_fallback")
            );
        }
    }
}

#[test]
fn proximity_triggers_events_lights_and_emission() {
    let dir = temp_dir("triggers");
    build_assets(&dir);
    let scene = r#""fps":30,
        "actors":[{"model":"hero.gltf","label":"ghost","clip":"Walk"},{"model":"lamp.gltf","label":"lamp","offset":[0,0,-1.6]}],
        "point_lights":[{"id":"lamp3_pt","pos":[0,2,0.5],"range":5,"intensity":0}],
        "spot_lights":[{"id":"lamp3_spot","pos":[0,2.5,0.5],"dir":[0,-1,0],"intensity":0}],
        "proximity_triggers":[{"id":"lamp3_auto","actor":"ghost","bone":"hips","pos":[0,1,0.5],"radius":0.15,"hysteresis":0.05,
            "hold_s":0.2,"attack_s":0.06,"decay_s":0.2,"overshoot":1.35,
            "actions":[{"light_id":"lamp3_pt","intensity":16,"color":[0.6,1,0.96]},{"light_id":"lamp3_spot","intensity":30},
                       {"material_match":"lamp_diff_3","emissive":[0.6,1,0.96],"emissive_scale":12}]}]"#;
    let res = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"light_track_out":"lights.json","events_out":"events.json","start_frame":0,"end_frame":45,{scene}}}"#
        ),
    );
    // Events: enter at frame 11 (z=0.367), exit at frame 22 (z=0.733 > radius+hysteresis).
    let events = res.get("events").a();
    assert_eq!(events.len(), 2, "{events:?}");
    let (enter, exit) = (&events[0], &events[1]);
    assert_eq!(enter.get("kind").s(), "enter");
    assert_eq!(enter.get("frame").f(), 11.);
    assert!((enter.get("time_s").f() - 11. / 30.).abs() < 1e-9);
    assert_eq!(enter.get("trigger_id").s(), "lamp3_auto");
    assert_eq!(enter.get("actor").s(), "ghost");
    assert!(dist(enter.get("pos").v3(), [0., 1., 11. / 30.]) < 1e-6);
    assert_eq!(exit.get("kind").s(), "exit");
    assert_eq!(exit.get("frame").f(), 22.);
    let file = read_json(&dir.join("events.json"));
    assert_eq!(
        file.get("events"),
        res.get("events"),
        "events_out == result.events"
    );

    // Lights follow the envelope: off → overshoot → 16 while inside → hold → decay to 0.
    let track = read_json(&dir.join("lights.json"));
    let intensity = |f: usize, id: &str| {
        let row = &track.get("frames").a()[f];
        row.get("point_lights")
            .a()
            .iter()
            .chain(row.get("spot_lights").a())
            .find(|l| l.get("id").s() == id)
            .unwrap()
            .get("intensity")
            .f()
    };
    for f in 0..=11 {
        assert_eq!(intensity(f, "lamp3_pt"), 0., "frame {f}");
    }
    assert!(intensity(12, "lamp3_pt") > 16.5, "overshoot expected");
    for f in 13..=28 {
        assert!((intensity(f, "lamp3_pt") - 16.).abs() < 1e-9, "frame {f}");
        assert!((intensity(f, "lamp3_spot") - 30.).abs() < 1e-9, "frame {f}");
    }
    assert!(intensity(31, "lamp3_pt") < 16. && intensity(31, "lamp3_pt") > 0.);
    assert_eq!(intensity(40, "lamp3_pt"), 0.);

    // Emission rises automatically with the trigger (CPU pixels + state snapshot).
    let shot = |frame: usize, name: &str| {
        run(
            &dir,
            &format!(
                r#"{{"op":"shot","output":"{name}.png","frame":{frame},"size":64,"quality":"fast","lighting":"studio",
                "state_out":"{name}_state.json","camera":{{"pos":[0,0.5,0.8],"target":[0,0.5,-1.6],"fov_deg":30}},{scene}}}"#
            ),
        );
        let s = read_json(&dir.join(format!("{name}_state.json")));
        let em = s
            .get("materials")
            .a()
            .iter()
            .find(|m| m.get("match").s() == "lamp_diff_3")
            .unwrap()
            .get("emissive")
            .v3();
        (center_luma(&dir.join(format!("{name}.png"))), em)
    };
    let (off_l, off_e) = shot(5, "lamp_off");
    let (on_l, on_e) = shot(16, "lamp_on");
    assert_eq!(off_e, [0., 0., 0.]);
    assert!(dist(on_e, [7.2, 12., 11.52]) < 1e-6, "{on_e:?}");
    assert!(
        on_l > off_l + 40.,
        "lamp must glow when triggered: {off_l} -> {on_l}"
    );
}

#[test]
fn ik_targets_shot_and_clip_edit_and_triggered_look_at() {
    let dir = temp_dir("ik_look");
    build_assets(&dir);
    // Actor placed with offset + yaw: shoulder world = R(30°)·(-0.2,1.45,0) + (0.3,0,-0.2).
    let yaw = 30f64.to_radians();
    let shoulder = [-0.2 * yaw.cos() + 0.3, 1.45, 0.2 * yaw.sin() - 0.2];
    let target = [shoulder[0], 1.2, shoulder[2] + 0.3];
    let body = format!(
        r#""actors":[{{"model":"hero.gltf","label":"hero","offset":[0.3,0,-0.2],"rot_deg":[0,30,0],
            "ik_targets":[{{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[{},{},{}],"from_frame":0,"to_frame":20,"ease_out_f":4}}]}}]"#,
        target[0], target[1], target[2]
    );
    let s = state_shot(&dir, "ik_shot", 10, &body);
    let hand = bone(&s, "hero", "hand.R");
    assert!(
        dist(hand, target) < 0.02,
        "shot IK miss: {hand:?} vs {target:?}"
    );
    let res = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"ik_cam2.json","fps":30,"start_frame":0,"end_frame":16,{body}}}"#
        ),
    );
    let rep = &res.get("ik_report").a()[0];
    assert!(rep.get("frames_checked").f() >= 16.);
    assert!(rep.get("max_error_m").f() < 0.02, "{rep:?}");
    // Outside the window the arm returns to the authored pose.
    let s_after = state_shot(&dir, "ik_after", 25, &body);
    assert!((bone(&s_after, "hero", "hand.R")[1] - 1.45).abs() < 1e-6);

    // clip-edit: bake the same reach into a clip (model space; hips walk +Z).
    let ce = run(
        &dir,
        r#"{"op":"clip-edit","model":"hero.gltf","source_clip":"Walk","clip":"WalkReach","output":"reach.glb",
           "ik_targets":[{"bones":["upper_arm.R","forearm.R","hand.R"],"target_pos":[-0.45,1.2,0.5],"from_frame":5,"to_frame":25}]}"#,
    );
    assert!(
        ce.get("applied_edits")
            .a()
            .iter()
            .any(|e| e.s() == "ik_targets"),
        "{ce:?}"
    );
    assert!(ce.get("ik_report").a()[0].get("max_error_m").f() < 0.02);
    let sample = run(
        &dir,
        r#"{"op":"sample","model":"reach.glb","clip":"WalkReach","bones":["hand.R"],"frames":[5,15,25]}"#,
    );
    for row in sample.a() {
        let p = row.get("hand.R").v3();
        assert!(
            dist(p, [-0.45, 1.2, 0.5]) < 0.02,
            "clip-edit IK miss: {p:?}"
        );
    }

    // look_at on_trigger: weight 0 until the trigger's enter (frame 11), then the head turns.
    let look = r#""actors":[{"model":"hero.gltf","label":"hero","clip":"Walk",
            "look_at":{"on_trigger":"near","target":[2,1.6,0.5],"duration_s":0.2}}],
        "proximity_triggers":[{"id":"near","actor":"hero","pos":[0,1,0.5],"radius":0.15}]"#;
    let before = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"look_a.json","fps":30,"start_frame":0,"end_frame":10,{look}}}"#
        ),
    );
    let rb = &before.get("look_at_report").a()[0];
    assert!(
        rb.get("max_turn_deg").f() < 1e-6,
        "no gaze before the trigger: {rb:?}"
    );
    let after = run(
        &dir,
        &format!(
            r#"{{"op":"shot","passes":[],"camera_out":"look_b.json","fps":30,"start_frame":0,"end_frame":40,{look}}}"#
        ),
    );
    let ra = &after.get("look_at_report").a()[0];
    assert!(
        (ra.get("fire_time_s").f() - 11. / 30.).abs() < 1e-9,
        "{ra:?}"
    );
    let first = ra.get("first_turn_frame").f();
    assert!((11. ..=13.).contains(&first), "{ra:?}");
    assert!(
        ra.get("end_turn_deg").f() > 20.,
        "head should face the trigger target: {ra:?}"
    );
    assert_eq!(ra.get("on_trigger").s(), "near");
    // Head turns toward +X (target side) once triggered.
    let s_look = state_shot(&dir, "look_state", 40, look);
    let head = bone(&s_look, "hero", "head");
    let neck = bone(&s_look, "hero", "neck");
    assert!(head[0] - neck[0] >= -1e-9);
}

#[test]
fn sample_fps_quantizes_actor_pose() {
    let dir = temp_dir("stopmotion");
    build_assets(&dir);
    let render = |extra: &str, out: &str| {
        run(
            &dir,
            &format!(
                r#"{{"op":"shot","output":"{out}","format":"png_seq","start_frame":0,"end_frame":6,"fps":30,"size":64,"quality":"fast",
                "camera":{{"pos":[2.5,1.2,0.5],"target":[0,1.1,0.5],"fov_deg":45}},
                "actors":[{{"model":"hero.gltf","clip":"Walk"{extra}}}]}}"#
            ),
        );
        (0..=6)
            .map(|f| decode_png_rgb(&dir.join(out).join(format!("rgb_{f:04}.png"))).2)
            .collect::<Vec<_>>()
    };
    let stop = render(r#","sample_fps":6"#, "stop");
    for f in 1..5 {
        assert!(
            stop[f] == stop[0],
            "frames 0..4 share the 6 fps sample (frame {f})"
        );
    }
    assert!(stop[5] != stop[4], "frame 5 starts the next 6 fps sample");
    assert!(stop[6] == stop[5]);
    let smooth = render("", "smooth");
    assert!(smooth[1] != smooth[0], "control actor moves every frame");
    // State: clip time is quantized to the 1/6 s grid; the bones match inside the bucket.
    let body = r#""actors":[{"model":"hero.gltf","label":"g","clip":"Walk","sample_fps":6}]"#;
    let s1 = state_shot(&dir, "q1", 1, body);
    let s4 = state_shot(&dir, "q4", 4, body);
    let s5 = state_shot(&dir, "q5", 5, body);
    assert_eq!(actor(&s1, "g").get("clip_time_s").f(), 0.);
    assert_eq!(bone(&s1, "g", "hand.R"), bone(&s4, "g", "hand.R"));
    assert!((actor(&s5, "g").get("clip_time_s").f() - 1. / 6.).abs() < 1e-9);
    assert!(dist(bone(&s5, "g", "hips"), [0., 1., 1. / 6.]) < 1e-9);
}
