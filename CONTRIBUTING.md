# Contributing to FormFrame

Thank you for your interest in contributing to FormFrame!

## Core Engineering Principles

1. **Zero external Cargo crates**: Keep `Cargo.toml` dependency-free (`std` + minimal OS FFI for Win32 / macOS CoreText·CoreGraphics / POSIX libc only). Small binary size, instant offline builds, and zero supply-chain drift are core features.
2. **GPU 0% / Deterministic CPU pipeline**: All rendering, skinning, secondary physics, silhouette fitting, and VFX run deterministically on the CPU with no GPU driver requirement.
3. **JSON-first & Schema-verified**: Every operation and option must be declared in `job.schema.json` (exposed via `formframe tool describe --json`) and documented in `AGENTS.md` and `README.md`.
4. **Atomic outputs**: Never silently overwrite existing output files; fail cleanly or require a new path / batch `version`.

## Development & Verification

Prerequisites (Windows x64, macOS, or Linux):
- Rust toolchain (Edition 2024)
- Python 3 (for test fixtures in `tests/`)
- `ffmpeg` and `ffprobe` on `PATH`

Run the full check suite before opening a PR:

```powershell
cargo fmt --all -- --check
cargo test --offline --release
cargo build --release --offline
```

If you add or modify CLI operations or options:
1. Update `job.schema.json`
2. Add or update tests in `tests/` (note cross-platform CI compatibility in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md))
3. Update `AGENTS.md`, `README.md`, `README.ko.md`, and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
