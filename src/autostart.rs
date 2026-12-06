use crate::{R, fail};
use std::{
    ffi::{OsStr, OsString, c_void},
    fs::OpenOptions,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle},
    },
    ptr::null_mut,
};
type H = *mut c_void;
#[repr(C)]
struct Startup {
    size: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    geometry: [u32; 7],
    flags: u32,
    show: u16,
    bytes: u16,
    data: *mut u8,
    input: H,
    output: H,
    error: H,
}
#[repr(C)]
struct Process {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        pattr: H,
        tattr: H,
        inherit: i32,
        flags: u32,
        env: H,
        cwd: *const u16,
        start: *mut Startup,
        out: *mut Process,
    ) -> i32;
    fn CreateEventW(sec: H, manual: i32, initial: i32, name: *const u16) -> H;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> H;
    fn SetEvent(event: H) -> i32;
    fn SetStdHandle(kind: u32, h: H) -> i32;
    fn WaitForMultipleObjects(n: u32, hs: *const H, all: i32, ms: u32) -> u32;
}
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}
fn event_name(pid: u32) -> Vec<u16> {
    wide(OsStr::new(&format!("Local\\FormFrameReady-{pid}")))
}
fn owned(h: H) -> R<OwnedHandle> {
    if h.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}
#[derive(Clone, Copy, Default)]
pub struct LaunchOptions<'a> {
    pub pipe: Option<&'a str>,
    pub cpu_pct: Option<usize>,
    pub pin: Option<bool>,
    pub threads: Option<usize>,
    pub renders: Option<usize>,
    pub mem_mb: Option<usize>,
}
pub fn launch(opts: LaunchOptions<'_>) -> R<()> {
    let path = std::env::current_exe()?;
    let caller = std::process::id();
    let name = event_name(caller);
    let event = owned(unsafe { CreateEventW(null_mut(), 1, 0, name.as_ptr()) })?;
    let mut cmd = OsString::from("\"");
    cmd.push(&path);
    cmd.push(format!("\" serve --ready-event={caller}"));
    if let Some(pin) = opts.pin {
        cmd.push(if pin { " --pin" } else { " --no-pin" });
    }
    if let Some(name) = opts.pipe {
        cmd.push(format!(" --pipe {name}"));
    }
    if let Some(pct) = opts.cpu_pct {
        cmd.push(format!(" --cpu-pct {pct}"));
    }
    if let Some(threads) = opts.threads {
        cmd.push(format!(" --threads {threads}"));
    }
    if let Some(renders) = opts.renders {
        cmd.push(format!(" --renders {renders}"));
    }
    if let Some(mem_mb) = opts.mem_mb {
        cmd.push(format!(" --mem-mb {mem_mb}"));
    }
    // A null environment block inherits the caller's FormFrame settings.
    let mut cmd = wide(&cmd);
    let program = wide(path.as_os_str());
    let cwd = wide(
        path.parent()
            .ok_or("missing executable directory")?
            .as_os_str(),
    );
    unsafe {
        let mut startup: Startup = std::mem::zeroed();
        startup.size = std::mem::size_of::<Startup>() as u32;
        let mut info: Process = std::mem::zeroed();
        // An unattended caller can capture all three standard handles; none may survive in the daemon.
        if CreateProcessW(
            program.as_ptr(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            0x08000000,
            null_mut(),
            cwd.as_ptr(),
            &mut startup,
            &mut info,
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let child = owned(info.process)?;
        drop(owned(info.thread)?);
        let handles = [event.as_raw_handle(), child.as_raw_handle()];
        match WaitForMultipleObjects(2, handles.as_ptr(), 0, 30000) {
            0 | 1 => Ok(()),
            258 => fail("server startup timed out; inspect the FormFrame server log"),
            _ => Err(std::io::Error::last_os_error().into()),
        }
    }
}
pub fn prepare(pid: u32) -> R<u32> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(std::env::temp_dir().join("formframe-server.jsonl"))?;
    if unsafe { SetStdHandle((-12i32) as u32, log.as_raw_handle()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let _ = log.into_raw_handle();
    Ok(pid)
}
pub fn ready(pid: u32) -> R<()> {
    let event = owned(unsafe { OpenEventW(2, 0, event_name(pid).as_ptr()) })?;
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
