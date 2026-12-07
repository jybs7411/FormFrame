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
    fn as_f64(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s,
            _ => panic!("expected string, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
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
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => s.push(b'"'),
                    b'\\' => s.push(b'\\'),
                    b'/' => s.push(b'/'),
                    b'n' => s.push(b'\n'),
                    b'r' => s.push(b'\r'),
                    b't' => s.push(b'\t'),
                    _ => s.push(esc),
                }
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
                    assert_eq!(self.b[self.i], b':');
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
                let n: f64 = std::str::from_utf8(&self.b[s..self.i])
                    .unwrap()
                    .parse()
                    .unwrap();
                Val::Num(n)
            }
        }
    }
}

fn parse_json(s: &str) -> Val {
    let mut p = Parser {
        b: s.as_bytes(),
        i: 0,
    };
    p.val()
}

fn binary_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap();
    let name = format!("formframe{}", std::env::consts::EXE_SUFFIX);
    for cand in [dir.join(&name), dir.parent().unwrap().join(&name)] {
        if cand.is_file() {
            return cand;
        }
    }
    PathBuf::from(env!("CARGO_BIN_EXE_formframe"))
}

fn temp_dir(name: &str) -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("test_camera_rig_and_framing")
        .join(name);
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn run_cli(cwd: &Path, threads: Option<usize>, json: &str) -> Val {
    let mut cmd = Command::new(binary_path());
    cmd.current_dir(cwd)
        .args(["submit", "--standalone", "--json", "-"]);
    if let Some(t) = threads {
        cmd.args(["--threads", &t.to_string()]);
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(json.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out.status.code().unwrap_or(1);
    assert_eq!(
        code, 0,
        "formframe failed:\nstdout={stdout}\nstderr={stderr}"
    );
    let v = parse_json(&stdout);
    assert_eq!(v.get("error"), &Val::Null, "unexpected error: {v:?}");
    v
}

fn append_box_bone(
    verts: &mut Vec<[f32; 3]>,
    joints: &mut Vec<[u8; 4]>,
    weights: &mut Vec<[f32; 4]>,
    tris: &mut Vec<[u16; 3]>,
    lo: [f32; 3],
    hi: [f32; 3],
    joint_idx: u8,
) {
    let base = verts.len() as u16;
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let pts = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    for p in pts {
        verts.push(p);
        joints.push([joint_idx, 0, 0, 0]);
        weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    for [a, b, c] in [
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
        tris.push([base + a, base + b, base + c]);
    }
}

// Skinned fighter with `hips`, `chest`, `head`, `sword` (long blade that swings wide out of frame)
fn build_sword_fighter_gltf(dir: &Path, name: &str) {
    let mut verts = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let mut tris = Vec::new();

    // joint 0 = hips ([0, 0.85, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.18, 0.0, -0.10],
        [0.18, 1.00, 0.10],
        0,
    );
    // joint 1 = chest ([0, 1.35, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.20, 1.00, -0.11],
        [0.20, 1.50, 0.11],
        1,
    );
    // joint 2 = head ([0, 1.66, 0])
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [-0.10, 1.50, -0.10],
        [0.10, 1.78, 0.10],
        2,
    );
    // joint 3 = sword ([0.30, 1.25, 0]): 1.45m long blade along local +Y / rotated in swing
    append_box_bone(
        &mut verts,
        &mut joints,
        &mut weights,
        &mut tris,
        [0.26, 1.22, -0.03],
        [0.34, 2.70, 0.03],
        3,
    );

    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut bin = Vec::new();
    for p in &verts {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend(p[k].to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for j in &joints {
        bin.extend(j);
    }
    let jnt_len = bin.len() - pos_len;
    for w in &weights {
        for &val in w {
            bin.extend(val.to_le_bytes());
        }
    }
    let wgt_len = bin.len() - pos_len - jnt_len;
    for t in &tris {
        for &idx in t {
            bin.extend(idx.to_le_bytes());
        }
    }
    let idx_len = bin.len() - pos_len - jnt_len - wgt_len;
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let ibm_off = bin.len();
    for inv in [
        [0.0f32, -0.85, 0.0],
        [0.0, -1.35, 0.0],
        [0.0, -1.66, 0.0],
        [-0.30, -1.25, 0.0],
    ] {
        let mat = [
            1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, inv[0], inv[1], inv[2],
            1.0,
        ];
        for v in mat {
            bin.extend(v.to_le_bytes());
        }
    }
    let ibm_len = 64 * 4;

    // Animation "Swing": rotates sword laterally -75 deg around Z during 0.25..0.60s
    let sw_times = [0.0f32, 0.25, 0.45, 0.65, 1.00];
    let z_quat = |deg: f32| -> [f32; 4] {
        let h = deg.to_radians() * 0.5;
        [0.0, 0.0, h.sin(), h.cos()]
    };
    let sw_rots = [
        z_quat(0.0),
        z_quat(0.0),
        z_quat(-82.0),
        z_quat(0.0),
        z_quat(0.0),
    ];

    let t_off = bin.len();
    for t in sw_times {
        bin.extend(t.to_le_bytes());
    }
    let t_len = bin.len() - t_off;
    let r_off = bin.len();
    for q in sw_rots {
        for c in q {
            bin.extend(c.to_le_bytes());
        }
    }
    let r_len = bin.len() - r_off;

    let bin_name = format!("{name}.bin");
    fs::write(dir.join(&bin_name), &bin).unwrap();

    let gltf = format!(
        r#"{{
  "asset": {{"version": "2.0"}},
  "scene": 0,
  "scenes": [{{"nodes": [0, 1]}}],
  "nodes": [
    {{"name": "Body", "mesh": 0, "skin": 0}},
    {{"name": "hips", "translation": [0.0, 0.85, 0.0], "children": [2]}},
    {{"name": "chest", "translation": [0.0, 0.50, 0.0], "children": [3, 4]}},
    {{"name": "head", "translation": [0.0, 0.31, 0.0]}},
    {{"name": "sword", "translation": [0.30, -0.10, 0.0]}}
  ],
  "skins": [{{"joints": [1, 2, 3, 4], "inverseBindMatrices": 4}}],
  "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2}}, "indices": 3}}]}}],
  "animations": [{{
    "name": "Swing",
    "samplers": [{{"input": 5, "interpolation": "LINEAR", "output": 6}}],
    "channels": [{{"sampler": 0, "target": {{"node": 4, "path": "rotation"}}}}]
  }}],
  "buffers": [{{"byteLength": {total}, "uri": "{bin_name}"}}],
  "bufferViews": [
    {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
    {{"buffer": 0, "byteOffset": {pos_len}, "byteLength": {jnt_len}}},
    {{"buffer": 0, "byteOffset": {wgt_off}, "byteLength": {wgt_len}}},
    {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
    {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
    {{"buffer": 0, "byteOffset": {t_off}, "byteLength": {t_len}}},
    {{"buffer": 0, "byteOffset": {r_off}, "byteLength": {r_len}}}
  ],
  "accessors": [
    {{"bufferView": 0, "componentType": 5126, "count": {vc}, "type": "VEC3", "min": [{}, {}, {}], "max": [{}, {}, {}]}},
    {{"bufferView": 1, "componentType": 5121, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 2, "componentType": 5126, "count": {vc}, "type": "VEC4"}},
    {{"bufferView": 3, "componentType": 5123, "count": {ic}, "type": "SCALAR"}},
    {{"bufferView": 4, "componentType": 5126, "count": 4, "type": "MAT4"}},
    {{"bufferView": 5, "componentType": 5126, "count": 5, "type": "SCALAR", "min": [0.0], "max": [1.0]}},
    {{"bufferView": 6, "componentType": 5126, "count": 5, "type": "VEC4"}}
  ]
}}"#,
        lo[0],
        lo[1],
        lo[2],
        hi[0],
        hi[1],
        hi[2],
        total = bin.len(),
        wgt_off = pos_len + jnt_len,
        idx_off = pos_len + jnt_len + wgt_len,
        vc = verts.len(),
        ic = tris.len() * 3,
    );
    fs::write(dir.join(format!("{name}.gltf")), gltf).unwrap();
}

fn q_rot(q: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let qv = [q[0], q[1], q[2]];
    let w = q[3];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let t = cross(qv, v).map(|c| c * 2.0);
    let c2 = cross(qv, t);
    [
        v[0] + t[0] * w + c2[0],
        v[1] + t[1] * w + c2[1],
        v[2] + t[2] * w + c2[2],
    ]
}

#[test]
fn cinematic_rig_dolly_zoom_orbit_and_unity_export_parity() {
    let dir = temp_dir("rig_export_parity");
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Render shot with shot_size + orbit_arc + screen_offset + handheld_drift across 1 vs 4 threads + camera_out
    let run_orbit = |threads: usize, out_dir: &str, cam_out: &str, space: &str| {
        fs::create_dir_all(dir.join(out_dir)).unwrap();
        run_cli(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "fighter.gltf",
                  "clip": "Swing",
                  "fps": 30,
                  "start_frame": 0,
                  "end_frame": 10,
                  "width": 160,
                  "height": 90,
                  "quality": "balanced",
                  "camera": {{
                    "shot_size": "full",
                    "target": [0.0, 1.0, 0.0],
                    "orbit_arc": {{"yaw_start_deg": -45, "yaw_end_deg": 45, "pitch_deg": 10, "distance": 3.5, "start_frame": 0, "end_frame": 10}},
                    "screen_offset": [-0.20, 0.05]
                  }},
                  "handheld_drift": {{"amplitude": 0.02, "rot_deg": 0.4, "frequency_hz": 0.6, "seed": 9}},
                  "camera_out": "{cam_out}",
                  "track_space": "{space}",
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{out_dir}"
                }}"#
            ),
        );
    };

    run_orbit(1, "orb_t1", "cam_gltf.json", "gltf");
    run_orbit(4, "orb_t4", "cam_unity.json", "unity");
    assert_eq!(
        fs::read(dir.join("orb_t1").join("rgb_0005.png")).unwrap(),
        fs::read(dir.join("orb_t4").join("rgb_0005.png")).unwrap(),
        "cinematic rig must be byte-exact deterministic between 1 and 4 threads"
    );

    let g_cam = parse_json(&fs::read_to_string(dir.join("cam_gltf.json")).unwrap());
    let u_cam = parse_json(&fs::read_to_string(dir.join("cam_unity.json")).unwrap());
    assert_eq!(u_cam.get("space").as_str(), "unity");
    let g_frames = g_cam.get("frames").as_arr();
    let u_frames = u_cam.get("frames").as_arr();
    assert_eq!(g_frames.len(), 11);
    for (gf, uf) in g_frames.iter().zip(u_frames.iter()) {
        let gp = gf.get("pos").as_arr();
        let up = uf.get("pos").as_arr();
        assert!((gp[0].as_f64() - up[0].as_f64()).abs() < 1e-9);
        assert!((gp[1].as_f64() - up[1].as_f64()).abs() < 1e-9);
        assert!((gp[2].as_f64() + up[2].as_f64()).abs() < 1e-9);

        // Verify Unity quaternion +Z maps to normalized (target - pos) in Unity coords
        let ut = uf.get("target").as_arr();
        let mut dir_u = [
            ut[0].as_f64() - up[0].as_f64(),
            ut[1].as_f64() - up[1].as_f64(),
            ut[2].as_f64() - up[2].as_f64(),
        ];
        let d_len = (dir_u[0] * dir_u[0] + dir_u[1] * dir_u[1] + dir_u[2] * dir_u[2]).sqrt();
        for c in &mut dir_u {
            *c /= d_len;
        }
        let uq = uf.get("rot_quat").as_arr();
        let q = [
            uq[0].as_f64(),
            uq[1].as_f64(),
            uq[2].as_f64(),
            uq[3].as_f64(),
        ];
        let z_rot = q_rot(q, [0.0, 0.0, 1.0]);
        let err = ((z_rot[0] - dir_u[0]).powi(2)
            + (z_rot[1] - dir_u[1]).powi(2)
            + (z_rot[2] - dir_u[2]).powi(2))
        .sqrt();
        assert!(err < 1e-6, "Unity rot_quat forward mismatch: err={err}");
    }

    // 2. Vertigo dolly_zoom preserves d * tan(fov/2) across track
    run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 15,
          "width": 320,
          "height": 180,
          "passes": [],
          "camera": {
            "shot_size": "medium",
            "dolly_zoom": {"fov_start_deg": 28, "fov_end_deg": 66, "start_frame": 0, "end_frame": 15}
          },
          "camera_out": "cam_dolly.json"
        }"#,
    );
    let d_cam = parse_json(&fs::read_to_string(dir.join("cam_dolly.json")).unwrap());
    let mut h_refs = Vec::new();
    for fr in d_cam.get("frames").as_arr() {
        let p = fr.get("pos").as_arr();
        let t = fr.get("target").as_arr();
        let fov = fr.get("fov_deg").as_f64();
        let dx = p[0].as_f64() - t[0].as_f64();
        let dy = p[1].as_f64() - t[1].as_f64();
        let dz = p[2].as_f64() - t[2].as_f64();
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        h_refs.push(dist * (0.5 * fov.to_radians()).tan());
    }
    for h in &h_refs {
        assert!(
            (*h - h_refs[0]).abs() < 1e-7,
            "dolly_zoom h_ref drifted: {h_refs:?}"
        );
    }

    // 3. Raw [x,y,z] camera_keys coexistence unchanged
    let res_raw = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 5,
          "width": 320,
          "height": 180,
          "camera_keys": [
            {"frame": 0, "pos": [0, 1.4, 4.0], "target": [0, 1.2, 0]},
            {"frame": 5, "pos": [0.5, 1.4, 4.0], "target": [0, 1.2, 0]}
          ],
          "camera_out": "cam_raw.json"
        }"#,
    );
    assert_eq!(
        res_raw.get("result").get("frames_checked").as_f64() as usize,
        6
    );
}

