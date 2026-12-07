# FormFrame — AI Agent Quickstart & Operations Guide

> **FormFrame** (`.\bin\formframe.exe` / macOS·Linux `cargo build --release --offline`, `5.18 MiB`, 34개 명령)은 AI 에이전트가 무거운 Blender 대신 쓰는 **순수 Rust(외부 크레이트 0) · GPU 0% 크로스플랫폼(Windows · macOS · Linux) 헤드리스 3D 통합 CLI**다. 프로시저럴 모델링(**Forma v0.4.4** 연동)·**자동 리깅/복셀 측지선 스키닝(`rig`)**, 리토폴로지·맵 베이크, 멀티뷰·실루엣 모션 캡처(`from_video`), 120Hz 2차 물리, 로컬 조명·절차적 재질·AgX/ACES CPU 렌더, **범용 게임 VFX(`vfx_trails`·`vfx_particles`·`hitstops`)**, **멀티샷 컷신 편집(`edit`)**, 오디오 비트 검출, 다중 파이프·병렬 배치를 단일 JSON 인터페이스로 제공한다.

> **문서 맵**: [영문 README](README.md) | [국문 README](README.ko.md) | [아키텍처·macOS 호환표·확장 설계](docs/ARCHITECTURE.md) | [기여 규칙](CONTRIBUTING.md) | [서드파티 라이선스](THIRD_PARTY_NOTICES.md) | [JSON 스키마](job.schema.json)

---

## 1. 30초 온보딩 & 빠른 라우팅

### 기본 호출 규약
```powershell
Set-Location <FORMFRAME_DIR>

# 1) 전체 JSON 스키마(34개 op) 및 내장 레시피 조회 (정확한 필드명 확인 시 1회)
.\bin\formframe.exe tool describe --json

# 2) 단일 작업 JSON 실행 (데몬 자동 시작 + 기계 판독 JSON 출력)
'{"op":"inspect","model":"actor.glb","compact":true}' | .\bin\formframe.exe submit --auto-start --json -

# 3) 파일 기반 배치 드라이런 검증 / 실행
.\bin\formframe.exe batch --auto-start --dry-run --json job.json
.\bin\formframe.exe batch --auto-start --json job.json

# 4) Forma DSL 문법 확인 (프로시저럴 모델링 전 1회)
.\bin\formframe.exe forma spec
```
- **상주 파이프/소켓 직접 호출**(대량 반복 시): Windows `\\.\pipe\formframe-v1` / macOS·Linux `/tmp/formframe-v1.sock` (4-byte LE `uint32` 길이 + UTF-8 JSON 요청/응답, **절대 경로** 사용).
- **응답 형식**: 성공 `{ "result": ..., "metrics": ... }`, 실패 `{ "error": "...", "hint": "..." }` (종료 코드 `1`).
  - 주의: `score`의 `result.status == "fail"`은 분석 자체는 성공이므로 종료 코드 `0`이다. 반드시 `result.status`를 확인한다.

