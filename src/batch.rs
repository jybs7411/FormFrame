use crate::{Output, R, fail, json::*};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    sync::{Mutex, OnceLock},
};
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
struct Hash {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}
impl Hash {
    fn new() -> R<Self> {
        Ok(Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        })
    }
    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
    fn add(&mut self, mut b: &[u8]) -> R<()> {
        self.total_len = self.total_len.wrapping_add(b.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(b.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&b[..take]);
            self.buf_len += take;
            b = &b[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while b.len() >= 64 {
            let block: &[u8; 64] = b[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            b = &b[64..];
        }
        if !b.is_empty() {
            self.buf[..b.len()].copy_from_slice(b);
            self.buf_len = b.len();
        }
        Ok(())
    }
    fn finish(mut self) -> R<String> {
        let bits = self.total_len.wrapping_mul(8);
        self.add(&[0x80])?;
        if self.buf_len > 56 {
            let pad = 64 - self.buf_len;
            self.add(&[0u8; 64][..pad])?;
        }
        let zeros = 56 - self.buf_len;
        if zeros > 0 {
            self.add(&[0u8; 56][..zeros])?;
        }
        self.add(&bits.to_be_bytes())?;
        let mut out = String::with_capacity(64);
        for word in self.state {
            for byte in word.to_be_bytes() {
                out.push_str(&format!("{byte:02x}"));
            }
        }
        Ok(out)
    }
}
fn hash_file(p: &Path) -> R<String> {
    let mut f = File::open(p)?;
    let mut hash = Hash::new()?;
    let mut buf = vec![0u8; 256 << 10];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crate::system::check_canceled()?;
        hash.add(&buf[..n])?
    }
    hash.finish()
}
fn file_hashes(files: &[std::path::PathBuf]) -> R<Vec<String>> {
    if files.len() <= 2 {
        files.iter().map(|p| hash_file(p)).collect()
    } else {
        crate::parallel::collect(files.len(), 256 << 10, |i| hash_file(&files[i]))
    }
}
pub fn save(p: &Path, j: &J) -> R<()> {
    let mut f = Output::new(p)?;
    f.file.write_all(j.dump().as_bytes())?;
    f.finish()
}
fn part(s: &str) -> R<&str> {
    let upper = s.to_ascii_uppercase();
    if s.is_empty()
        || s.len() > 96
        || !s
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        || ["CON", "PRN", "NUL", "AUX", "COM1", "LPT1"].contains(&upper.as_str())
        || upper.starts_with("COM") && upper[3..].parse::<u32>().is_ok()
        || upper.starts_with("LPT") && upper[3..].parse::<u32>().is_ok()
    {
        return fail("use a unique action/version/step name made of letters, digits, _ or -");
    }
    Ok(s)
}
fn substitute(j: &mut J, done: &BTreeMap<String, J>, dry: bool) -> R<()> {
    match j {
        J::Str(s) if s.starts_with('@') && s != "@rest" => {
            let mut path = s[1..].split('.');
            let id = path.next().unwrap();
            let mut value = done
                .get(id)
                .ok_or_else(|| format!("unknown previous step @{id}"))?;
            let tail = path.collect::<Vec<_>>();
            if tail.is_empty() {
                value = &value["product"]
            } else {
                for k in tail {
                    value = &value[k]
                }
            }
            if *value == J::Null && !dry {
                return fail(&format!("step reference {s} has no value"));
            }
            if *value != J::Null {
                *j = value.clone()
            }
        }
        J::Obj(m) => {
            for v in m.values_mut() {
                substitute(v, done, dry)?
            }
        }
        J::Arr(v) => {
            for x in v {
                substitute(x, done, dry)?
            }
        }
        _ => {}
    }
    Ok(())
}
fn digest(job: &J) -> R<String> {
    static ENGINE: OnceLock<String> = OnceLock::new();
    let mut hash = Hash::new()?;
    let engine = if let Some(s) = ENGINE.get() {
        s.clone()
    } else {
        let s = hash_file(&std::env::current_exe()?)?;
        let _ = ENGINE.set(s.clone());
        s
    };
    hash.add(engine.as_bytes())?;
    hash.add(job.dump().as_bytes())?;
    fn walk(h: &mut Hash, j: &J) -> R<()> {
        match j {
            J::Str(p) if Path::new(p).is_absolute() => {
                let path = Path::new(p);
                if !path.is_file() {
                    return fail(&format!("missing input: {p}"));
                }
                h.add(hash_file(path)?.as_bytes())?;
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("gltf"))
                {
                    let m = crate::model::Model::rig(path)?;
                    for (dep, _, _) in &m.deps {
                        h.add(hash_file(dep)?.as_bytes())?
                    }
                }
            }
            J::Obj(m) => {
                for (k, v) in m {
                    if !(crate::shot::tracks_only(j)
                        && j["op"].s().ok() == Some("shot")
                        && matches!(k.as_str(), "background" | "audio"))
                        && k != "output"
                        && !matches!(k.as_str(), "output_json" | "camera_out" | "light_track_out")
                        && !(k == "cameras" && j["op"].s().ok() == Some("start"))
                    {
                        walk(h, v)?
                    }
                }
            }
            J::Arr(a) => {
                for v in a {
                    walk(h, v)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    let op = job["op"].s()?;
    let metadata = crate::ops::meta(op).unwrap_or_default();
    if metadata.needs_forma_hash && op == "forma" {
        hash.add(hash_file(&crate::forma::binary()?)?.as_bytes())?;
        let cwd = Path::new(job["cwd"].s()?);
        if let Ok(stdin) = job["stdin"].s()
            && !stdin.is_empty()
            && let Some(expanded) = crate::forma::expand_source(stdin, cwd)?
        {
            hash.add(expanded.as_bytes())?;
        }
        let mut args = job["args"].items()?.iter().skip(1);
        while let Some(arg) = args.next() {
            match arg.s()? {
                "--out" | "-o" | "--view" | "--unit" | "--dialect" | "-d" | "--size" => {
                    args.next();
                }
                "--render" | "--draw" => {
                    return fail("use a separate batch step for each Forma product");
                }
                path if !path.starts_with('-') => {
                    let full = cwd.join(path);
                    if let Some(expanded) = crate::forma::expand_file(&full)? {
                        hash.add(expanded.as_bytes())?;
                    } else {
                        hash.add(hash_file(&full)?.as_bytes())?;
                    }
                }
                _ => {}
            }
        }
    } else {
        walk(&mut hash, job)?;
        if metadata.needs_forma_hash && matches!(job["mode"].s(), Ok("voxel" | "instant_meshes")) {
            hash.add(hash_file(&crate::forma::binary()?)?.as_bytes())?;
            if job["mode"].s()? == "instant_meshes" {
                hash.add(hash_file(&crate::retopo::tool_path(job)?)?.as_bytes())?
            }
        }
    }
    if job["op"].s()? == "score"
        && job["views2d"].s().is_ok_and(|p| {
            !Path::new(p)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("npz"))
        })
    {
        walk(&mut hash, &crate::stages::named_views(job, "views2d")?)?
    }
    if job["views"].s().is_ok() {
        walk(&mut hash, &crate::stages::view_sources(job)?)?;
    }
    if (metadata.needs_ffmpeg_hash || (op == "score" && job["video"] != J::Null))
        && !(op == "shot" && crate::shot::tracks_only(job))
        && (op != "trails" || job["video"] != J::Null)
    {
        let exes = if cfg!(windows) {
            ["ffmpeg.exe", "ffprobe.exe"]
        } else {
            ["ffmpeg", "ffprobe"]
        };
        for exe in exes {
            if op == "beat-detect" && exe.starts_with("ffprobe") {
                continue;
            }
            let paths = std::env::var_os("PATH").unwrap_or_default();
            if let Some(p) = std::env::split_paths(&paths)
                .map(|d| d.join(exe))
                .find(|p| p.is_file())
            {
                hash.add(hash_file(&p)?.as_bytes())?
            }
        }
    }
    hash.finish()
}
fn pathval(p: &Path) -> J {
    st(&p.to_string_lossy())
}
type Done = BTreeMap<String, J>;
pub(crate) fn dependencies(step: &J) -> std::collections::BTreeSet<String> {
    fn walk(j: &J, out: &mut std::collections::BTreeSet<String>) {
        match j {
            J::Str(s) if s.starts_with('@') && s != "@rest" => {
                out.insert(s[1..].split('.').next().unwrap().to_owned());
            }
            J::Obj(m) => m.values().for_each(|v| walk(v, out)),
            J::Arr(v) => v.iter().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Default::default();
    walk(step, &mut out);
    out
}
fn graph(steps: &[J]) -> R<Vec<std::collections::BTreeSet<String>>> {
    let mut seen = BTreeMap::new();
    let mut ids = std::collections::BTreeSet::new();
    let mut graph = Vec::new();
    for s in steps {
        let id = part(s["id"].s()?)?;
        if !ids.insert(id.to_lowercase()) {
            return fail("duplicate step id");
        }
        let mut deps = dependencies(s);
        if s["only_if_pass"] != J::Null {
            deps.insert(
                part(
                    s["only_if_pass"]
                        .s()?
                        .strip_prefix('@')
                        .ok_or("only_if_pass requires @step")?,
                )?
                .to_owned(),
            );
        }
        for d in &deps {
            let background = seen
                .get(d.as_str())
                .ok_or_else(|| format!("unknown previous step @{d}"))?;
            if *background && s["async"] != J::Bool(true) {
                return fail(&format!(
                    "synchronous step cannot depend on async step @{d}"
                ));
            }
        }
        seen.insert(id, s["async"] == J::Bool(true));
        graph.push(deps)
    }
    Ok(graph)
}
fn unique_actions(j: &J) -> R<&[J]> {
    let mut actions = std::collections::BTreeSet::new();
    for action in j["actions"].items()? {
        let key = (
            part(action["name"].s()?)?.to_lowercase(),
            part(action["version"].s()?)?.to_lowercase(),
        );
        if !actions.insert(key) {
            return fail("duplicate action/version");
        }
    }
    Ok(j["actions"].items()?)
}
pub fn preflight(j: &J) -> R<()> {
    let actions = unique_actions(j)?;
    for action in actions {
        let steps = action["steps"].items()?;
        graph(steps)?;
        for s in steps {
            let mut spec = s.clone();
            if let J::Obj(m) = &mut spec {
                for k in ["id", "only_if_pass"] {
                    m.remove(k);
                }
            }
            let op = s["op"].s()?;
            if op == "shot" || crate::ops::batch_product(op, &spec["mode"]).is_some() {
                spec["output"] = st("@planned");
            }
            if op == "start" {
                spec["cameras"] = st("@planned");
            }
            if spec["output_json"] != J::Null {
                return fail("batch assigns intermediate output paths");
            }
            crate::validate(&spec)?;
            crate::validate::async_inputs(&spec, &Default::default())?;
        }
    }
    Ok(())
}
fn target_lock(path: &Path) -> std::sync::Arc<Mutex<()>> {
    use std::sync::{Arc, Weak};
    static LOCKS: Mutex<BTreeMap<String, Weak<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    let mut locks = LOCKS.lock().unwrap();
    locks.retain(|_, v| v.strong_count() > 0);
    let key = path.to_string_lossy().to_lowercase();
    if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(Mutex::new(()));
    locks.insert(key, Arc::downgrade(&lock));
    lock
}
struct StepBudget {
    extra: std::sync::atomic::AtomicUsize,
}
impl StepBudget {
    fn new(max_extra: usize) -> Self {
        Self {
            extra: std::sync::atomic::AtomicUsize::new(max_extra),
        }
    }
    fn try_take(&self) -> Option<StepPermit<'_>> {
        let mut cur = self.extra.load(std::sync::atomic::Ordering::Relaxed);
        while cur > 0 {
            match self.extra.compare_exchange_weak(
                cur,
                cur - 1,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Relaxed,
            ) {
                Ok(_) => return Some(StepPermit(self)),
                Err(actual) => cur = actual,
            }
        }
        None
    }
}
struct StepPermit<'a>(&'a StepBudget);
impl Drop for StepPermit<'_> {
    fn drop(&mut self) {
        self.0
            .extra
            .fetch_add(1, std::sync::atomic::Ordering::Release);
    }
}

pub fn execute(j: &J, runtime: &crate::server::Runtime) -> R<J> {
    let root = Path::new(j["root_dir"].s()?);
    let dry = j["dry_run"] == J::Bool(true);
    let actions = unique_actions(j)?;
    let max = j["max_parallel"].opt_u(crate::system::threads().min(256))?;
    if !(1..=256).contains(&max) {
        return fail("max_parallel must be 1..=256");
    }
    let lanes = max.min(actions.len()).max(1);
    let extra_steps = StepBudget::new(if dry {
        0
    } else {
        crate::system::threads().saturating_mul(2)
    });
    let run = |action: &J| run_action(action, root, dry, &extra_steps, runtime);
    let results = if lanes == 1 {
        actions.iter().map(run).collect::<R<Vec<_>>>()?
    } else {
        let pending = Mutex::new(actions.iter().enumerate());
        std::thread::scope(|scope| -> R<Vec<J>> {
            let mut workers = Vec::new();
            for _ in 0..lanes {
                let ctx = crate::system::worker_context();
                let pending = &pending;
                workers.push(scope.spawn(move || {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        ctx.run(|| -> R<Vec<(usize, J)>> {
                            let mut results = Vec::new();
                            loop {
                                let Some((i, action)) = pending.lock().unwrap().next() else {
                                    break;
                                };
                                crate::system::check_canceled()?;
                                results.push((i, run(action)?));
                            }
                            Ok(results)
                        })
                    }))
                    .unwrap_or_else(|_| fail("batch action worker panicked"))
                }));
            }
            let mut ordered = vec![J::Null; actions.len()];
            for worker in workers {
                for (i, value) in worker
                    .join()
                    .map_err(|_| "batch action worker panicked")??
                {
                    ordered[i] = value;
                }
            }
            Ok(ordered)
        })?
    };
    Ok(obj([("actions", arr(results))]))
}

