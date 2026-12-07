use crate::{R, fail, json::*, server, system};
use std::{
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn binary() -> R<PathBuf> {
    if let Ok(explicit) = std::env::var("FORMFRAME_FORMA_BIN")
        && !explicit.is_empty()
    {
        let p = PathBuf::from(&explicit);
        if p.is_file() {
            return Ok(p);
        }
    }
    let exe = std::env::current_exe()?;
    let bin = exe.parent().ok_or("missing FormFrame binary directory")?;
    let base = bin
        .parent()
        .ok_or("missing FormFrame installation directory")?;
    let root = if base.ends_with("target") {
        base.parent().unwrap_or(base)
    } else {
        base
    };
    let name = if cfg!(windows) { "forma.exe" } else { "forma" };
    let p = root.join("tools/forma").join(name);
    if p.is_file() {
        return Ok(p);
    }
    if let Some(paths) = std::env::var_os("PATH")
        && let Some(found) = std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|cand| cand.is_file())
    {
        return Ok(found);
    }
    fail(&format!(
        "Forma is missing; install {name} on PATH, set FORMFRAME_FORMA_BIN, or restore {}",
        p.display()
    ))
}

pub fn batch_output(job: &mut J, folder: &Path, id: &str) -> R<PathBuf> {
    let cwd = PathBuf::from(job["cwd"].s()?);
    let ext = job["out_format"].s().unwrap_or("glb").to_owned();
    let J::Arr(args) = &mut job["args"] else {
        return fail("Forma requires args");
    };
    if !matches!(
        args.first().and_then(|a| a.s().ok()),
        Some("eval" | "render" | "draw")
    ) {
        return fail("batch Forma requires eval, render or draw");
    }
    if args
        .iter()
        .filter(|a| matches!(a.s(), Ok("--out" | "-o")))
        .count()
        > 1
    {
        return fail("multiple Forma outputs");
    }
    if let Some(i) = args
        .iter()
        .position(|a| matches!(a.s(), Ok("--out" | "-o")))
    {
        return Ok(cwd.join(args.get(i + 1).ok_or("missing Forma output")?.s()?));
    }
    let subcommand = args[0].s()?;
    if !matches!(
        (subcommand, ext.as_str()),
        ("eval", "glb" | "obj") | ("render", "png") | ("draw", "svg")
    ) {
        return fail("use eval for GLB/OBJ, render for PNG, draw for SVG");
    }
    let path = folder.join("assets").join(format!("{id}.{ext}"));
    args.splice(1..1, [st("--out"), st(&path.to_string_lossy())]);
    Ok(path)
}

pub fn publish(job: &J, product: &Path, dispatch: &mut impl FnMut(&J) -> R<J>) -> R<J> {
    let ext = product
        .extension()
        .and_then(|e| e.to_str())
        .ok_or("Forma output needs an extension")?;
    let out = crate::Output::staged(product, ext)?;
    let mut staged = job.clone();
    let J::Arr(args) = &mut staged["args"] else {
        return fail("missing Forma args");
    };
    let i = args
        .iter()
        .position(|v| matches!(v.s(), Ok("--out" | "-o")))
        .ok_or("missing Forma output")?;
    args[i + 1] = st(&out.tmp.to_string_lossy());
    let result = dispatch(&staged)?;
    if result["exit_code"].u()? != 0 {
        return fail(&format!("Forma failed: {}", result.dump()));
    }
    if out.tmp.metadata()?.len() == 0 {
        return fail("Forma produced no output");
    }
    out.finish()?;
    Ok(result)
}
const TEXT_LIMIT: u64 = 1 << 20;

fn read_text(reader: impl Read) -> R<String> {
    let mut b = vec![];
    reader.take(TEXT_LIMIT + 1).read_to_end(&mut b)?;
    if b.len() as u64 > TEXT_LIMIT {
        return fail("Forma pipe text exceeds 1 MiB; use a file for large assets");
    }
    Ok(String::from_utf8(b)?)
}

