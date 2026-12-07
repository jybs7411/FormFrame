# FormFrame

[![CI](https://github.com/sungkue/FormFrame/actions/workflows/ci.yml/badge.svg)](https://github.com/sungkue/FormFrame/actions/workflows/ci.yml)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-0078D6?style=flat-square)](#requirements)
[![Rust](https://img.shields.io/badge/Rust-2024%20(0%20external%20crates)-DEA584?style=flat-square)](#build--test)
[![GPU](https://img.shields.io/badge/GPU%20VRAM-0%20bytes-2EA44F?style=flat-square)](#why-formframe)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)

**Zero-dependency pure-Rust (`5.18 MiB`), 0% GPU headless 3D CLI for AI agents and automated game/video pipelines — Windows, macOS (Apple Silicon & Intel), and Linux.**

One JSON interface with **33 operations** covering procedural modeling (bundled **Forma v0.4.4**), skin-aware retopology & texture baking, multi-view & skeleton-free silhouette motion capture, 120 Hz secondary physics, local HDR/AgX CPU rendering, universal game VFX (`vfx_trails`, `vfx_particles`, `hitstops`), multi-shot cutscene editing (`edit`), audio beat detection, and parallel DAG batch execution with SHA-256 caching.

> **Docs & Guides**: **English** | [한국어 (README.ko.md)](README.ko.md) | [AI Agent Quickstart & 13 Recipes (AGENTS.md)](AGENTS.md) | [Architecture & macOS Matrix (docs/ARCHITECTURE.md)](docs/ARCHITECTURE.md) | [Contributing (CONTRIBUTING.md)](CONTRIBUTING.md)

---

## Why FormFrame?

- **Pure Rust, zero external Cargo crates**: Instant offline builds (`cargo build --release --offline`), `5.18 MiB` executable, no Python runtime or Blender installation required.
- **0% GPU VRAM**: Deterministic CPU software renderer with HDR PBR, 512²/1024² directional & local spot/cubemap shadow maps (`cast_shadows`), Poisson PCF, SSAO (`ao_strength`), screen-space contact shadows, `ssr`, `ssgi`, AgX/ACES tonemapping, procedural sky (`horizon`, `clouds`, `stars`), exponential `fog.density`, multi-res bloom, DoF, `chromatic_aberration`, `sharpen`, and 6 AOV passes (`rgb`, `alpha`, `depth`, `normal`, `mask`, `pose2d`).
- **Built for AI agents & CI**: Machine-readable JSON schema (`formframe tool describe --json`), compact model/geometry outputs (`inspect` `compact: true`, `forma` `--compact` / `compact: true`), `#include` / `#include_once` modular `.forma` preprocessing, declarative `look_preset` & `material_overrides[].preset` shorthands, atomic non-overwriting outputs, persistent daemon (Windows Named Pipe `\\.\pipe\formframe-v1` / macOS & Linux Unix socket `/tmp/formframe-v1.sock`), async job queue (`job-wait` `any: true`), and DAG-parallel `batch` pipelines with SHA-256 receipts.

---

## 30-Second Quickstart

### Requirements
- **Windows x64** (pre-built `bin/formframe.exe` included), **macOS** (Apple Silicon & Intel — build with `cargo build --release --offline`, native CoreText Korean/CJK subtitles + `h264_videotoolbox` support), or **Linux**
- `ffmpeg` and `ffprobe` on `PATH` (for MP4/audio encoding & decoding)
- *(Optional on macOS/Linux for `op: "forma"`)* Install [Forma CLI](THIRD_PARTY_NOTICES.md) on `PATH` or set `FORMFRAME_FORMA_BIN`
- *(For building from source)* Rust Edition 2024 toolchain & Python 3 (for test fixtures)

### Run on macOS / Linux (Apple Silicon, Intel, Ubuntu)

```bash
cargo build --release --offline
./target/release/formframe tool describe --json
echo '{"op":"inspect","model":"character.glb","compact":true}' | ./target/release/formframe submit --auto-start --json -
```

### Run the Self-Contained Demos (Windows — No External Assets Needed)

```powershell
# 1. Inspect the complete 33-op JSON schema
.\bin\formframe.exe tool describe --json

# 2. Procedural sword (Forma) -> Inspect -> AgX/HDR + Lightning/Ring VFX still PNG
.\bin\formframe.exe batch --auto-start --dry-run --json .\examples\quickstart-forma-shot.json
.\bin\formframe.exe batch --auto-start --json --human .\examples\quickstart-forma-shot.json

# 3. Procedural beacon -> 2 animated VFX shots (sparks, bolt, ring, rotating decal, step cut) -> multi-shot MP4 edit
.\bin\formframe.exe batch --auto-start --json --human .\examples\cutscene-vfx-batch.json
```

Outputs are saved with SHA-256 receipts under `results/quickstart/` and `results/cutscene_demo/`.

![FormFrame procedural Forma sword with AgX, HDR bloom, point light, lightning bolt, and shockwave ring rendered on CPU with 0% GPU](docs/demo-vfx-sword.jpg)
*Rendered directly by `examples/quickstart-forma-shot.json` in ~1.3s on CPU (0 bytes GPU VRAM, 60 MB peak RAM).*

---

## 33 Operations Map

### A. Procedural Modeling, Retopology & Assembly (4)
| `op` | Description | Key Options |
|---|---|---|
| `forma` | Procedural 3D modeling, CSG booleans, sweep, `subsurf`, `remesh`, `unwrap` via bundled Forma v0.4.4 (`#include` / `#include_once` preprocessing) | `args`, `stdin`, `cwd`, `compact` (`--compact`), `out_format` (`glb`/`png`/`svg`/`obj`) |
| `retopo` | Game-ready retopology (`skin_aware` QEM, `voxel` Forma remesh + LSCM UV, optional `instant_meshes`) | `mode`, `target_faces`, `ratio`, `joint_protect`, `smooth_iters`, `unwrap_uv`, `preserve_skin` |
| `bake-maps` | High-poly → low-poly multithreaded UV texture baking embedded into GLB (`base_color`, `normal`, `ao`) | `high`, `low`, `maps`, `size`, `cage_distance`, `ao_samples`, `pad_px`, `export_pngs` |
| `assemble` | Rigid bone-socket weapon/prop attachment, skinned apparel `weight_transfer`, mesh hiding | `attach` (`model`, `parent_bone`, `offset`, `rot_deg`, `scale`, `mode`, `source_mesh`), `hide_meshes` |

### B. Multi-View Mocap, Retargeting, Editing & Audio Sync (12)
| `op` | Description | Key Options |
|---|---|---|
| `sync-check` | Multi-view 2D joint event synchronization check (humanoid & quadruped) | `views`, `events`, `tolerance_f` |
| `triangulate` | Multi-view 2D → 3D reconstruction with Leave-One-Out outlier rejection & quadruped torso axis alignment | `cameras`, `views`, `error_px`, `meters_per_unit`, `subject_height_m`, `smooth` |
| `contact-detect` | Foot/hand ground contact span detection (`detect` / `plant_all`) | `tracks`, `mode`, `points`, `ground`, `height`, `speed` |
| `mirror-fix` | Standalone left/right joint swap repair | `tracks`, `groups` |
| `game-timing` | Game feel timing (`tell_s`, `hit_s`, `recovery_s`) → `retime` keyframe table | `timing`, `source_start`, `source_tell`, `source_hit`, `source_end`, `fps` |
| `beat-detect` | Audio (WAV/MP3/OGG/FLAC/MP4) BPM, beat grid, downbeats, onsets, and energy peaks | `audio`, `fps`, `min_bpm`, `max_bpm`, `sensitivity`, `beats_per_bar`, `max_duration_s` |
| `retarget` | 3D joint tracks → glTF/GLB retargeting (auto humanoid/quadruped, IK targets, apparel resolve, twist bones) | `mapping`, `timing`/`retime`, `bone_weights`, `clamp_limits`, `ik_targets`, `resolve_apparel`, `twist_bones`, `keep_static_bones` |
| `align` | Video-PTS-accurate clip retiming | `source_clip`, `video`, `keys`, `keep_static_bones` |
| `root-motion` | Root translation extraction (`extract`), in-place (`in_place`), or preserve (`keep`) | `source_clip`, `bone`, `mode`, `axes`, `keep_static_bones` |
| `clip-edit` | Non-destructive motion polish: pose deltas, hand presets, upper/lower layering, mirror, seamless loop, morph keys, compression | `deltas`, `hand_poses`, `layer`, `mirror`, `loop_blend_frames`, `compress_tol_deg`, `morph_keys`, `keep_static_bones` |
| `calibrate-camera` | Auto-calibrate per-panel orthographic cameras (`scale`, center, `yaw`/`pitch`) from 3D rest silhouette | `video`, `cameras`, `clip`, `frame`, `video_frame`, `pyramid`, `bg_mode` (`bilinear`), `shadow_suppress`, `mask_video` |
| `silhouette-fit` | **Skeleton-free video-to-3D motion capture** (`from_video`) with 3D Visual Hull IK seeding, 5× incremental subtree raster, 8-part ROI, shadow suppression, and auto foot lock | `from_video`, `source_clip`, `init_clip`, `video_range`, `use_hull`, `hull_res`, `auto_limits`, `bg_mode`, `shadow_suppress`, `pyramid`, `part_weights`, `fit_ik`, `fit_tail`, `auto_foot_lock`, `smooth_sigma`, `keep_static_bones` |

### C. CPU Rendering, Universal VFX, Cutscene Editing & Visual Review (8)
| `op` | Description | Key Options |
|---|---|---|
| `start` | Orthographic 3-view (`side`/`q45`/`front`) reference sheets + `cameras.json` for I2V video generators | `cameras`, `width`, `size`, `appearance`, `look_preset`, `lighting`, `quality`, `ssr`, `ssgi`, `ao_strength`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, `contact_shadows` |
| `shot` | Perspective & **ortho** cameras, multi-actor **`beats`**, **120 Hz secondary physics** (`spring_chains`/`cloth_sway`/`wind`), **local HDR lights** (`point_lights`/`spot_lights`, shadows, scatter, tube lights), **12 procedural shaders & presets** (`material_overrides`), **SSR·SSGI·procedural sky·exp fog·AgX/ACES**, **`look_preset`**, **universal VFX**, **chapters**, **6 AOVs**, and **Unity track export** | `look_preset`, `actors`, `beats`, `spring_chains`, `cloth_sway`, `wind`, `camera`/`camera_keys` (`projection`, `ortho_scale`, `curve: "step"`), `follow_actor`, `point_lights`, `spot_lights` (`cast_shadows`, `shadow_size`, `scatter`, `axis`, `length`), `light_keys`, `material_overrides` (`preset`, `shader`, `wear`, `wetness`, `dado_height`, `secondary_color`), `vfx_trails`, `vfx_particles`, `hitstops`, `chapters`, `passes`, `format` (`mp4`/`png_seq`), `quality`, `ssr`, `ssgi`, `ao_strength`, `chromatic_aberration`, `sharpen`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `background` (`horizon`, `clouds`, `stars`), `fog` (`density`), `bloom`, `dof` (`focus_actor`/`focus_bone`), `camera_out`, `light_track_out`, `track_space` (`gltf`/`unity`), `codec` (`libx264`→`h264_mf`→`h264_videotoolbox`→`mpeg4`) |
| `edit` | **Multi-shot cutscene editor**: stitch MP4 clips with `xfade` transitions and mix multi-track BGM/SFX audio | `clips` (`video`, `trim`, `fade_in_s`, `fade_out_s`, `transition`), `audio_tracks` (`audio`, `start_s`, `trim`, `volume`, `fade_in_s`, `fade_out_s`, `loop`), `width`, `height`, `fps`, `codec` |
| `compare` | Multi-clip & source-video comparison MP4 with 3D direct reprojection overlay and silhouette diff heatmap | `clips` (`overlay: {video, cameras, panel, alpha, skeleton, diff_silhouette, bg_mode, shadow_suppress}`), `look_preset`, `quality`, `tonemap_mode`, `ssr`, `ssgi`, `chromatic_aberration`, `sharpen`, `codec` |
| `sheet` | 6 fps + phase key-pose contact sheet PNG | `view`, `phases`, `columns`, `appearance`, `look_preset`, `quality`, `tonemap_mode`, `ssr`, `ssgi` |
| `trails` | Long-exposure motion trails + per-part accuracy (`parts`), timing delta (ms), `worst_windows`, error heatmap & HUD | `markers`, `groups`, `tracks`, `views2d`, `cameras`, `source_frames`, `color_mode` (`time`/`error`), `time_ticks`, `hud`, `timeline` |
| `reference` | Extract key reference frames and PTS timestamps from source video | `video`, `frames`, `columns`, `size` |
| `overlay` | Render 2D keypoint detection overlay contact sheet | `video`, `views2d`, `edges`, `source_size`, `frames`, `min_confidence` |

### D. Inspection, Quantitative QA, DAG Batch & Async Jobs (9)
| `op` | Description | Key Options |
|---|---|---|
| `inspect` | Inspect glTF/GLB nodes, bones, clips, meshes, bounding box (`compact: true` recommended for AI) | `model`, `compact` |
| `sample` | Extract 3D world-space bone positions at specified frames | `clip`, `bones`, `frames`, `fps` |
| `score` | Physics QA + 2D/3D fidelity + 8-part silhouette IoU/coverage/boundary/shift + `suggested_patches` | `config`, `thresholds`, `tracks`, `views2d`, `cameras`, `video`, `silhouette_size`, `bg_mode`, `shadow_suppress` |
| `diff` | Compare up to 15 clips against a baseline (bone rotation, marker trails, timing) | `clips`, `markers`, `fps` |
| `batch` | DAG-parallel multi-step pipeline with `@step_id` references, `only_if_pass`, per-step `async`, and SHA-256 caching | `root_dir`, `max_parallel` (`1..=256`), `actions` |
| `job-status` | Query status, elapsed time, and rendered frame progress of an async job | `job_id` |
| `job-wait` | Poll-free wait on one or many async jobs (`any: true` wakes on first completion) | `job_id`, `job_ids`, `any`, `timeout_ms` |
| `job-cancel` | Cancel a running async job and clean up child `ffmpeg` processes & partial outputs | `job_id` |
| `job-list` | List async jobs held by the daemon (scales `1,024..=4,096` records) | `status` |

---

## Feature Highlights

### 1. Universal Game VFX & Multi-Shot Cutscene `edit`
- **`vfx_trails[]`**: Bone-attached ribbon trails (`tip_offset`, `trail_s`) with directional `noise`, alpha-composited `edge_color`, additive HDR core (`intensity` + `bloom`), and custom PNG `texture`.
- **`vfx_particles[]`**: 7 built-in particle primitives — `sparks`, `dust`, `embers`, `rain`, `ring`, `bolt` (branched flickering lightning or straight laser when `jitter`/`branches`/`flicker_hz` = 0), and `decal` (planar ground projections & rotating magic circles with optional PNG `texture`).
- **`hitstops[]`**: Freeze actor animation and secondary physics during impact frames while particles and camera keep moving.
- **Cutscene `edit`**: Stitch multiple rendered `shot` MP4s with `xfade` transitions (`fadeblack`, `dissolve`, etc.) and multi-track BGM/SFX mixing (`loop`, `volume`, `start_s`, fades).

### 2. Local HDR Lighting, Procedural Materials, Reflections & AgX Film Grading
- **Parallel Strip Visibility-Buffer Rasterizer**: Zero-overdraw 16-row horizontal strip visibility buffer + range-culled parallel shadow map building across CPU cores (100% deterministic between 1 thread and multi-thread).
- `point_lights` & `spot_lights` with bone/actor attachment (`attach_actor`, `attach_bone`), keyframed `light_keys`, perspective/cubemap local shadow maps (`cast_shadows`, `shadow_size`), volumetric light scattering (`scatter`), and linear `tube` lights (`length`, `axis`).
- `material_overrides` matching material/node/mesh names (`*`/`?` wildcards) with 12 UV-free world-space procedural shaders (`standard`, `wood_plank`, `plaster`, `fabric`, `glass`, `mirror`, `concrete`, `wet_concrete`, `weathered_wall`, `brushed_metal`, `painted_metal`, `building_facade` with `wear`/`wetness`/`dado_height`/`secondary_color`), `material_overrides[].preset` shorthands (`concrete_dry`, `concrete_wet`, `weathered_plaster`, `plaster_clean`, `brushed_steel`, `painted_steel`, `warm_wood`, `dark_wood`, `clear_glass`, `frosted_glass`, `mirror`, `matte_fabric`), and HDR `emissive`.
- Declarative `look_preset` (`studio_pbr`, `cinematic_agx`, `night_interior`, `daylight_exterior`, `clay_turntable`, `preview_fast`) expanding to full film/lighting defaults with explicit-field overrides and zero render-loop overhead, alongside `tonemap_mode: "agx"`/`"aces"`, `ssr`, `ssgi`, `ao_strength`, procedural sky (`background`: `horizon`, `horizon_y`, `clouds`, `stars`, `seed`), exponential `fog.density` (`0..=8`), `chromatic_aberration`, `sharpen`, `color_balance` (`lift`/`gamma`/`gain`), `vignette`, `grain`, `contact_shadows`, multi-res `bloom`, and bone-tracking `dof`.
- **AI Token-Efficiency Suite**: `forma --compact` / `"compact": true` (1-line summary on clean scenes, full diagnostics on errors/non-watertight parts), `#include` / `#include_once` `.forma` modular preprocessing, `inspect` `"compact": true`, `look_preset`, and `material_overrides[].preset`.

### 3. Skeleton-Free Silhouette Mocap (`silhouette-fit` `from_video`)
- Extract 3D skeletal motion directly from calibrated multi-view video without any 2D pose detector: 3D Visual Hull IK seeding, 5× incremental subtree rasterization, bilinear background modeling (`bg_mode: "bilinear"`), chroma-aware shadow suppression (`shadow_suppress`), auto joint limits, rotation smoothing, and automatic foot locking (`auto_foot_lock`).

### 4. Elastic Multi-Core CPU Scheduler, High-Scale Daemon & Resource Controls
- **Elastic CPU Sharing**: A single active job automatically bursts across all configured threads; when `K` concurrent jobs or frames run simultaneously, each job dynamically scales down to its fair share (`total / K`) and yields excess workers mid-pass without starvation or over-subscription.
- `--threads 1..=256|auto` (`FORMFRAME_THREADS`) & `--renders 1..=256|auto` (`FORMFRAME_RENDERS`)
- `--mem-mb 256..=65536` (`FORMFRAME_MEM_MB`) scaling frame buffers, model cache (up to 4 GiB / 128 models), and async history (up to 512 MiB / 4,096 records)
- `--cpu-pct 10..=100` (`FORMFRAME_CPU_PCT`, default `80`) Windows Job Object hard cap for both daemon (`serve`/`--auto-start`) and `--standalone` (reserves 20% CPU headroom for desktop responsiveness; pass `100` to disable cap). `--standalone` processes share `Local\FormFrameStandalonePool-{pct}`.
- `FORMFRAME_CACHE_TTL_S` (default `300` seconds, `0` to disable): automatically evicts idle cached models and trims working-set RAM back to Windows.
- `--pipe NAME` (`FORMFRAME_PIPE`) for isolated daemon instances (Windows named pipe or Unix domain socket), `--standalone` for zero-daemon single-process runs, parallel `png_seq` staging, and `255..=512` concurrent connections.

---

## Build & Test

```powershell
cargo fmt --all -- --check
cargo test --offline --release
cargo build --release --offline
```

On Windows, copy `target\release\formframe.exe` to `bin\formframe.exe` (after stopping any running `formframe.exe` daemon) if you invoke `.\bin\formframe.exe` directly. On macOS/Linux, run `./target/release/formframe`.

For module boundaries, the cross-platform 33-op compatibility matrix, and v0.2+ architecture proposals, see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

---

## License & Third-Party Notices

- **FormFrame** is licensed under the [MIT License](LICENSE).
- Bundled [`tools/forma/forma.exe`](tools/forma/LICENSE) (**Forma v0.4.4**) is licensed under **GPL-3.0-or-later** and invoked solely as an external CLI subprocess. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for details.