fn run_action(
    action: &J,
    root: &Path,
    dry: bool,
    extra_steps: &StepBudget,
    runtime: &crate::server::Runtime,
) -> R<J> {
    let name = action["name"].s()?;
    let version = action["version"].s()?;
    let folder = root.join(name).join(version);
    let mut done = Done::new();

    let mut planned = std::collections::BTreeSet::new();
    let mut steps = action["steps"].items()?.to_vec();
    let mut extra = vec![];
    for s in &steps {
        if crate::ops::metrics_sidecar(s["op"].s()?, s, &action["config"]) {
            let id = s["id"].s()?;
            let model = format!("@{id}");
            if !steps
                .iter()
                .any(|v| v["op"].s().ok() == Some("score") && v["model"].s().ok() == Some(&model))
            {
                let mut score = obj([
                    ("id", st(&format!("score_{id}"))),
                    ("op", st("score")),
                    ("model", st(&model)),
                    ("clip", s["clip"].clone()),
                ]);
                if action["config"] != J::Null {
                    score["config"] = action["config"].clone()
                }
                if action["thresholds"] != J::Null {
                    score["thresholds"] = action["thresholds"].clone()
                }
                if s["async"] == J::Bool(true) {
                    score["async"] = J::Bool(true);
                }
                extra.push(score)
            }
        }
    }
    steps.extend(extra);
    let deps = graph(&steps)?;
    let first_score = steps.iter().position(|s| s["op"].s().ok() == Some("score"));
    let mut ordered = vec![J::Null; steps.len()];
    std::thread::scope(|scope| -> R<()> {
        let (send, recv) = std::sync::mpsc::channel();
        let mut launched = vec![false; steps.len()];
        let mut active = 0;
        while done.len() < steps.len() {
            crate::system::check_canceled()?;
            for (i, step) in steps.iter().enumerate() {
                if dry && active >= 1 {
                    break;
                }
                if launched[i] || !deps[i].iter().all(|d| done.contains_key(d)) {
                    continue;
                }
                let step_permit = if active == 0 {
                    None
                } else if !dry {
                    let Some(p) = extra_steps.try_take() else {
                        break;
                    };
                    Some(p)
                } else {
                    break;
                };
                launched[i] = true;
                active += 1;
                let inputs = deps[i]
                    .iter()
                    .map(|id| (id.clone(), done[id].clone()))
                    .collect::<Done>();
                let ctx = crate::system::worker_context();
                let paths = if dry {
                    planned.clone()
                } else {
                    Default::default()
                };
                let send = send.clone();
                let folder = &folder;
                scope.spawn(move || {
                    let _permit = step_permit;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        ctx.run(|| {
                            step_run(
                                step.clone(),
                                action,
                                folder,
                                inputs,
                                &paths,
                                dry,
                                first_score == Some(i),
                                runtime,
                                true,
                            )
                        })
                    }))
                    .unwrap_or_else(|_| fail("batch worker panicked"));
                    let _ = send.send((i, result));
                });
            }
            let (i, result) = recv.recv()?;
            active -= 1;
            let (entry, outcome) = result?;
            for k in ["product", "cameras", "camera_track", "light_track"] {
                if let Ok(path) = entry[k].s() {
                    planned.insert(path.to_owned());
                }
            }
            done.insert(steps[i]["id"].s()?.to_owned(), entry);
            ordered[i] = outcome;
        }
        Ok(())
    })?;

    Ok(obj([
        ("name", st(name)),
        ("version", st(version)),
        ("steps", arr(ordered)),
    ]))
}