### 빠른 라우팅 표 (작업 목표 → 추천 `op` & 레시피)
| 원하는 작업 | 사용할 `op` | 추천 레시피 |
|---|---|---|
| 모델 본·메시·클립 구조 파악 | `inspect` (`"compact": true`) | 온보딩 |
| 정적 메시 자동 리깅·측지선 스키닝·극단 각도 QA | `rig` → `retarget` | [4.3 리깅·모션 연동](#43-모션--리깅--실루엣-캡처--unity-연동) |
| AI 하이폴 메시 → 게임용 리토포 + 맵 베이크 | `retopo` → `bake-maps` | [레시피 2](#레시피-2--ai-3d-하이폴-메시--리토폴로지--3종-맵-베이크glb-임베드) |
| 2D 관절(멀티뷰) → 3D 모션 리타겟 + QA | `triangulate` → `contact-detect` → `retarget` → `score`/`trails` | [레시피 3](#레시피-3--4족--휴머노이드-멀티뷰-모션-추출--자가-치유-리타겟--충실도-검증) |
| 기존 클립 보정·무비디오 `keyposes` 합성·호흡/시선·2차 물리 GLB 베이크 | `clip-edit` | [레시피 4](#레시피-4--clip-edit-정밀-수정--무비디오-키포즈-합성--호흡시선--물리-베이크) |
| AI 영상기(WAN/VACE/Flow/Kling)용 6종 AOV·카메라워크 | `shot` (`passes`, `camera_keys`, `shake`) | [레시피 5](#레시피-5--ai-영상-생성기wan--vace--flow--kling용-6종-aov--카메라-워크--오디오) |
| 원본 영상 위 3D 직접 재투영 / 실루엣 차분 비교 | `compare` (`overlay`, `diff_silhouette`) | [레시피 6](#레시피-6--원본-영상-위-3d-직접-재투영-오버레이-비교-compare) |
| QA 통과 시에만 무거운 영상 비동기 렌더 | `batch` (`only_if_pass`, `async: true`) + `job-*` | [레시피 7](#레시피-7--비동기-비디오-큐--qa-통과-조건부-실행-즉시-리턴) |
| BGM 비트 검출 + Unity 카메라/조명 트랙 추출(무렌더) | `beat-detect` + `shot` (`passes: []`, `track_space: "unity"`) | [레시피 8](#레시피-8--bgm-비트-검출--조명-큐--unity-카메라조명-트랙-사전-계산-무렌더) |
| H3 멀티뷰 카메라 보정 + 기존 클립 실루엣 정밀 피팅 | `calibrate-camera` → `silhouette-fit` → `score`/`compare` | [레시피 9](#레시피-9--h3-멀티뷰-카메라-자동-보정f0--512px-피라미드루트-우선꼬리-사슬-실루엣-피팅--정밀-qa--차분-오버레이) |
| 2D 관절 검출기 없이 멀티뷰 영상에서 직접 모션 캡처 | `calibrate-camera` → `silhouette-fit` (`from_video: true`) | [레시피 10](#레시피-10--스켈레톤2d-포즈-검출기-없이-h3-멀티뷰-영상만으로-3d-모션-직접-캡처-from_video) |
| 비트 타임라인 + 120Hz 2차 물리 + 인게임 정사영 추적 + 자막 | `shot` (`beats`, `spring_chains`, `cloth_sway`, `ortho`, `follow_actor`, `chapters`) | [레시피 11](#레시피-11--비트-타임라인--120hz-2차-물리--인게임-정사영-팔로우--챕터-자막-shot) |
| 검기·스파크·히트스톱 + 멀티샷 전환·BGM/SFX 컷신 | `shot` (`vfx_*`, `hitstops`, `dof`) → `edit` | [레시피 12](#레시피-12--액션-이펙트vfx히트스톱--멀티샷-컷신-edit) |
| 번개(`bolt`)·마법진(`decal`)·먹/불꽃 커스텀 텍스처 VFX | `shot` (`vfx_trails`, `vfx_particles`, `noise`, `edge_color`, `texture`) | [레시피 13](#레시피-13--범용-vfx-응용-번개-bolt--회전-데칼-decal--윤곽노이즈커스텀-png-텍스처) |

### 병렬 · 리소스 · 실행 제어 옵션
| CLI 플래그 | 환경변수 | 범위 / 값 | 기본값 및 동작 |
|---|---|---|---|
| `--threads N\|auto` | `FORMFRAME_THREADS` | `1..=256` 또는 `auto` | 생략 시 `floor(cores×3/4)` (`2..=32`). `--cpu-pct`만 지정 시 `floor(cores×pct/100)` (`1..=128`). `auto`=전체 논리 코어(최대 256). CLI가 환경변수보다 우선. |
| `--renders N\|auto` | `FORMFRAME_RENDERS` | `1..=256` 또는 `auto` | 기본값=선택한 `--threads` 수. 동시 렌더 워커 상한. |
| `--cpu-pct N` | `FORMFRAME_CPU_PCT` | `10..=100` | 기본 `80`%(Windows Job Object CPU 상한으로 데스크톱 20% 여유 보장; `serve`/`--auto-start`/자식 인코더/`--standalone` 모두 적용). `--standalone`은 같은 세션에서 `Local\FormFrameStandalonePool-{pct}` 공유. `100`이면 한도 해제. |
| `--renderer cpu\|gpu\|auto` | `FORMFRAME_RENDERER` | `cpu`, `gpu`, `auto` | 기본 `"cpu"`(GPU VRAM 0B · 1스레드=멀티스레드 비트 결정론 유지). `"gpu"`/`"auto"` 지정 시 외부 크레이트 0개 동적 FFI OpenGL 4.3/3.3+(Windows `WGL` / Linux `EGL`) + 하드웨어 H.264(`h264_nvenc`→`h264_mf`→`h264_videotoolbox`→`libx264`→`mpeg4`) 가속 활성(macOS/노GPU 환경은 자동 CPU 폴백). |
| `--mem-mb N` | `FORMFRAME_MEM_MB` | `256..=65536` | 내부 하한 280 MB. 생략 시 `threads<=2`는 280 MB, 그 이상은 `threads×128 MiB`(`512 MiB..=8 GiB`). 모델 캐시(`6..=128`개, `256 MiB..=4 GiB`)·비동기 큐(`64 MiB..=512 MiB`)가 이에 비례 확장. |
| — | `FORMFRAME_CACHE_TTL_S` | 초 (`u64`, 기본 `300`) | 상주 데몬에서 지정 초(기본 5분) 동안 미사용된 모델 캐시를 자동 해제하고 OS 워킹셋 RAM을 반환(`0`이면 자동 정리 끔). |
| — | `FORMFRAME_FORMA_BIN` | 실행 파일 경로 | macOS/Linux 또는 커스텀 위치의 `forma` 바이너리 경로 지정(생략 시 `tools/forma/forma[.exe]` → `PATH` 순 탐색). |
| `--pin` / `--no-pin` | `FORMFRAME_PIN=1` / `FORMFRAME_NO_PIN=1` | 불리언 | 기본 OS 자동 스케줄링. `--pin` 시 물리 코어 우선 affinity(`>64`스레드는 64비트 마스크 한계로 자동 생략). |
| `--pipe NAME` | `FORMFRAME_PIPE` | `[A-Za-z0-9_-]{1,48}` | 데몬과 작업 목록을 파이프별로 격리(`--auto-start`도 동일 파이프 사용). |
| `--standalone` | — | 플래그 | 파이프 없이 현재 프로세스에서 직접 실행(내부 비동기 완료까지 대기 후 종료). |
| — | `FORMFRAME_FSYNC=1` | `1` (opt-in) | `png_seq` 프레임마다 디스크 fsync 강제(기본 꺼짐: 워커 병렬 임시 쓰기 후 하드 링크 공개. 단일 PNG·배치 영수증은 항상 동기화). |
| — | `FORMFRAME_SYNC_WARN_S` | 초 (`f64`) | 기본 `10`(0 이하로 끔). 동기 요청이 파이프를 임계 초 이상 점유하면 `metrics.warnings`와 데몬 로그에 경고 기록. |

- **동시성 확장 한도**: 동시 파이프 연결 `(threads×4).clamp(255, 512)`개, 동시 배치 슬롯 `(max(threads, renders)×2).clamp(8, 512)`개, 비동기 작업 레코드 `(workers×32).clamp(1024, 4096)`개.
- **데몬 전달**: `--auto-start`는 `--threads`/`--renders`/`--mem-mb`/`--cpu-pct`/`--pin`/`--pipe`/`--renderer` 설정을 새 데몬에 그대로 전달한다.
- **비차단 처리 · 탄력적 멀티코어 분배**: 렌더 중에도 조회(`inspect`/`job-*`)·드라이런·비동기 제출을 즉시 처리한다. 단일 작업(1샷/1스텝)은 사용 가능한 모든 CPU 코어로 자동 확장되어 수평 스트립 Visibility Buffer 래스터·그림자 맵을 병렬 계산하고, `K`개 동시 작업(`serve`/`batch`/멀티프레임)이 실행되면 작업당 공정 코어 수(`total / K`)로 동적 축소·양보(`should_yield_worker`)하여 과구독 없이 전체 코어를 100% 활용한다. 배치 `max_parallel`(`1..=256`, 기본 `min(threads, 256)`)은 독립 액션 동시 수를 제한하며 남은 유휴 스레드로 액션 내부 DAG 스텝을 동적 확장한다.

### AI 토큰 · 시간 · 하드웨어 절감 5대 철칙
1. **`inspect`는 항상 `"compact": true` 먼저, `forma`는 `--compact`(`"compact": true`) & `#include` 먼저**: `inspect`는 15줄 요약으로 받고, `forma` 다중 파츠 씬은 `"compact": true`(CLI `--compact`/`--summary`)로 정상 시 1줄 요약(오류·비다면체 발생 시 자동 전체 출력)으로 토큰을 95%+ 절감한다. 반복 모듈은 `.forma` 내 `#include "path.forma"` / `#include_once "path.forma"`로 재사용한다.
2. **렌더 옵션은 `look_preset` · `material_overrides[].preset`으로 압축**: `shot`/`start`/`compare`/`sheet`에서 `look_preset`(PBR: `studio_pbr`/`cinematic_agx`/`night_interior`/`daylight_exterior`/`clay_turntable`/`preview_fast`, NPR 분위기: `ink_wash_drama`/`stylized_cel`/`dark_fantasy_rim`)과 `material_overrides[].preset`(`concrete_wet`/`weathered_plaster`/`brushed_steel` 등 12종)을 쓰면 JSON 입력 토큰을 크게 줄이면서도 개별 필드로 언제든 덮어쓸 수 있다(미사용 시 렌더 루프 오버헤드 0%).
3. **2단계 이상은 무조건 `op: "batch"`로 한 번에**: `@step_id`(산출물 파일), `@step_id.cameras`, `@step_id.camera_track`, `@step_id.light_track`, `@step_id.result.<field>` 참조로 중간 데이터를 컨텍스트에 올리지 않고 SHA-256 캐시를 재사용한다.
4. **이미지 비전보다 JSON 진단 먼저**: `score`의 `suggested_patches`·`detail.worst_frames`와 `trails`의 `parts`·`worst_windows`·`timing_delta_ms`로 1차 수정을 끝내고, 최종 검수에만 PNG/MP4를 본다.
5. **렌더 품질 단계적 사용 & 원자적 보호**: 빠른 반복·검수에는 `look_preset: "preview_fast"`(`quality: "fast"`), 최종 컷에는 `"high"`를 사용한다. 기존 출력 파일이 있으면 덮어쓰지 않고 실패한다.

---

## 2. 34개 명령 전체 맵

### A. 모델링 · 지오메트리 · 자동 리깅 · 에셋 조립 (5개)
| `op` | 역할 | 핵심 옵션 |
|---|---|---|
| `forma` | 프로시저럴 3D 모델링·불리언·스윕·`subsurf`·`remesh`·`unwrap` (`batch` 1급 지원, `#include`·`#include_once` 전처리) | `args`, `stdin`, `cwd`, `compact` (`--compact`), `out_format` (`glb`/`png`/`svg`/`obj`) |
| `rig` | **정적 메시 자동 골격(`auto_skeleton`) + 복셀 측지선(`geodesic`) LBS 스키닝 + `twist_bones` + 선언형 `weight_edit` + 극단 각도 `rig_qa`** | `mode` (`auto`/`bind`/`weight_edit`/`qa_only`), `skeleton` (`humanoid`/`quadruped`/`custom`), `front`, `landmarks`, `twist_bones`, `binding` (`geodesic`/`euclidean`), `voxel_res`, `weight_edit` (`isolate_branches`, `falloff_curve`, `max_influences`), `rig_qa`, `qa_angles_deg` |
| `retopo` | 게임/모션용 리토폴로지 (`skin_aware` 관절 변형 루프 정렬·Crease 보존 QEM + Delaunay Edge-Flip·체적 보존 Taubin 정화 / `voxel` Forma 리메시 / 선택 `instant_meshes`) | `mode`, `target_faces`, `ratio`, `joint_protect`, `align_joint_loops`, `crease_angle_deg`, `purify_slivers`, `edge_flip_iters`, `smooth_iters`, `voxel_size`, `unwrap_uv`, `preserve_skin`, `tool_path` |
| `bake-maps` | 하이폴 → 로우폴 UV 텍스처 베이크 후 GLB 자동 임베드 (`base_color`, `normal`, `ao`, 멀티스레드 병렬) | `high`, `low`, `maps`, `size`, `cage_distance`, `ao_samples`, `pad_px`, `export_pngs` |
| `assemble` | 무기·소품 본 소켓 부착(`rigid`), 의상 스킨 복사(`weight_transfer`), 기존 파츠 숨김 | `attach` (`model`, `parent_bone`, `offset`, `rot_deg`, `scale`, `mode`, `source_mesh`), `hide_meshes` |

### B. 멀티뷰 복원 · 모션 리타겟 · 편집 · 오디오 싱크 (12개)
| `op` | 역할 | 핵심 옵션 |
|---|---|---|
| `sync-check` | 멀티뷰 2D 관절 이벤트(극점/접지) 동기화 점검 (4족 수평 체형 지원) | `views`, `events`, `tolerance_f`, `detection_pass`, `min_confidence`, `joint_names` |
| `triangulate` | 멀티뷰 2D → 3D 복원 + **Leave-One-Out 아웃라이어 뷰 자동 배제** + **4족 동적 몸통 축/좌우 체인 교정** | `cameras`, `views`, `fps`, `error_px`, `meters_per_unit`, `subject_height_m`, `calib_frames`, `calib_count`, `panel_gate_m`, `smooth` |
| `contact-detect` | 발/손 접지 구간 검출 (`detect` / `plant_all`) | `tracks`, `mode`, `points`, `ground`, `height`, `speed`, `up_axis`, `meters_per_unit` |
| `mirror-fix` | 좌우 관절 스왑 단독 보정 | `tracks`, `groups` |
| `game-timing` | 게임 연출 초(`tell_s`, `hit_s`, `recovery_s`) → `retime` 키 생성 | `timing`, `source_start`, `source_tell`, `source_hit`, `source_end`, `fps` |
| `beat-detect` | 오디오(WAV/MP3/OGG/FLAC/MP4) BPM·박자·강박(Downbeat)·온셋·에너지 피크 자동 검출 | `audio`, `fps`, `min_bpm`, `max_bpm`, `sensitivity`, `beats_per_bar`, `max_duration_s` |
| `retarget` | 3D 관절 → 캐릭터 GLB 리타겟 (자동 휴머노이드/4족 3점 척추 + 중앙값 스케일 + 로컬 IK pole + 자가치유) | `mapping`, `timing`/`retime`, `curves`, `interpolation`, `bone_weights`, `clamp_limits`, `ik_targets`, `resolve_apparel`, `twist_bones`, `keep_static_bones`, `idle_in_s`, `idle_from_s`, `rotation_sigma`, `hit_protect` |
| `align` | 영상 PTS 기준 기존 클립 리타임 정렬 | `source_clip`, `video`, `keys`, `fps`, `source_fps`, `keep_static_bones` |
| `root-motion` | 루트 이동 추출(`extract`) / 제자리화(`in_place`) / 유지(`keep`) | `source_clip`, `bone`, `mode`, `axes`, `fps`, `keep_static_bones` |
| `clip-edit` | **무비디오 `keyposes` 모션 합성** (`anticipation`/`overshoot`/`settle` + 무기 끝 `tip_offset` IK) · **애디티브 마이크로 모션**(`breathing`/`idle_sway`/`look_at`) · **120Hz 2차 물리 GLB 베이크(`bake_physics`)** · 레이어·델타·손 포즈·좌우 반전·루프·압축·모프 | `source_clip` 또는 `keyposes`, `frames`, `breathing`, `idle_sway`, `look_at`, `bake_physics`, `deltas`, `hand_poses`, `layer`, `mirror`, `loop_blend_frames`, `compress_tol_deg`, `compress_tol_m`, `morph_keys`, `keep_static_bones` |
| `calibrate-camera` | **대기 자세(`f0`) 3D 실루엣으로 패널별 카메라(스케일·중심·yaw/pitch) 자동 보정** → 정합된 `cameras.json` 출력 | `video`, `cameras`, `clip`, `frame`, `video_frame`, `panels`, `pyramid` (`[96,256]`), `max_yaw_deg`, `max_pitch_deg`, `max_scale_pct`, `bg_color`, `bg_mode` (`bilinear`), `bg_threshold`, `shadow_suppress`, `shadow_chroma`, `mask_video` |
| `silhouette-fit` | **스켈레톤 없이 영상→3D 모션 직접 캡처(`from_video`) + 신뢰도 가중 `views2d` 소프트 앵커(폐색 보강) + 3면 Visual Hull IK 시드(`use_hull`) + 증분 래스터(5× 가속) + 8부위 ROI + 512px 피라미드 + 그림자 억제(`shadow_suppress`) + 자동 발 락(`auto_foot_lock`)** | `from_video`, `source_clip`(선택), `init_clip`, `video_range`, `views2d`, `keypoint_weight`, `keypoint_confidence_min`, `use_hull`, `hull_res`, `auto_limits`, `bg_mode` (`bilinear`), `shadow_suppress`, `shadow_chroma`, `root_first`, `pyramid`, `part_weights`, `part_bones`, `fit_ik`, `warm_start`, `robust_panels`, `fit_tail`, `auto_foot_lock`, `smooth_sigma`, `keep_static_bones` |

### C. 영상 제작 · 고화질 CPU 렌더 · 범용 VFX · 컷신 편집 · 시각 검수 (8개)
| `op` | 역할 | 핵심 옵션 |
|---|---|---|
| `start` | AI 영상 생성기(I2V)용 정사영 3면(`side`/`q45`/`front`) 이미지 + `cameras.json` 생성 | `cameras`, `width`, `size`, `appearance`, `look_preset`, `lighting`, `quality`, `ssr`, `ssgi`, `ao_strength`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, `contact_shadows` |
| `shot` | 원근/**정사영(`ortho`)** + **시네마틱 카메라 리그(`shot_size`/`screen_offset`/`orbit_arc`/`dolly_zoom`/`handheld_drift`)** + **`framing_qa`** + 멀티 액터 **`beats`** + **120Hz 2차 물리(`spring_chains`/`cloth_sway`/`wind`)** + **연속 시간 왜곡(`time_scale_keys` + `hitstops`)** + **선택적 무의존성 OpenGL GPU 가속(`renderer: "cpu"\|"gpu"\|"auto"`)** + **비실사(NPR) 외곽선/먹선(`outline`)·셀/수묵 톤(`cel_ramp`/`ink_wash`)·림/SSS(`rim_light`/`sss_wrap`)·공기원근(`aerial_fog`)·빛내림(`god_rays`)** + **로컬 HDR 광원(`point_lights`/`spot_lights`, 그림자·산란·튜브 라이트)** + **12종 절차적 재질 & 프리셋(`material_overrides`)** + **SSR·SSGI·절차적 하늘·지수 안개·AgX/ACES** + **`look_preset`** + **범용 VFX(`vfx_trails`/`vfx_particles`/`ghost_trail`/`impact_frames` + 이벤트 `trigger`)** + **시각 가독성 센서(`visual_readability`)** + **자막** + **6종 AOV** + **Unity 트랙 추출** | `renderer` (`"cpu"`/`"gpu"`/`"auto"`), `look_preset`, `actors` 또는 최상위(`beats`, `spring_chains`, `cloth_sway`, `wind`), `time_scale_keys`, `hitstops`, `outline`, `aerial_fog`, `god_rays`, `cel_ramp`, `ink_wash`, `rim_light`, `sss_wrap`, `camera`/`camera_keys` (`shot_size`, `screen_offset`, `orbit_arc`, `dolly_zoom`, `handheld_drift`, `orbit`, `projection`, `ortho_scale`, `yaw_deg`, `pitch_deg`, `distance`, `curve: "step"`), `handheld_drift`, `framing_qa`, `weapon_tips`, `line_of_action`, `follow_actor`, `follow_bone`, `follow_damping_s`, `shake`, `point_lights`, `spot_lights` (`cast_shadows`, `shadow_size`, `scatter`, `axis`, `length`), `light_keys`, `material_overrides` (`preset`, `shader`, `wear`, `wetness`, `dado_height`, `secondary_color`, `cel_ramp`, `ink_wash`, `rim_light`, `sss_wrap`), `vfx_trails`, `vfx_particles` (`smoke`/`ink_puff`, `soft_depth`, `alpha_erosion`, `trigger`), `ghost_trail`, `impact_frames`, `chapters`, `camera_out`, `light_track_out`, `track_space` (`gltf`/`unity`), `passes`, `format` (`mp4`/`png_seq`), `quality`, `shadows`, `contact_shadows`, `ssao`, `ao_strength`, `ssr`, `ssgi`, `ssaa`, `tonemap_mode` (`aces`/`agx`), `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, `floor`, `floor_y`, `background` (`horizon`, `clouds`, `stars`), `bloom`, `dof` (`focus_actor`/`focus_bone`), `fog` (`density`), `audio`, `audio_offset_s`, `codec` (`h264`, `h264_nvenc`, `h264_mf`, `h264_videotoolbox`, `libx264`, `mpeg4`) |
| `edit` | **멀티샷 컷신 편집기**: 여러 MP4 샷을 `xfade` 전환 효과로 연결 + 다중 BGM/SFX 오디오 트랙 믹싱 | `clips` (`video`, `trim`, `fade_in_s`, `fade_out_s`, `transition: {type, duration_s}`), `audio_tracks` (`audio`, `start_s`, `trim`, `volume`, `fade_in_s`, `fade_out_s`, `loop`), `width`, `height`, `fps`, `codec` |
| `compare` | 다중 클립/원본 영상 비교 MP4 + **3D 직접 재투영 오버레이** + **실루엣 차분 히트맵(초록=일치/빨강=부족/파랑=돌출)** | `clips` (`overlay: {video, cameras, panel, alpha, skeleton, diff_silhouette, bg_color, bg_mode, bg_threshold, shadow_suppress, shadow_chroma}`), `appearance`, `look_preset`, `lighting`, `quality`, `ssr`, `ssgi`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `chromatic_aberration`, `sharpen`, `contact_shadows`, `codec` |
| `sheet` | 6fps + 구간별 키포즈 접촉 시트 PNG | `view`, `phases`, `columns`, `appearance`, `look_preset`, `quality`, `ssr`, `ssgi`, `tonemap_mode`, `color_balance`, `vignette`, `grain`, `contact_shadows` |
| `motion-sheet` | **온디맨드 경량 CPU 2×2 다각도 모션 궤적 시트 PNG** (`[FRONT \| RIGHT / TOP \| ISO]`, 속도 그라데이션·틱 도트·어니언 스키닝 잔상·`Y=0` 그리드·CoM 투영·빨간 경고 마커) | `model`, `clip`, `output`, `size` (`400..=1024`, 기본 `800`), `fps`, `start_frame`, `end_frame`, `bones`, `onion_frames`, `tick_step`, `floor_y`, `front` |
| `trails` | 장노출 궤적 + **부위별 정확도(`parts`)·미분기하(`arc_metrics`: 곡률/킹크/PCA 평면성/간격비)·물리 역학(`dynamics`)·`suggested_patches`·오차 히트맵/HUD** | `markers`, `groups`, `bone_groups`, `mass_preset`, `density_overrides`, `hitstops`, `impact_frames`, `impact_margin_frames`, `tracks`, `views2d`, `cameras`, `source_frames`, `color_mode` (`time`/`error`), `time_ticks`, `hud`, `timeline` |
| `reference` | 원본 영상 대표 프레임 추출 및 PTS 기록 | `video`, `frames`, `columns`, `size` |
| `overlay` | 2D 관절 검출 상태 오버레이 시트 PNG | `video`, `views2d`, `edges`, `source_size`, `frames`, `columns`, `size`, `detection_pass`, `min_confidence` |

### D. 조회 · 정량 QA · 파이프라인 · 비동기 잡 제어 (10개)
| `op` | 역할 | 핵심 옵션 |
|---|---|---|
| `inspect` | 노드·본·클립·메시·**본 로컬 축 힌트(`twist`/`flexion`, `limb_axes`)** · **BVH 격자/UV 건전성(`mesh_health`)** 조회 (**AI는 항상 `compact: true` 권장 — 이상 시에만 `mesh_health_warnings` 노출**) | `model`, `compact` |
| `framing-qa` | **무렌더 초고속(<5ms) 시네마틱 구도/공간 진단**: 화면 점유율·헤드룸·무기 끝/신체 이탈(`out_of_frame_spans`)·근평면 메시 관통(`mesh_penetration_spans`)·**180도 시선축 역전(`line_of_action_violations`)** & `suggested_patches` 반환(No Silent Override) | `camera`/`camera_keys`/`cuts`, `weapon_tips`, `line_of_action`, `near_clearance`, `framing_margin`, `camera_out`, `track_space` |
| `sample` | 지정 프레임·본의 3D 월드 좌표 추출 | `clip`, `bones`, `frames`, `fps` |
| `score` | 물리 QA + **장노출 기하(`arc_metrics`) + 역학 진단(`dynamics`: 저크·CoM 지지/대시 기울기·운동 사슬 시차·모멘텀/잔심 힌트)** + 8부위 실루엣 + **`suggested_patches`** | `config`, `thresholds`, `markers`, `mass_preset`, `density_overrides`, `hitstops`, `impact_frames`, `impact_margin_frames`, `tracks`, `views2d`, `cameras`, `video`, `source_frames`, `silhouette_size`, `bg_mode`, `shadow_suppress` |
| `diff` | 기준 클립 대비 최대 15개 클립의 본 회전·마커 궤적·타이밍 차이 비교 | `clips`, `markers`, `fps`, `meters_per_unit` |
| `undo` | **Zero-Mesh-Copy 트랜잭션 롤백**: 메쉬/텍스처 복제 없이 본 Rest·애니메이션 채널 델타 스냅샷(`checkpoint_id`/`steps`)으로 즉시 복원 + `NaN`/비단위 쿼터니언/계층 손상 시 자동 롤백 | `model`, `steps`, `checkpoint_id`, `output`, `in_place` |
| `batch` | **DAG 병렬** 다단계 파이프라인 + `@step_id` 참조 + 스텝별 `"async": true` · `"only_if_pass": "@qa"` + SHA-256 캐시 | `root_dir`, `max_parallel` (`1..=256`), `actions` (`name`, `version`, `steps`) |
| `job-status` | 비동기 잡 상태·경과 시간·렌더 완료 프레임 조회 | `job_id` |
| `job-wait` | 하나 또는 다수 비동기 잡 무폴링 대기 (`any: true` 시 첫 완료 즉시 리턴, `completed_ids`·`all_done` 반환) | `job_id`, `job_ids`, `any`, `timeout_ms` |
| `job-cancel` | 비동기 잡 즉시 취소 (`ffmpeg` 자식 프로세스 및 임시 출력 정리) | `job_id` |
| `job-list` | 데몬의 비동기 잡 목록 조회 (최대 `1,024..=4,096`건 보관) | `status` |

---

## 3. 실전 워크플로우 레시피 (복사 후 경로만 교체)

### 레시피 1 — Forma 무기/파츠 생성 → 캐릭터 조립 → 모션 적용 → 고화질 컷 (`batch` 1턴)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "hero_sword_cut",
    "version": "v1",
    "steps": [
      {
        "id": "sword",
        "op": "forma",
        "args": ["eval", "--strict", "-"],
        "stdin": "blade = box(0.04, 0.015, 0.85) | align_z0(0.15) | bevel(sharp, 0.004)\nguard = box(0.16, 0.03, 0.025) | align_z0(0.13)\nhilt = cyl(0.016, 0.14) | align_z0(0)\nweapon = blade | add(guard) | add(hilt) | mat(\"steel\", color=(0.8,0.82,0.88), metallic=0.9, roughness=0.25)"
      },
      {
        "id": "armed",
        "op": "assemble",
        "model": "hero.glb",
        "hide_meshes": ["OldSword"],
        "attach": [
          { "model": "@sword", "parent_bone": "hand.R", "offset": [0, 0.04, 0], "rot_deg": [90, 0, 0], "mode": "rigid" }
        ]
      },
      {
        "id": "final_shot",
        "op": "shot",
        "model": "@armed",
        "clip": "Attack",
        "quality": "high",
        "lighting": "dramatic",
        "floor": true,
        "width": 1280,
        "height": 720,
        "passes": ["rgb", "depth", "normal", "mask"],
        "bloom": { "threshold": 0.85, "intensity": 0.3 }
      }
    ]
  }]
}
```
> 의상·갑옷처럼 캐릭터와 함께 휘어야 하는 파츠는 `attach[].mode`를 `"weight_transfer"`로 바꾸고 필요 시 `"source_mesh": "BodyMesh"`를 지정한다.

### 레시피 2 — AI 3D 하이폴 메시 → 리토폴로지 → 3종 맵 베이크(GLB 임베드)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "monster_opt",
    "version": "v1",
    "steps": [
      {
        "id": "low",
        "op": "retopo",
        "model": "raw_highpoly.glb",
        "mode": "skin_aware",
        "target_faces": 12000,
        "joint_protect": 4.0,
        "smooth_iters": 1,
        "preserve_skin": true
      },
      {
        "id": "baked",
        "op": "bake-maps",
        "high": "raw_highpoly.glb",
        "low": "@low",
        "maps": ["base_color", "normal", "ao"],
        "size": 1024,
        "pad_px": 4
      }
    ]
  }]
}
```
> 비다양체/멀티쉘/UV 없는 지저분한 AI 메시라면 `retopo`의 `mode`를 `"voxel"`로 바꾸면 내장 Forma로 워터타이트 리메시 + 자동 LSCM UV 언랩 + 스킨 웨이트 이식까지 한 번에 처리된다. `skin_aware`에서는 `align_joint_loops`(관절 굽힘 변형 루프 보존), `crease_angle_deg`(하드서피스 예리한 모서리·노멀 분리 보존), `purify_slivers`/`edge_flip_iters`(UV 심·Crease 보호 Delaunay Edge-Flip + 체적 보존 Taubin λ/μ 스무딩)를 조합해 `purify_stats`와 `mesh_health_before`/`mesh_health`로 개선 수치를 바로 확인할 수 있다.

### 레시피 3 — 4족 / 휴머노이드 멀티뷰 모션 추출 + 자가 치유 리타겟 + 충실도 검증
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "quad_pounce",
    "version": "v1",
    "steps": [
      { "id": "tri", "op": "triangulate", "cameras": "cams.json", "views": { "side": "side.json", "q45": "q45.json", "front": "front.json" } },
      { "id": "contacts", "op": "contact-detect", "tracks": "@tri" },
      {
        "id": "bake",
        "op": "retarget",
        "model": "beast.glb",
        "tracks": "@contacts",
        "clip": "Pounce",
        "fps": 30,
        "timing": { "tell_s": 0.15, "hit_s": 0.40, "recovery_s": 0.35 },
        "clamp_limits": true,
        "resolve_apparel": true,
        "twist_bones": true
      },
      {
        "id": "qa",
        "op": "score",
        "model": "@bake",
        "clip": "Pounce",
        "tracks": "@tri",
        "views2d": { "side": "side.json", "q45": "q45.json", "front": "front.json" },
        "cameras": "cams.json",
        "source_frames": "@bake.result.source_frames"
      },
      {
        "id": "trail_diag",
        "op": "trails",
        "model": "@bake",
        "clip": "Pounce",
        "view": "side",
        "size": 512,
        "skeleton": true,
        "tracks": "@tri",
        "views2d": { "side": "side.json", "q45": "q45.json", "front": "front.json" },
        "cameras": "cams.json",
        "source_frames": "@bake.result.source_frames",
        "color_mode": "error",
        "time_ticks": true,
        "hud": true,
        "timeline": true
      }
    ]
  }]
}
```
- `qa.result.suggested_patches`와 `trail_diag.result.parts[part].worst_windows`를 확인해 문제가 있는 부위·구간만 레시피 4로 수술한다.

### 레시피 4 — `clip-edit` 정밀 수정 · 무비디오 키포즈 합성 · 호흡/시선 · 물리 베이크
```json
{
  "op": "clip-edit",
  "model": "hero.glb",
  "clip": "Slash",
  "output": "slash_baked.glb",
  "frames": 31,
  "keyposes": [
    { "frame": 0, "curve": "anticipation", "torso_tilt_deg": [-6, 15, 0], "ik": [{ "chain": "arm.R", "offset": [-0.15, 0.05, -0.25], "tip_offset": [0, 0.85, 0] }] },
    { "frame": 14, "curve": "overshoot", "root_offset": [0, 0, 0.25], "torso_tilt_deg": [14, -22, 0], "ik": [{ "chain": "arm.R", "target": [0.05, 1.15, 1.1], "tip_offset": [0, 0.85, 0] }] },
    { "frame": 30, "curve": "settle", "torso_tilt_deg": [4, -5, 0] }
  ],
  "breathing": { "chest_deg": 2.0, "loop_safe": true },
  "idle_sway": { "pelvis_shift_m": 0.014, "loop_safe": true },
  "look_at": { "target": [0.0, 1.5, 2.5], "lag_s": 0.14, "neck_share": 0.4 },
  "bake_physics": { "spring_chains": [{ "Bones": ["cape_01", "cape_02"], "Hz": 2.4, "Zeta": 0.25 }], "wind": [0, 0, -1.2], "warmup_s": 0.2 },
  "compress_tol_deg": 0.2
}
```
- **편집 적용 순서**: `source_clip`/`keyposes` → `layer` → `deltas` → `hand_poses` → `breathing`/`idle_sway`/`look_at` → `mirror` → `loop_blend_frames` → `bake_physics` → `morph_keys` → `compress_tol_deg`.
- **무비디오/모션 최소 레시피 팁**:
  - 기존 클립 위에 호흡/시선/2차 물리만 추가하려면 `"source_clip": "Walk"`만 유지하고 `keyposes` 없이 `breathing`/`look_at`/`bake_physics`만 선언한다.
  - `shot` 연속 시간 왜곡(Speed-Ramp): `"time_scale_keys": [{"t":0,"scale":1.0,"curve":"ease_out"},{"t":0.35,"scale":0.15,"curve":"ease_in_out"},{"t":0.85,"scale":1.25,"curve":"linear"}]`를 주면 캐릭터 모션·120Hz 물리·VFX·카메라가 단일 적분 시간축 위에서 동기화된다.
- **양손 무기 고정**: `retarget`의 `ik_targets`에 `[{"bones":["upper_arm.L","forearm.L","hand.L"],"target_bone":"hand.R","target_offset":[0,0.22,0]}]` 추가.

### 레시피 5 — AI 영상 생성기(WAN / VACE / Flow / Kling)용 6종 AOV + 카메라 워크 + 오디오
```json
{
  "op": "shot",
  "actors": [
    { "model": "hero.glb", "clip": "Slash", "offset": [0, 0, 0] },
    { "model": "env_stage.glb", "offset": [0, 0, 0] }
  ],
  "output": "cut01.mp4",
  "width": 1280,
  "height": 720,
  "fps": 30,
  "quality": "balanced",
  "lighting": "studio",
  "floor": true,
  "background": { "top": [22, 28, 42], "bottom": [58, 52, 48] },
  "camera_keys": [
    { "frame": 0, "pos": [2.2, 1.4, 3.0], "target": [0, 1.0, 0], "fov_deg": 38, "curve": "ease_in_out" },
    { "frame": 29, "pos": [1.0, 1.2, 2.0], "target": [0, 1.0, 0], "fov_deg": 32 }
  ],
  "shake": { "frame": 12, "duration_f": 5, "amplitude": 0.04 },
  "passes": ["rgb", "alpha", "depth", "normal", "mask", "pose2d"],
  "audio": "slash_sfx.wav",
  "codec": "h264"
}
```
- 단일 프레임 PNG는 `"frame": 12`, `"output": "keyframe.png"`로 지정한다. PNG 시퀀스는 `"format": "png_seq"`(`output`은 폴더 경로).

### 레시피 6 — 원본 영상 위 3D 직접 재투영 오버레이 비교 (`compare`)
```json
{
  "op": "compare",
  "model": "baked.glb",
  "clips": [
    {
      "clip": "Pounce",
      "label": "OVERLAY",
      "overlay": { "video": "source.mp4", "cameras": "cams.json", "panel": "side", "alpha": 0.55, "skeleton": true }
    },
    { "clip": "Pounce", "label": "3D" }
  ],
  "appearance": "material",
  "lighting": "studio",
  "codec": "h264",
  "size": 384,
  "output": "overlay_review.mp4"
}
```

### 레시피 7 — 비동기 비디오 큐 + QA 통과 조건부 실행 (즉시 리턴)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "skill_async",
    "version": "v1",
    "steps": [
      { "id": "bake", "op": "retarget", "model": "hero.glb", "tracks": "tracks.json", "clip": "Slash", "keep_static_bones": true },
      { "id": "qa", "op": "score", "model": "@bake", "clip": "Slash" },
      { "id": "video", "op": "compare", "model": "@bake", "clips": ["Slash"], "codec": "h264", "only_if_pass": "@qa", "async": true }
    ]
  }]
}
```
- 배치는 `bake`+`qa` 완료 직후 즉시 리턴하고, `video`의 `job_id`를 반환한다. 다수 잡을 동시에 냈다면 `{"op":"job-wait","job_ids":["...","..."],"any":true}`로 먼저 끝나는 잡부터 무폴링 수신한다.

### 레시피 8 — BGM 비트 검출 → 조명 큐 + Unity 카메라/조명 트랙 사전 계산 (무렌더)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "pv_sync",
    "version": "v1",
    "steps": [
      { "id": "beats", "op": "beat-detect", "audio": "bgm.mp3", "fps": 30 },
      {
        "id": "tracks",
        "op": "shot",
        "model": "hero.glb",
        "clip": "Slash",
        "fps": 30,
        "passes": [],
        "track_space": "unity",
        "camera_out": "cam_unity.json",
        "light_track_out": "light_unity.json",
        "camera_keys": [
          { "frame": 0, "pos": [2.2, 1.4, 3.0], "target": [0, 1.0, 0], "fov_deg": 38 },
          { "frame": 29, "pos": [1.0, 1.2, 2.0], "target": [0, 1.0, 0], "fov_deg": 30 }
        ],
        "light_keys": [
          { "frame": 0, "key_color": [0.9, 0.92, 1.0], "key_intensity": 0.9, "exposure": 0.95 },
          { "frame": 12, "key_color": [1.6, 0.85, 0.55], "key_intensity": 2.2, "exposure": 1.35 },
          { "frame": 20, "key_color": [0.9, 0.92, 1.0], "key_intensity": 1.0, "exposure": 1.0 }
        ]
      }
    ]
  }]
}
```

### 레시피 9 — H3 멀티뷰 카메라 자동 보정(`f0`) → 512px 피라미드/루트 우선/꼬리 사슬 실루엣 피팅 → 정밀 QA & 차분 오버레이
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "h3_quad_sil_fit",
    "version": "v1",
    "steps": [
      {
        "id": "cal",
        "op": "calibrate-camera",
        "model": "baked.glb",
        "video": "h3_multiview.mp4",
        "cameras": "cams.json",
        "clip": "Idle",
        "frame": 0,
        "video_frame": 0,
        "pyramid": [96, 256]
      },
      {
        "id": "fit",
        "op": "silhouette-fit",
        "model": "baked.glb",
        "source_clip": "Skill",
        "video": "h3_multiview.mp4",
        "cameras": "@cal.cameras",
        "views2d": { "side": "side.json", "q45": "q45.json", "front": "front.json" },
        "keypoint_weight": 0.15,
        "clip": "SkillFit",
        "root_first": true,
        "pyramid": [96, 256, 512],
        "part_weights": { "head": 1.4, "front_left": 1.4, "front_right": 1.4, "back_left": 1.3, "back_right": 1.3, "tail": 1.5 },
        "fit_ik": true,
        "warm_start": true,
        "robust_panels": true,
        "fit_tail": true,
        "auto_align_frames": true,
        "preserve_feet": true,
        "keep_static_bones": true
      },
      {
        "id": "qa",
        "op": "score",
        "model": "@fit",
        "clip": "SkillFit",
        "video": "h3_multiview.mp4",
        "cameras": "@cal.cameras",
        "silhouette_size": 256,
        "source_frames": "@fit.result.matched_source_frames"
      },
      {
        "id": "diff_vid",
        "op": "compare",
        "model": "@fit",
        "clips": [
          {
            "clip": "SkillFit",
            "label": "SIL_DIFF",
            "overlay": { "video": "h3_multiview.mp4", "cameras": "@cal.cameras", "panel": "side", "diff_silhouette": true, "source_frames": "@fit.result.matched_source_frames" }
          }
        ],
        "codec": "h264",
        "size": 384,
        "async": true
      }
    ]
  }]
}
```

### 레시피 10 — 스켈레톤(2D 포즈 검출기) 없이 H3 멀티뷰 영상만으로 3D 모션 직접 캡처 (`from_video`)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "skeleton_free_capture",
    "version": "v1",
    "steps": [
      {
        "id": "cal",
        "op": "calibrate-camera",
        "model": "actor.glb",
        "video": "h3_multiview.mp4",
        "cameras": "cams.json",
        "bg_mode": "bilinear",
        "shadow_suppress": true
      },
      {
        "id": "mocap",
        "op": "silhouette-fit",
        "model": "actor.glb",
        "from_video": true,
        "video": "h3_multiview.mp4",
        "cameras": "@cal.cameras",
        "clip": "CapturedSkill",
        "use_hull": true,
        "auto_limits": true,
        "bg_mode": "bilinear",
        "shadow_suppress": true,
        "pyramid": [96, 256],
        "auto_foot_lock": true,
        "smooth_sigma": 0.8,
        "keep_static_bones": true
      },
      {
        "id": "qa",
        "op": "score",
        "model": "@mocap",
        "clip": "CapturedSkill",
        "video": "h3_multiview.mp4",
        "cameras": "@cal.cameras",
        "bg_mode": "bilinear",
        "shadow_suppress": true
      }
    ]
  }]
}
```

### 레시피 11 — 비트 타임라인 + 120Hz 2차 물리 + 인게임 정사영 팔로우 + 챕터 자막 (`shot`)
> 캐릭터에 맞게 클립·본·재질 이름을 바꾼다. 의상(`cloth_sway`)의 기본 기준 본은 `hips`, `forearm.L`, `hand.L`, `forearm.R`, `hand.R`이며 각각 재지정할 수 있다. `codec: "h264"`는 `libx264 → h264_mf → h264_videotoolbox → mpeg4` 순으로 자동 선택된다.

```json
{
  "op": "shot",
  "output": "march.mp4",
  "width": 960,
  "height": 540,
  "fps": 30,
  "actors": [{
    "model": "hero.glb",
    "beats": [
      { "t0": 0, "t1": 2, "clip": "Run", "loop": true, "to": [2, 0, 0, 45] },
      { "t0": 2, "t1": 3, "clip": "Idle", "crossfade_s": 0.15 }
    ],
    "spring_chains": [{ "Bones": ["scabbard_pivot"], "Hz": 2.6, "MaxBendDeg": 25 }],
    "cloth_sway": { "material": "Cloak" },
    "wind": [0.6, 0, 0]
  }],
  "camera": { "projection": "ortho", "ortho_scale": 3, "target": [0, 1, 0], "yaw_deg": 45, "pitch_deg": 30, "distance": 5 },
  "follow_actor": { "actor": 0, "axes": [true, false, true], "damping_s": 0.15 },
  "chapters": [{ "t0": 0.1, "t1": 1.8, "text": "제1장", "subtitle": "Chapter 1" }]
}
```

### 레시피 12 — 액션 이펙트(VFX·히트스톱) + 멀티샷 컷신 (`edit`)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "slash_cutscene",
    "version": "v1",
    "steps": [
      {
        "id": "s1",
        "op": "shot",
        "model": "hero.glb",
        "clip": "Slash",
        "width": 960,
        "height": 540,
        "fps": 30,
        "end_frame": 29,
        "quality": "balanced",
        "tonemap_mode": "agx",
        "bloom": { "threshold": 1, "intensity": 0.5 },
        "hitstops": [{ "t": 0.4, "duration_s": 0.09 }],
        "vfx_trails": [{ "bone": "hand.R", "tip_offset": [0, 0.9, 0], "t0": 0.2, "t1": 0.55 }],
        "vfx_particles": [
          { "kind": "sparks", "attach": { "bone": "hand.R" }, "t0": 0.4, "count": 30, "seed": 7 },
          { "kind": "dust", "pos": [0, 0.05, 0], "t0": 0.4 },
          { "kind": "ring", "pos": [0, 0.05, 0], "normal": [0, 1, 0], "t0": 0.4 }
        ],
        "dof": { "focus_actor": 0, "focus_bone": "hand.R", "aperture": 2 }
      },
      {
        "id": "s2",
        "op": "shot",
        "model": "hero.glb",
        "clip": "Idle",
        "width": 960,
        "height": 540,
        "fps": 30,
        "end_frame": 29,
        "camera_keys": [
          { "frame": 0, "pos": [2, 1, 3], "target": [0, 1, 0], "curve": "step" },
          { "frame": 12, "pos": [-1, 1.2, 2], "target": [0, 1, 0] }
        ]
      },
      {
        "id": "cut",
        "op": "edit",
        "clips": [
          { "video": "@s1" },
          { "video": "@s2", "transition": { "type": "fadeblack", "duration_s": 0.2 } }
        ],
        "audio_tracks": [
          { "audio": "bgm.wav", "loop": true, "volume": 0.3 },
          { "audio": "hit.wav", "start_s": 0.4 }
        ]
      }
    ]
  }]
}
```

### 레시피 13 — 범용 VFX 응용 (번개 `bolt` · 회전 데칼 `decal` · 윤곽/노이즈/커스텀 PNG 텍스처)
```json
{
  "op": "shot",
  "model": "hero.glb",
  "clip": "Slash",
  "output": "vfx_fx_test.mp4",
  "width": 960,
  "height": 540,
  "fps": 30,
  "end_frame": 29,
  "quality": "balanced",
  "tonemap_mode": "agx",
  "bloom": { "threshold": 1.0, "intensity": 0.5 },
  "vfx_trails": [
    { "bone": "hand.R", "tip_offset": [0, 0.9, 0], "noise": 0.75, "edge_color": [0.02, 0.02, 0.03], "color": [0.3, 0.7, 1.0], "intensity": 4.0 }
  ],
  "vfx_particles": [
    { "kind": "bolt", "attach": { "bone": "hand.R" }, "target": [0, 0.1, 1.5], "jitter": 0.22, "branches": 3, "flicker_hz": 24, "seed": 17 },
    { "kind": "decal", "pos": [0, 0, 1.5], "texture": "fx/circle.png", "noise": 0, "size": [0.1, 0.8], "life_s": 1.0, "rotation_deg": 15, "spin_deg_s": 90, "blend": "add" }
  ]
}
```
> 푸른 가산 코어 + 어두운 `edge_color` + 높은 `noise` 조합으로 어둠 번개(다크 라이트닝)를, 주황 코어 + 붉은 `edge_color` 조합으로 불꽃 꼬리를, `jitter`/`branches`/`flicker_hz`를 모두 `0`으로 두면 직선 레이저를, `decal` + `noise: 0` + PNG `texture`로 회전 마법진을 만든다.

---

## 4. 핵심 파라미터 치트시트

### 4.1 CPU / GPU 렌더 · 로컬 HDR 조명 · 필름 색보정 · 탄력적 병렬 래스터
- **GPU 렌더 가속 (`--renderer cpu|gpu|auto`, `FORMFRAME_RENDERER`, `shot.renderer`)**:
  - 기본 `"cpu"`는 GPU VRAM `0B`·비트 결정론을 유지하며, `"gpu"`/`"auto"`는 외부 크레이트 없는 OpenGL 4.3/3.3+ (`WGL` / `EGL`, 3-PBO 비동기 `glGetBufferSubData` 리드백 + 하드웨어 H.264 `h264_nvenc`→`h264_mf`→`h264_videotoolbox`)로 가속한다(macOS/노GPU 환경 자동 CPU 폴백). RTX 4070(`540×960` × 120프레임) 기준 단독 `8.941s → 1.619s`(5.52×), 상주 데몬 `high` 컷 `1.981s → 0.608s`(3.26×) / `SSR+SSGI` 컷 `2.469s → 0.619s`(3.99×), RAM 4.8~6.1배 절감, RGB MAE `0.17/255` 달성.
- **`quality` & `look_preset` (`shot`, `start`, `compare`, `sheet`)**:
  - `"fast"`: SSAA 1×, 그림자/SSAO 꺼짐 (가장 빠름, 기본 검수용).
  - `"balanced"`: 카메라 영역 맞춤 512² 방향광 그림자 + Poisson PCF, 선형 HDR PBR, 환경 반사, ACES/AgX 톤매핑, 블룸 지원.
  - `"high"`: 2×2 SSAA, 1024² 방향광 그림자, SSAO, 화면 공간 `contact_shadows`, 다중 해상도 HDR 블룸.
  - **`look_preset`**: `studio_pbr`, `cinematic_agx`, `night_interior`, `daylight_exterior`, `clay_turntable`, `preview_fast` 중 선택하면 품질/조명/SSAO/SSR/SSGI/톤매핑/블룸/비네팅/그레인 기본값을 자동 확장하며(렌더 오버헤드 0%), 명시한 필드로 언제든 덮어쓸 수 있다.
- **실내 LED · 로컬 광원 · 반사 · 간접광 · 하늘/안개**: `material_overrides[].emissive`로 발광체 밝기를 지정하고 `point_lights`/`spot_lights`로 주변 물체를 비춘다(이동 광원은 `attach_actor`/`attach_bone`/`offset` 부착, `cast_shadows`/`shadow_size`로 큐브맵·원근 그림자, `scatter`로 볼류메트릭 대기 산란, `axis`/`length`로 선형 튜브 라이트 지원). `light_keys`는 ID 또는 배열 인덱스로 보간하며 `light_track_out`에 월드 좌표를 출력한다. `ssr`(0~1), `ssgi`(0~2), `ao_strength`(0~3)로 반사·1차 간접광·차폐 강도를 조절하고, `background` 객체에 `horizon`/`horizon_y`/`clouds`/`stars`/`seed`로 절차적 하늘을, `fog.density`(0~8)로 지수 안개를 적용할 수 있다.
- **12종 절차적 재질 & 색보정**: `material_overrides[].match`는 재질·노드·메시 이름을 대소문자 무시 부분문자열/`*`/`?`로 매칭한다. UV 없는 면에도 월드 좌표 기반으로 `standard`/`wood_plank`/`plaster`/`fabric`/`glass`/`mirror`/`concrete`/`wet_concrete`/`weathered_wall`/`brushed_metal`/`painted_metal`/`building_facade`(`wear`/`wetness`/`dado_height`/`secondary_color`)를 적용할 수 있으며, 12종 단축 `preset`(`concrete_dry`, `concrete_wet`, `weathered_plaster`, `plaster_clean`, `brushed_steel`, `painted_steel`, `warm_wood`, `dark_wood`, `clear_glass`, `frosted_glass`, `mirror`, `matte_fabric`)을 지원한다. `tonemap_mode: "agx"`/`"aces"`, `color_balance`(`lift`/`gamma`/`gain`, 중립 `[1,1,1]`), `vignette`, `grain`, `chromatic_aberration`(0~5), `sharpen`(0~1)은 RGB 패스에 적용된다. HDR 발광만 퍼뜨리려면 `bloom.threshold > 1.0`.
- **리소스 · 캐시 제어**: 기본 CPU 상한 `80%`(`--cpu-pct 100`으로 해제)로 데스크톱 응답성을 유지하고, `FORMFRAME_CACHE_TTL_S`(기본 300초) 동안 미사용된 상주 모델 캐시를 자동 해제해 워킹셋 RAM을 반환한다.
- **`lighting` / `shading` / 단면**: `lighting`=`"legacy"`|`"studio"`|`"dramatic"`|`"toon"`, `shading`=`"flat"`|`"smooth"`|`"toon"`. glTF에서 `doubleSided` 생략 시 단면이므로 실내 벽·외곽선 메시의 감김 방향은 `passes: ["rgb","mask"]`로 확인한다.
- **카메라 & 심도 · 시네마틱 카메라 리그 & `framing-qa`**: `camera_keys[].curve: "step"`으로 컷 전환(하드 컷). `dof`에 `focus_actor`·`focus_bone`을 주면 해당 본의 카메라 거리에 매 프레임 자동 초점. 원시 좌표(`[x,y,z]`) 외에도 `shot_size`(`extreme_closeup`/`closeup`/`medium`/`full`/`wide`/`low_angle_hero`/`over_shoulder`), 삼분할 `screen_offset: [x,y]`, 일정 거리 구면 `orbit_arc`(및 키 `orbit: true`), 피사체 화면 크기 고정 `dolly_zoom`, 결정론적 저주파 Perlin 노이즈 `handheld_drift`를 지원하며, 모두 `camera_out`(`track_space: "gltf"|"unity"`)으로 베이크된다. 렌더링 전 `op: "framing-qa"`(또는 `shot`의 `passes: [], framing_qa: true`)로 본/무기 끝 투영 점유율·헤드룸·`out_of_frame_spans`·`mesh_penetration_spans`·`line_of_action_violations`와 `suggested_patches`를 5ms 이내에 진단한다(No Silent Framing Override).

### 4.2 범용 게임 VFX (`vfx_trails` · `vfx_particles` · `ghost_trail` · `impact_frames` · `trigger`) & 시각 QA · 컷신 `edit`
| VFX 종류 | 핵심 파라미터 | 동작 요약 |
|---|---|---|
| `vfx_trails[]` | `bone`, `tip_offset`, `t0`, `t1`, `trail_s`, `color`, `intensity`, `noise`, `edge_color`, `texture`, `blend`, `trigger` | 본/무기 끝 궤적 리본. `trail_s`=잔상 시간. `noise`(0~1)는 진행 방향 결·갈라짐, `texture`는 남아 있는 궤적 전체에 1장 펼침. `trigger` 지정 시 이벤트 구간에만 활성. |
| `sparks` / `dust` / `embers` / `rain` | `pos` 또는 `attach` 또는 `trigger`, `t0`, `count`, `size: [start, end]`, `gravity`, `life_s`, `seed`, `color: [[r0,g0,b0],[r1,g1,b1]]`, `intensity`, `noise`, `edge_color`, `texture` | 빌보드 파티클. `size`는 시작·끝 반지름(m), `gravity`는 Y축 가속도(m/s²), `color`는 시작·끝 RGB 2원소 배열. |
| `smoke` / `ink_puff` | `alpha_erosion`(0~1), `soft_depth`(0~10m), `ink_edge`(먹물 테두리 농축), `noise`, `pos`/`attach`/`trigger` | 절차적 노이즈 알파 침식(Alpha-erosion) + 깊이 버퍼 소프트 페이드(Soft-particle depth fade)로 바닥/캐릭터 경계선 칼자국을 없앤 볼류메트릭 연기·먹물 확산 빌보드. |
| `ghost_trail[]` | `actor`, `step_frames`, `count`, `tint`, `end_tint`, `opacity`, `fade_power`, `rim_boost`, `blend`, `t0`/`t1`/`trigger` | 고속 대시·쾌검 시 스키닝 액터 메시의 과거 포즈를 `step_frames` 간격으로 `count`겹 남기는 프레넬 감쇠 애프터이미지 잔상. |
| `impact_frames[]` | `kind`: `"impact_flash"` (`mode`: `invert`/`bw_silhouette`/`flash`, `contrast`, `tint`) 또는 `"shockwave_warp"` (`center`/`pos`/`attach`, `radius_start`, `radius_end`, `ring_width`, `ca`), `duration_frames`, `t0`/`trigger` | 타격 정점 1~N프레임 동안 고대비 흑백/실루엣 플래시 또는 타격점 중심 방사형 화면 굴절·색수차 충격파 적용. |
| `ring` | `pos`/`attach`/`trigger`, `normal`, `t0`, `size`, `life_s`, `color`, `intensity`, `noise`, `edge_color` | `normal` 수직 평면으로 퍼지는 충격파/파동 링. |
| `bolt` | `pos`/`attach`/`trigger`, `target` 또는 `dir`+`length`(기본 아래 3m), `jitter`(0~5m), `branches`(0~8), `flicker_hz`(0~120Hz), `seed` | 시작점→끝점 지그재그 번개/아크. `jitter=0, branches=0, flicker_hz=0`이면 직선 레이저. |
| `decal` | `pos`/`attach`/`trigger`, `normal`(기본 `[0,1,0]`), `size: [r0, r1]`, `life_s`, `rotation_deg`, `spin_deg_s`, `noise`(기본 0.5), `texture`, `blend` | 평면 투영 데칼. PNG 없이 `noise: 0`이면 원판, `noise` 높이면 얼룩·물방울, 회전 마법진처럼 PNG 원형 유지 시 `noise: 0`. |

- **모션·물리 이벤트 자동 트리거 (`trigger`)**: `vfx_particles`·`vfx_trails`·`ghost_trail`·`impact_frames` 모두에서 `t0`/`start_s` 수동 계산 없이 모션 리타이밍·Speed-Ramp에 자동 동기화된다.
  - `"on_contact"`: `contact-detect`와 동일한 접지 판정(`bone`/`bones`, `height`, `speed`, `ground`, `edge`: `"enter"`|`"stay"`, `cooldown_s`)으로 접지 순간·좌표에 먼지/파문 자동 발생.
  - `"on_hitstop"`: `hitstops` 진입 시점(`index`, `offset_frames`, `bone`)에 스파크/충격파 자동 발동.
  - `"bone_speed_above"`: 지정 본 월드 속도가 `threshold` 초과 시(`hysteresis`, `min_frames`) 트레일/잔상 자동 활성(`result.vfx_triggers`에 실제 발동 프레임 기록).
- **시각 가독성 진단 센서 (`metrics.visual_readability`, No Silent Override)**: `shot` 완료 후 주연 액터 실루엣 경계 대비(`figure_ground_contrast`), VFX 실루엣 가림률(`vfx_occlusion_ratio`), HDR 백화 클리핑 면적(`highlight_clipping_pct`)을 산출해 `metrics.visual_readability`(및 `result.visual_readability`)에 기록한다. 저대비/과도한 가림/클리핑 시 `warnings`와 `hints`(`rim_light`/`outline`/블룸/VFX 조정 힌트)를 출력하되 렌더 수치를 뒤에서 임의로 수정하지 않는다.

- **공통 윤곽·텍스처 규칙**:
  - `edge_color`(0~1 RGB)는 코어 `intensity`와 별개로 알파 합성한다.
  - `texture`는 작업 JSON 기준 상대/절대 PNG 경로(RGB=색+휘도 마스크, RGBA=색+알파 마스크, 이중선형 샘플링). 디코딩 해상도는 샷의 `texture_max`(기본 512, 최대 2048px)를 따른다. PNG 내용 변경 시 `batch`에는 새 `version`을 지정한다.
  - 가산 코어 후광은 `quality: "balanced"` 이상에서 `bloom`으로 조절한다.
- **`hitstops`**: `[{"t": 초, "duration_s": 초}]` 구간 동안 배우 애니메이션과 2차 물리는 멈추고, 파티클·카메라는 계속 움직인다.
- **`edit` 컷신 규약**:
  - `clips[].transition`은 들어오는 클립에 지정하며 `duration_s`는 인접한 양쪽 클립 길이보다 짧아야 한다.
  - `audio_tracks` 생략 시 원본 클립의 오디오를 유지, 빈 배열 `[]`을 주면 무음 출력한다.

### 4.3 모션 · 자동 리깅 · 실루엣 캡처 · Unity 연동
- **정적 메시 자동 리깅 & 측지선 스키닝 (`rig`)**:
  - `mode: "auto"`|`bind`는 대칭면·중심축(Medial Axis) 추출과 선택적 `landmarks`만으로 휴머노이드·4족·`custom` 골격을 만들고 일관된 본 롤(`+Y` 트위스트, `+X` 주 굽힘축)과 선택 `twist_bones`를 표준 glTF 2.0 LBS(`JOINTS_0`/`WEIGHTS_0`/`inverseBindMatrices`, 최대 4영향 정규화)로 내보낸다.
  - `binding: "geodesic"`(기본)은 BVH 기반 내부 복셀 최단 경로(26-이웃 다익스트라)를 써서 허벅지 안쪽·겨드랑이 간섭(Cross-bleed)을 차단하며, `weight_edit`의 `isolate_branches`·`falloff_curve`(`sharpen`/`smooth`) 및 인메모리 극단 각도(±90°~120°) 스트레스 `rig_qa`(사탕 포장지 부피 붕괴·반대 사지 끌림·웨이트 스파이크 진단 및 `suggested_patches`)로 검증할 수 있다.
- **Unity `Write Defaults = Off` 안전 내보내기**: `retarget`·`clip-edit`·`align`·`root-motion`·`silhouette-fit`에 `"keep_static_bones": true` 지정 → 정지 스킨 본도 2-키(0초, 끝초) 정적 채널로 기록해 클립 전환 시 잔상 방지.
- **Unity 카메라/조명 트랙**: `shot`에 `passes: []`, `track_space: "unity"`, `camera_out`, `light_track_out` 지정 시 무렌더로 Unity Z-반전 좌표계 JSON 추출(배치 참조: `@step.camera_track`, `@step.light_track`).
- **엔진 이벤트 자동 임베드**: `retarget`과 `clip-edit` 출력 GLB의 애니메이션 `extras.formframe_events`에 `hit_frame`, `hit_s`, `tell_end_frame`, `foot_contacts`가 자동 내장된다.
- **4족 모델 자동 매핑**: `front_left_paw` 키포인트가 있으면 자동 4족 모드 진입 → 3점 척추(`back_middle`), 골반/머리 `lateral` 롤, 중앙값 스케일(`scale_pairs`), 몸통 로컬 `pole_space: "local"`, Leave-One-Out 3뷰 아웃라이어 배제가 자동 적용된다.
- **`silhouette-fit` 직접 캡처(`from_video`) 및 하이브리드 2D 소프트 앵커**: `source_clip` 생략 시 자동 활성화. `use_hull`(`hull_res: 48`), `auto_limits`, `shadow_suppress`(`shadow_chroma: 0.065`), `smooth_sigma: 0.8`, `auto_foot_lock`이 기본 켜지며, `views2d`를 함께 주면 신뢰도 가중(`keypoint_confidence_min`, 기본 `0.15`) + 몸통 폐색 보강 2D 소프트 앵커(`keypoint_weight`, 기본 `0.15`)로 좌우 반전과 폐색 관절 이탈을 방지한다(`keypoint_anchor_report` 리포트).
- **모션 역학·장노출 기하 진단 (`score` · `trails` · `inspect`)**:
  - **무음 덮어쓰기 금지 & 게임 연출 면제**: `score`/`trails`는 AI 모션을 임의로 스무딩·클램핑하지 않고 수치 진단과 실행 가능한 `suggested_patches`(`clip-edit`, `game-timing`, `retarget`)만 반환한다. `hitstops` 및 `impact_frames`(±`impact_margin_frames`, 기본 `2`) 구간은 저크 스파이크·궤적 킹크 감점 대상에서 자동 면제한다.
  - **체적 기반 자동 질량/관성**: `mass_preset`(`"unarmed"` | `"light_blade"` | `"heavy_weapon"` | `"quadruped_beast"`)과 `density_overrides`로 스키닝 메시/부착 소품(`assemble`)의 부위별 질량·관성 모멘트를 자동 추정한다(비폐쇄 메시는 캡슐 폴백).
  - **`arc_metrics` & `dynamics`**: 이산 곡률/비틀림(`kink_frames`), PCA 궤적 평면성(`planarity_rms_m`), 가감속 간격비(`peak_to_median_spacing`, `uniformity_index`, `robotic_linear`), 비타격 저크 스파이크, 무게중심(CoM) 지지 다각형/대시 기울기(`tan θ` vs `a/g`), 근위→원위 운동 사슬 피크 시차(`kinetic_chains`, ms), 운동량·제동 토크 대비 자문용 `"style_hint"`(`"snappy_light"` | `"balanced"` | `"heavy_follow_through_deficit"`)를 출력한다.
  - **모션 변경 응답 `motion_diff` & `checkpoint_id`**: `clip-edit`/`retarget`/`align`/`root-motion`/`silhouette-fit` 성공 시 최대 6개 핵심 본의 캐릭터 기준 월드 방향(`fwd`/`right`/`up`) 변위·호 길이·최고 속도/저크 스파이크와 4종 물리/해부학 경고(`ground_penetration`, `foot_sliding`, `balance_instability`, `self_collision_or_hyperextension`)를 컴팩트 요약으로 반환하며, `undo`·`motion-sheet`와 함께 AI 자가 교정 루프를 형성한다.
  - **`inspect` 해부학적 로컬 축 힌트**: `compact: true`의 `key_bones`/`limb_axes` 및 전체 `nodes[].axis_hints`에 본별 `twist`·`flexion` 로컬 부호 축(`"+X"`..`"-Z"`)을 제공해 Bone Roll 오판을 막는다.
- **노드/클립 참조**: 이름이 비었거나 중복되면 `inspect` 결과의 `"#인덱스"` 사용. 바인드 포즈는 `"@rest"`.

### 4.4 비동기 · 배치 참조 문법
- **배치 `@step_id` 참조**: `@id`(주 산출물 파일 경로), `@id.cameras`(`calibrate-camera` 출력), `@id.camera_track`/`@id.light_track`(`shot` 트랙 파일), `@id.result.<field>`(JSON 응답 필드 직접 주입).
- **비동기 실행**: 모든 실행 op에 `"async": true` 지원(제출 ~20 ms, `job-status`/`job-wait`/`job-cancel`/`job-list`로 제어). 비동기 스텝을 참조하는 후속 스텝도 `"async": true`가 필요하다.

---

## 5. 자주 만나는 오류와 즉시 해결

| 증상 / 오류 | 원인 | 해결 |
|---|---|---|
| `output already exists` | 원자적 덮어쓰기 방지 | 새 출력 파일명 또는 새 `batch` `version` 지정 |
| `shot exceeds working memory estimate` / 대규모 병렬 메모리 부족 | 기본 메모리 예산(280 MB ~ 자동 8 GiB) 초과 | `--mem-mb` 또는 `FORMFRAME_MEM_MB` 확장(최대 `65536`) 또는 동시 렌더 `--renders` 축소 |
| `ssaa: 2` 요청 거부 | 2×2 작업 버퍼가 `8,388,608`픽셀 초과 | 해상도(`width`/`height`) 축소 또는 `ssaa: 1` 사용 |
| `metrics.warnings`에 동기 파이프 장기 점유 경고 | 동기 요청이 `FORMFRAME_SYNC_WARN_S`(기본 10초) 초과 | `"async": true` + `job-wait` 또는 `batch`로 전환(필요 시 `FORMFRAME_SYNC_WARN_S=0`으로 경고 해제) |
| `edit` 전환(`transition`) 오류 | 전환 `duration_s`가 앞/뒤 클립 길이 이상 | `duration_s`를 인접한 두 클립 중 짧은 쪽보다 작게 설정 |
| `reliable window covers ...` 경고 | AI 영상 생성기(H3 등)가 1280×720 시작 이미지를 768×768로 리사이즈함 | 2D 관절 추출 전 영상을 `cameras.json` 크기로 복원 |
| `ambiguous bone ...` | 동일 이름 노드가 2개 이상 | `inspect`에서 확인한 `"#index"`로 지정 |
| `retopo`의 `instant_meshes` 실패 | 선택적 외부 바이너리 미설치 | `mode: "skin_aware"` 또는 `"voxel"` 사용, 또는 `tools/instant_meshes/Instant Meshes.exe` 배치 |
| `weight_transfer` 다중 스킨 오류 | 원본 모델 메시들이 서로 다른 스킨 사용 | `attach[].source_mesh`에 기준 스킨 메시 노드명 명시 |
| `bin/formframe.exe` 업데이트 후 구버전 동작 | 상주 데몬이 구 바이너리로 떠 있음 | 기존 `formframe.exe` 프로세스 종료 후 `--auto-start`로 재시작 |
