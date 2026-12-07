use super::GpuCaps;
use super::gl::Gl;

pub(super) struct PlatformContext;

pub(super) fn create_context() -> Result<(Gl, GpuCaps, PlatformContext), String> {
    Err("GPU OpenGL backend is currently supported on Windows and Linux; using CPU renderer".into())
}