fn step_run(
    mut step: J,
    action: &J,
    folder: &Path,
    mut done: Done,
    planned: &std::collections::BTreeSet<String>,
    dry: bool,
    first_score: bool,
    runtime: &crate::server::Runtime,
    allow_queue: bool,
) -> R<(J, J)> {
    let original = step.clone();
    let id = part(step["id"].s()?)?.to_owned();
    let op = step["op"].s()?.to_owned();
    let background = step["async"] == J::Bool(true);
    let blocked = done.values().any(|d| d["job_id"] != J::Null);
    if !allow_queue {
        for dep in done.values_mut().filter(|d| d["job_id"] != J::Null) {
            let waited = runtime.jobs.control(&obj([
                ("op", st("job-wait")),
                ("job_id", dep["job_id"].clone()),
            ]))?;
            let snap = &waited["jobs"].items()?[0];
            if snap["status"].s()? != "done" {
                return fail("async prerequisite did not complete");
            }
            dep["result"] = snap["result"].clone();
        }
    }
    if (!blocked || !allow_queue)
        && !dry
        && let Ok(reference) = step["only_if_pass"].s()
    {
        let status = done
            .get(&reference[1..])
            .ok_or("unknown conditional step")?["result"]["status"]
            .s()
            .unwrap_or("unknown");
        if status != "pass" {
            let skip = obj([
                ("id", st(&id)),
                ("op", st(&op)),
                ("status", st("skipped")),
                (
                    "reason",
                    st(&format!("only_if_pass: {reference} status was {status}")),
                ),
            ]);
            return Ok((skip.clone(), skip));
        }
    }
    if let J::Obj(a) = &mut step {
        a.remove("id");
        a.remove("async");
        a.remove("only_if_pass");
    }
    if matches!(
        op.as_str(),
        "score" | "clip-edit" | "retarget" | "silhouette-fit"
    ) {
        for k in ["config", "thresholds"] {
            if step[k] == J::Null && action[k] != J::Null {
                step[k] = action[k].clone()
            }
        }
    }
    if op == "batch" {
        return fail("nested batches unsupported");
    }
    substitute(&mut step, &done, dry || (blocked && allow_queue))?;
    let receipt = folder.join("steps").join(format!("{id}.receipt.json"));
    let product = if op == "forma" {
        crate::forma::batch_output(&mut step, &folder, &id)?
    } else if op == "shot" {
        if crate::shot::tracks_only(&step) {
            std::path::PathBuf::from(
                step["camera_out"]
                    .s()
                    .or_else(|_| step["light_track_out"].s())?,
            )
        } else {
            crate::shot::batch_path(&step, &folder, &id)
        }
    } else if let Some((dir, ext)) = crate::ops::batch_product(&op, &step["mode"]) {
        folder.join(dir).join(format!("{id}.{ext}"))
    } else if op == "score" && first_score {
        folder.join("metrics.json")
    } else {
        folder.join("steps").join(format!("{id}.json"))
    };
    let mut files = vec![product.clone()];
    if op == "bake-maps" && step["export_pngs"] == J::Bool(true) {
        for map in crate::bake::maps(&step)? {
            files.push(crate::bake::png_path(&product, map));
        }
    }
    let media = crate::ops::batch_product(&op, &step["mode"]).is_some();
    if media || (op == "shot" && !crate::shot::tracks_only(&step)) {
        step["output"] = pathval(&product)
    }
    if op == "start" {
        let p = folder.join("sheets").join(format!("{id}.cameras.json"));
        step["cameras"] = pathval(&p);
        files.push(p)
    }
    if step["output_json"] != J::Null {
        return fail("batch assigns intermediate output paths");
    }
    crate::validate(&step)?;
    let mut entry = obj([
        ("product", pathval(&product)),
        (
            "cameras",
            if op == "start" {
                step["cameras"].clone()
            } else if op == "calibrate-camera" {
                pathval(&product)
            } else {
                J::Null
            },
        ),
    ]);
    if op == "shot" {
        for (name, field) in [
            ("camera_track", "camera_out"),
            ("light_track", "light_track_out"),
        ] {
            entry[name] = step[field].clone();
        }
    }
    if allow_queue && background && !dry && (blocked || !receipt.is_file()) {
        if !blocked {
            crate::validate::async_inputs(&step, planned)?;
        }
        let folder = folder.to_owned();
        let action =
            obj(["name", "version", "config", "thresholds"].map(|k| (k, action[k].clone())));
        let rt = runtime.clone();
        let dep_ids = done
            .values()
            .filter_map(|d| d["job_id"].s().ok().map(str::to_owned))
            .collect::<Vec<_>>();
        let q = runtime.jobs.enqueue_after(
            &op,
            pathval(&product),
            &dep_ids.iter().map(String::as_str).collect::<Vec<_>>(),
            action.footprint()
                + original.footprint()
                + done.values().map(J::footprint).sum::<usize>(),
            move || {
                let (entry, _) = step_run(
                    original,
                    &action,
                    &folder,
                    done,
                    &Default::default(),
                    false,
                    first_score,
                    &rt,
                    false,
                )?;
                Ok(if entry["result"] == J::Null {
                    entry
                } else {
                    entry["result"].clone()
                })
            },
        )?;
        entry["job_id"] = q["job_id"].clone();
        let mut out = q;
        out["id"] = st(&id);
        out["product"] = pathval(&product);
        out["receipt"] = pathval(&receipt);
        return Ok((entry, out));
    }
    let lock = (!dry).then(|| target_lock(&receipt));
    let _guard = lock.as_ref().map(|lock| lock.lock().unwrap());
    let mut dispatch = |j: &J| runtime.evaluate(j, true);
    let name = action["name"].s()?;
    let version = action["version"].s()?;
    let status = if dry {
        crate::validate::inputs(&step, &planned)?;
        fn ready(v: &J, planned: &std::collections::BTreeSet<String>) -> bool {
            match v {
                J::Str(s) => s == "@rest" || (!s.starts_with('@') && !planned.contains(s)),
                J::Arr(v) => v.iter().all(|v| ready(v, planned)),
                J::Obj(v) => v.values().all(|v| ready(v, planned)),
                _ => true,
            }
        }
        if ready(&step, &planned) {
            let mut preview = step.clone();
            preview["dry_run"] = J::Bool(true);
            entry["result"] = dispatch(&preview)?["preview"].clone();
        }

        "planned"
    } else {
        let signature = digest(&step)?;
        if receipt.is_file() {
            let r = crate::read_config(&receipt)?;
            if r["sha256"].s()? != signature {
                return fail(&format!(
                    "{name}/{version}/{id}: input changed; select a new version"
                ));
            }
            if op == "shot" {
                files = crate::shot::products(&product, &step, &r["result"])?
            }
            if files.iter().any(|p| !p.is_file()) {
                return fail(&format!(
                    "{id}: cached output changed; select a new version"
                ));
            }
            for (p, hash) in files.iter().zip(file_hashes(&files)?) {
                if r["files"][p.to_string_lossy().as_ref()].s().ok() != Some(hash.as_str()) {
                    return fail(&format!(
                        "{id}: cached output changed; select a new version"
                    ));
                }
            }
            entry["result"] = r["result"].clone();
            "cached"
        } else {
            if files.iter().any(|p| p.exists()) {
                return fail(&format!(
                    "{id}: unowned or incomplete output exists; select a new version"
                ));
            }
            for d in ["assets", "clip", "sheets", "video", "steps"] {
                fs::create_dir_all(folder.join(d))?
            }
            let (result, mut resources) = crate::system::stage(|| {
                if op == "forma" {
                    crate::forma::publish(&step, &product, &mut dispatch)
                } else {
                    dispatch(&step)
                }
            });
            eprintln!(
                "{}",
                obj([
                    ("op", st(&op)),
                    ("step", st(&id)),
                    ("metrics", resources.clone())
                ])
                .dump()
            );
            let result = result.map_err(|e| format!("{name}/{version}/{id}: {e}"))?;
            if !media && op != "forma" && op != "shot" {
                save(&product, &result)?
            }
            if op == "shot" {
                files = crate::shot::products(&product, &step, &result)?
            }
            let mut hashes = obj([]);
            let begin = std::time::Instant::now();
            for (p, hash) in files.iter().zip(file_hashes(&files)?) {
                hashes[p.to_string_lossy().as_ref()] = st(&hash)
            }
            resources["receipt_hash_s"] = J::Num(begin.elapsed().as_secs_f64());
            save(
                &receipt,
                &obj([
                    ("sha256", st(&signature)),
                    ("product", pathval(&product)),
                    ("resources", resources),
                    ("files", hashes),
                    ("result", result.clone()),
                ]),
            )?;
            if allow_queue {
                crate::system::keep_receipt(&files, &receipt);
            }
            entry["result"] = result;
            "executed"
        }
    };

    let outcome = obj([
        ("id", st(&id)),
        ("op", st(&op)),
        ("status", st(status)),
        ("product", pathval(&product)),
        ("receipt", pathval(&receipt)),
    ]);
    Ok((entry, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn action_order_and_unique_folders() -> R<()> {
        let rt = crate::server::Runtime::new(2, 1);
        let mut spec = parse(br#"{"root_dir":".","max_parallel":4,"actions":[]}"#)?;
        let action = |name: &str| {
            obj([
                ("name", st(name)),
                ("version", st("v1")),
                ("steps", arr([])),
            ])
        };
        spec["actions"] = arr(["z", "a", "m", "b"].map(action));
        assert_eq!(execute(&spec, &rt)?["actions"], spec["actions"]);
        spec["actions"] = arr(["x", "X"].map(action));
        assert!(
            execute(&spec, &rt)
                .unwrap_err()
                .to_string()
                .contains("duplicate action/version")
        );
        Ok(())
    }
    #[test]
    fn nested_references_and_conditions_form_dependencies() -> R<()> {
        let manifest=parse(br#"[{"id":"model"},{"id":"qa"},{"id":"video","async":true,"only_if_pass":"@qa","actors":[{"model":"@model.product","clip":"@rest"}]}]"#)?;
        let mut steps = manifest.items()?.to_vec();
        assert_eq!(
            graph(&steps)?[2]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["model", "qa"]
        );
        steps.push(obj([("id", st("sync")), ("input", st("@video"))]));
        assert!(
            graph(&steps)
                .unwrap_err()
                .to_string()
                .contains("synchronous step cannot depend on async step @video")
        );
        Ok(())
    }
    #[test]
    fn edit_collects_nested_media_dependencies() -> R<()> {
        let step = parse(br#"{"op":"edit","clips":[{"video":"@s1"},{"video":"@s2"}],"audio_tracks":[{"audio":"@music"}]}"#)?;
        assert_eq!(
            dependencies(&step).into_iter().collect::<Vec<_>>(),
            ["music", "s1", "s2"]
        );
        Ok(())
    }
    #[test]
    fn vfx_texture_products_are_dependencies() -> R<()> {
        let step=parse(br#"{"op":"shot","vfx_trails":[{"texture":"@ribbon"}],"vfx_particles":[{"texture":"@stamp"}]}"#)?;
        assert_eq!(
            dependencies(&step).into_iter().collect::<Vec<_>>(),
            ["ribbon", "stamp"]
        );
        Ok(())
    }
    #[test]
    fn max_parallel_above_64_accepted() -> R<()> {
        let rt = crate::server::Runtime::new(2, 1);
        let mut spec = parse(br#"{"root_dir":".","max_parallel":128,"actions":[]}"#)?;
        spec["actions"] = arr(["a", "b", "c"].map(|name| {
            obj([
                ("name", st(name)),
                ("version", st("v1")),
                ("steps", arr([])),
            ])
        }));
        assert_eq!(execute(&spec, &rt)?["actions"], spec["actions"]);
        spec["max_parallel"] = num(257);
        assert!(execute(&spec, &rt).is_err());
        Ok(())
    }
    #[test]
    fn sha256_matches_nist_vectors() -> R<()> {
        let empty = Hash::new()?.finish()?;
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut h = Hash::new()?;
        h.add(b"abc")?;
        assert_eq!(
            h.finish()?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        Ok(())
    }
}