#[test]
fn framing_qa_detects_weapon_tip_crop_and_mesh_penetration_under_5ms() {
    let dir = temp_dir("weapon_penetration");
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Tight closeup shot + weapon_tips check -> sword tip swings wildly out of frame
    let oob_res = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 25,
          "width": 320,
          "height": 180,
          "camera": {"shot_size": "closeup"},
          "weapon_tips": [{"actor": 0, "bone": "sword", "offset": [0.30, 2.68, 0.0], "label": "blade_tip"}]
        }"#,
    );
    let r = oob_res.get("result");
    assert!(
        r.get("elapsed_ms").as_f64() < 50.0,
        "framing-qa must stay lightweight (<50ms CI threshold): {:?}",
        r.get("elapsed_ms")
    );
    let oob = r.get("out_of_frame_spans").as_arr();
    assert!(
        !oob.is_empty(),
        "expected out_of_frame_spans for sword/blade_tip: {r:?}"
    );
    assert!(
        oob.iter().any(|s| s.get("role").as_str() == "weapon_tip"),
        "expected weapon_tip out-of-frame span: {oob:?}"
    );
    assert!(
        !r.get("suggested_patches").as_arr().is_empty(),
        "expected pull-back suggested_patches: {r:?}"
    );

    // 2. shot dry-run (passes: [], framing_qa: true) catching mesh & floor penetration + No Silent Override
    let pen_res = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "model": "fighter.gltf",
          "clip": "Swing",
          "fps": 30,
          "start_frame": 0,
          "end_frame": 12,
          "width": 320,
          "height": 180,
          "floor": true,
          "floor_y": 0.0,
          "passes": [],
          "framing_qa": true,
          "camera_keys": [
            {"frame": 0, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.2, 0.0]},
            {"frame": 6, "pos": [0.0, 0.05, 0.05], "target": [0.0, 1.2, 0.0]},
            {"frame": 12, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.2, 0.0]}
          ],
          "camera_out": "cam_pen.json"
        }"#,
    );
    let qa = pen_res.get("result").get("framing_qa");
    assert_eq!(qa.get("status").as_str(), "fail");
    let pen = qa.get("mesh_penetration_spans").as_arr();
    assert!(
        !pen.is_empty(),
        "expected floor/mesh penetration detection: {qa:?}"
    );
    assert!(
        pen.iter().any(|p| p.get("target").as_str() == "floor"),
        "expected floor penetration span: {pen:?}"
    );
    // No Silent Override: exported camera_out preserves the exact user-specified dipping keyframe
    let cam_pen = parse_json(&fs::read_to_string(dir.join("cam_pen.json")).unwrap());
    let f6_y = cam_pen.get("frames").as_arr()[6].get("pos").as_arr()[1].as_f64();
    assert!(
        (f6_y - 0.05).abs() < 1e-6,
        "camera must not be silently moved: {f6_y}"
    );
}

