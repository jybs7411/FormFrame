//! Thin bridge between the web UI and the FormFrame CLI. The CLI starts the
//! daemon, frames the pipe protocol and resolves relative paths for us.
use serde_json::Value;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::UNIX_EPOCH,
};

const VIEWABLE: [&str; 6] = ["png", "jpg", "jpeg", "mp4", "glb", "json"];

fn root() -> PathBuf {
    std::env::var_os("FORMFRAME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
            manifest.ancestors().nth(2).unwrap_or(manifest).to_owned()
        })
}

fn binary() -> PathBuf {
    let root = root();
    if cfg!(windows) {
        root.join("bin/formframe.exe")
    } else {
        root.join("target/release/formframe")
    }
}

fn run(args: &[&str], stdin: Option<String>) -> Result<Value, String> {
    let mut cmd = Command::new(binary());
    cmd.args(args)
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", binary().display()))?;
    let mut pipe = child.stdin.take().ok_or("no stdin")?;
    if let Some(text) = stdin {
        pipe.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    }
    drop(pipe);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    // Failed jobs exit 1 but still print `{error, hint}` on stdout.
    serde_json::from_slice(&out.stdout)
        .map_err(|_| String::from_utf8_lossy(&out.stderr).trim().to_string())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !s.starts_with('-')
}

#[tauri::command]
fn workspace() -> String {
    root().display().to_string()
}

#[tauri::command]
async fn discover(kind: String, name: Option<String>) -> Result<Value, String> {
    blocking(move || match (kind.as_str(), name.as_deref()) {
        ("index", None) => run(&["tool", "index", "--json"], None),
        ("describe", Some(n)) if name_ok(n) => {
            run(&["tool", "describe", "--op", n, "--json"], None)
        }
        ("template", Some(n)) if name_ok(n) => run(&["tool", "template", n, "--json"], None),
        _ => Err("unknown discovery request".into()),
    })
    .await
}

#[tauri::command]
async fn submit(job: Value) -> Result<Value, String> {
    blocking(move || run(&["submit", "--auto-start", "--json", "-"], Some(job.to_string()))).await
}

fn absolute(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() { p } else { root().join(p) }
}

/// FormFrame never overwrites and never creates folders, so create the parent
/// folder and move to the next unused `_vN` name if the output is taken.
#[tauri::command]
fn prepare_output(path: String) -> Result<String, String> {
    if let Some(dir) = absolute(&path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(free_name(path))
}

fn free_name(path: String) -> String {
    if !absolute(&path).exists() {
        return path;
    }
    let p = Path::new(&path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    let base = match stem.rsplit_once("_v") {
        Some((b, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => b,
        _ => stem,
    };
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (2..10_000)
        .map(|n| p.with_file_name(format!("{base}_v{n}{ext}")))
        .find(|c| !absolute(&c.to_string_lossy()).exists())
        .map(|c| c.to_string_lossy().replace('\\', "/"))
        .unwrap_or(path)
}

fn viewable(p: &Path) -> bool {
    p.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| VIEWABLE.contains(&e.to_ascii_lowercase().as_str()))
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<(u64, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() && depth < 6 {
            walk(&path, depth + 1, found);
        } else if meta.is_file() && viewable(&path) {
            let time = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            found.push((time, path.display().to_string()));
        }
    }
}

#[tauri::command]
async fn recent_outputs() -> Result<Vec<String>, String> {
    blocking(|| {
        let mut found = vec![];
        walk(&root().join("results"), 0, &mut found);
        found.sort_by_key(|f| std::cmp::Reverse(f.0));
        Ok(found.into_iter().take(200).map(|f| f.1).collect())
    })
    .await
}

#[tauri::command]
async fn read_output(path: String) -> Result<tauri::ipc::Response, String> {
    blocking(move || {
        let p = absolute(&path);
        if !viewable(&p) {
            return Err("only png, jpg, mp4, glb and json can be previewed".into());
        }
        let size = std::fs::metadata(&p)
            .map_err(|e| format!("{}: {e}", p.display()))?
            .len();
        if size > 256 << 20 {
            return Err("file is larger than 256 MiB".into());
        }
        std::fs::read(&p)
            .map(tauri::ipc::Response::new)
            .map_err(|e| e.to_string())
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run_app() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            workspace,
            discover,
            submit,
            prepare_output,
            recent_outputs,
            read_output
        ])
        .run(tauri::generate_context!())
        .expect("error while running FormFrame Studio");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taken_outputs_move_to_the_next_version() {
        let dir = std::env::temp_dir().join(format!("ff-gui-{}", std::process::id()));
        let at = |n: &str| dir.join(n).to_string_lossy().replace('\\', "/");
        let out = prepare_output(at("new/still.png")).unwrap();
        assert_eq!(out, at("new/still.png"));
        std::fs::write(&out, b"").unwrap();
        assert_eq!(free_name(out), at("new/still_v2.png"));
        std::fs::write(at("new/still_v2.png"), b"").unwrap();
        assert_eq!(free_name(at("new/still_v2.png")), at("new/still_v3.png"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
