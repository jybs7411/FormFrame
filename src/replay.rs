use crate::R;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, Write},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::fail;
    use std::{ffi::c_void, os::windows::fs::OpenOptionsExt};
    type H = *mut c_void;
    #[link(name = "cabinet")]
    unsafe extern "system" {
        fn CreateCompressor(algorithm: u32, alloc: H, handle: *mut H) -> i32;
        fn CreateDecompressor(algorithm: u32, alloc: H, handle: *mut H) -> i32;
        fn Compress(
            h: H,
            input: *const u8,
            n: usize,
            output: *mut u8,
            cap: usize,
            written: *mut usize,
        ) -> i32;
        fn Decompress(
            h: H,
            input: *const u8,
            n: usize,
            output: *mut u8,
            cap: usize,
            written: *mut usize,
        ) -> i32;
        fn CloseCompressor(h: H) -> i32;
        fn CloseDecompressor(h: H) -> i32;
    }
    pub struct Replay {
        file: File,
        enc: H,
        dec: H,
        buf: Vec<u8>,
        pub bytes: u64,
    }
    impl Replay {
        pub fn new() -> R<Self> {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .custom_flags(0x04000000 | 0x08000000)
                .open(std::env::temp_dir().join(format!(
                    "formframe-replay-{}-{}.tmp",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                )))?;
            let mut s = Self {
                file,
                enc: std::ptr::null_mut(),
                dec: std::ptr::null_mut(),
                buf: vec![],
                bytes: 0,
            };
            unsafe {
                if CreateCompressor(3, std::ptr::null_mut(), &mut s.enc) == 0
                    || CreateDecompressor(3, std::ptr::null_mut(), &mut s.dec) == 0
                {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
            Ok(s)
        }
        pub fn store(&mut self, frame: &[u8]) -> R<()> {
            self.buf.resize(frame.len(), 0);
            let mut n = 0;
            let compressed = unsafe {
                Compress(
                    self.enc,
                    frame.as_ptr(),
                    frame.len(),
                    self.buf.as_mut_ptr(),
                    self.buf.len(),
                    &mut n,
                )
            } != 0
                && n < frame.len();
            let data = if compressed { &self.buf[..n] } else { frame };
            self.file
                .write_all(&(if compressed { n as u32 } else { 0 }).to_le_bytes())?;
            self.file.write_all(data)?;
            self.bytes += 4 + data.len() as u64;
            Ok(())
        }
        pub fn rewind(&mut self) -> R<()> {
            self.file.rewind()?;
            Ok(())
        }
        pub fn next(&mut self, frame: &mut [u8]) -> R<()> {
            let mut hdr = [0; 4];
            self.file.read_exact(&mut hdr)?;
            let n = u32::from_le_bytes(hdr) as usize;
            if n == 0 {
                self.file.read_exact(frame)?
            } else {
                if n > frame.len() {
                    return fail("bad replay frame");
                }
                self.file.read_exact(&mut self.buf[..n])?;
                let mut written = 0;
                if unsafe {
                    Decompress(
                        self.dec,
                        self.buf.as_ptr(),
                        n,
                        frame.as_mut_ptr(),
                        frame.len(),
                        &mut written,
                    )
                } == 0
                    || written != frame.len()
                {
                    return fail("replay decompression failed");
                }
            }
            Ok(())
        }
    }
    impl Drop for Replay {
        fn drop(&mut self) {
            unsafe {
                if !self.enc.is_null() {
                    CloseCompressor(self.enc);
                }
                if !self.dec.is_null() {
                    CloseDecompressor(self.dec);
                }
            }
        }
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use crate::fail;
    pub struct Replay {
        file: File,
        pub bytes: u64,
    }
    impl Replay {
        pub fn new() -> R<Self> {
            let path = std::env::temp_dir().join(format!(
                "formframe-replay-{}-{}.tmp",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)?;
            let _ = std::fs::remove_file(&path);
            Ok(Self { file, bytes: 0 })
        }
        pub fn store(&mut self, frame: &[u8]) -> R<()> {
            self.file.write_all(&0u32.to_le_bytes())?;
            self.file.write_all(frame)?;
            self.bytes += 4 + frame.len() as u64;
            Ok(())
        }
        pub fn rewind(&mut self) -> R<()> {
            self.file.rewind()?;
            Ok(())
        }
        pub fn next(&mut self, frame: &mut [u8]) -> R<()> {
            let mut hdr = [0; 4];
            self.file.read_exact(&mut hdr)?;
            if u32::from_le_bytes(hdr) != 0 {
                return fail("bad replay frame");
            }
            self.file.read_exact(frame)?;
            Ok(())
        }
    }
}

pub use platform::Replay;