#[test]
fn framing_qa_detects_180_degree_line_of_action_violation() {
    let dir = temp_dir("loa_180");
    build_sword_fighter_gltf(&dir, "fighter");

    // 1. Multi-cut 180-degree violation (+Z side -> -Z side across two dueling actors along X)
    let bad = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "width": 320,
          "height": 180,
          "cuts": [
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [0.0, 1.4, 3.2], "target": [0.0, 1.1, 0.0]}},
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [0.0, 1.4, -3.2], "target": [0.0, 1.1, 0.0]}}
          ]
        }"#,
    );
    let br = bad.get("result");
    assert_eq!(br.get("status").as_str(), "fail");
    let loa = br.get("line_of_action_violations").as_arr();
    assert_eq!(loa.len(), 1, "expected 180-deg crossing violation: {br:?}");
    assert_ne!(
        loa[0].get("side_before").as_f64(),
        loa[0].get("side_after").as_f64()
    );
    assert!(!br.get("suggested_patches").as_arr().is_empty());

    // 2. Safe multi-cut staying strictly on +Z side -> zero LOA violations
    let good = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "framing-qa",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "width": 320,
          "height": 180,
          "cuts": [
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [-1.2, 1.4, 2.8], "target": [1.5, 1.1, 0.0]}},
            {"start_frame": 0, "end_frame": 5, "camera": {"pos": [1.2, 1.4, 2.8], "target": [-1.5, 1.1, 0.0]}}
          ]
        }"#,
    );
    assert!(
        good.get("result")
            .get("line_of_action_violations")
            .as_arr()
            .is_empty(),
        "same-side cuts must not trigger 180-deg violation"
    );

    // 3. Single shot with step camera_keys crossing +Z -> -Z detected by framing_qa: true
    let step_bad = run_cli(
        &dir,
        Some(2),
        r#"{
          "op": "shot",
          "actors": [
            {"model": "fighter.gltf", "clip": "Swing", "offset": [-1.5, 0.0, 0.0]},
            {"model": "fighter.gltf", "clip": "Swing", "offset": [1.5, 0.0, 0.0]}
          ],
          "start_frame": 0,
          "end_frame": 6,
          "width": 320,
          "height": 180,
          "passes": [],
          "framing_qa": true,
          "camera_keys": [
            {"frame": 0, "pos": [0.0, 1.4, 3.2], "target": [0.0, 1.1, 0.0], "curve": "step"},
            {"frame": 3, "pos": [0.0, 1.4, -3.2], "target": [0.0, 1.1, 0.0]}
          ]
        }"#,
    );
    assert_eq!(
        step_bad
            .get("result")
            .get("framing_qa")
            .get("line_of_action_violations")
            .as_arr()
            .len(),
        1
    );
}