pub fn async_execute(j: &J) -> R<J> {
    let mut staged = j.clone();
    let cwd = Path::new(j["cwd"].s()?);
    let J::Arr(args) = &mut staged["args"] else {
        return fail("missing Forma args");
    };
    let mut outputs = vec![];
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].s()?, "--out" | "-o" | "--render" | "--draw") {
            i += 1;
            let arg = args.get_mut(i).ok_or("missing Forma output")?;
            let path = cwd.join(arg.s()?);
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .ok_or("Forma output needs an extension")?;
            let output = crate::Output::staged(&path, &format!("part.{ext}"))?;
            *arg = st(&output.tmp.to_string_lossy());
            outputs.push(output);
        }
        i += 1;
    }
    let result = execute(&staged)?;
    if result["exit_code"].u()? == 0 {
        for o in outputs {
            if o.tmp.metadata()?.len() == 0 {
                return fail("Forma produced no output");
            }
            o.finish()?;
        }
    }
    Ok(result)
}
pub fn execute(j: &J) -> R<J> {
    let executable = binary()?;
    let args = j["args"].items()?.iter().map(J::s).collect::<R<Vec<_>>>()?;
    let cwd = Path::new(j["cwd"].s()?);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return fail("Forma cwd must be an existing absolute directory");
    }
    if j["dry_run"] == J::Bool(true) {
        return Ok(obj([("status", st("planned")), ("op", st("forma"))]));
    }
    let input = j["stdin"].s().unwrap_or("");
    if input.len() as u64 > TEXT_LIMIT {
        return fail("Forma stdin exceeds 1 MiB; use a .forma file");
    }
    let mut child = Command::new(executable)
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Err(error) = system::encoder(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (output, errors, status) = std::thread::scope(|scope| -> R<_> {
        let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
        let error = scope.spawn(|| read_text(stderr));
        let output = read_text(stdout);
        let status = child.wait()?;
        let sent = writer.join().map_err(|_| "Forma stdin worker stopped")?;
        let errors = error.join().map_err(|_| "Forma stderr worker stopped")??;
        if let Err(e) = sent {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                return Err(e.into());
            }
        }
        Ok((output?, errors, status))
    })?;
    Ok(obj([
        ("exit_code", num(status.code().unwrap_or(1) as usize)),
        ("stdout", st(&output)),
        ("stderr", st(&errors)),
    ]))
}

pub fn cli(args: &[String]) -> R<()> {
    if args.is_empty()
        || matches!(
            args[0].as_str(),
            "help" | "-h" | "--help" | "version" | "-V" | "--version" | "spec"
        )
    {
        let status = Command::new(binary()?).args(args).status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let mut j = obj([
        ("op", st("forma")),
        ("args", arr(args.iter().map(|s| st(s)))),
        ("cwd", st(&std::env::current_dir()?.to_string_lossy())),
    ]);
    // Native eval/render/draw consume stdin only when the positional script is absent or "-".
    let mut values = args[1..].iter();
    let mut script = None;
    while let Some(arg) = values.next() {
        match arg.as_str() {
            "--out" | "-o" | "--render" | "--draw" | "--size" | "--view" | "--unit"
            | "--dialect" | "-d" => {
                values.next();
            }
            "-" => script = Some("-"),
            s if !s.starts_with('-') => script = Some(s),
            _ => {}
        }
    }
    if matches!(args[0].as_str(), "eval" | "render" | "draw")
        && matches!(script, None | Some("-"))
        && !std::io::stdin().is_terminal()
    {
        j["stdin"] = st(&read_text(std::io::stdin().lock())?);
    }
    let pipe_setting = crate::setting(None, "FORMFRAME_PIPE")?;
    let response = server::request(
        &j,
        true,
        crate::autostart::LaunchOptions {
            pipe: pipe_setting.as_deref(),
            ..Default::default()
        },
    )?;
    if response["result"] == J::Null
        && let Ok(error) = response["error"].s()
    {
        return fail(error);
    }
    let r = &response["result"];
    std::io::stdout()
        .lock()
        .write_all(r["stdout"].s()?.as_bytes())?;
    std::io::stderr()
        .lock()
        .write_all(r["stderr"].s()?.as_bytes())?;
    std::process::exit(r["exit_code"].u()? as i32)
}
