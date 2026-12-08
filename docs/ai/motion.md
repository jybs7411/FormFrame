# FormFrame Domain Guide: `motion` (13 ops)

> **CLI 드릴다운**: `formframe tool domain motion --json` | `formframe tool describe --op <op> [--fields a,b] --json` | `formframe tool template multiview_mocap --json`

## 소속 명령 (13개)
- **멀티뷰 2D → 3D**: `sync-check`(멀티뷰 2D 이벤트 동기화), `triangulate`(Leave-One-Out 아웃라이어 뷰 배제 + 4족 동적 몸통 축/좌우 교정), `contact-detect`(접지 구간 검출 `detect`/`plant_all`), `mirror-fix`(좌우 관절 스왑 보정).
- **리타겟·타이밍·루트**: `game-timing`(`tell_s`/`hit_s`/`recovery_s` → `retime` 키), `retarget`(3D 관절 → GLB 리타겟, 자가 치유·로컬 IK), `align`(영상 PTS 기준 리타임), `root-motion`(`extract`/`in_place`/`keep`).
- **편집·실루엣 캡처·트랜잭션**: `clip-edit`(무비디오 `keyposes` 합성, 호흡/시선, 120Hz 2차 물리 GLB 베이크 `bake_physics`, 레이어/델타/루프/압축), `calibrate-camera`(대기자세 `f0` 패널별 카메라 보정), `silhouette-fit`(스켈레톤 없이 `from_video` 직접 캡처 + 3면 Visual Hull + `views2d` 소프트 앵커 + 512px 피라미드 + 그림자 억제), `sample`(지정 프레임 본 월드 좌표 추출), `undo`(Zero-Mesh-Copy 델타 스냅샷 롤백).

## 핵심 규칙 & 엔진 연동
1. **Unity `Write Defaults = Off` 안전 내보내기**: `retarget`·`clip-edit`·`align`·`root-motion`·`silhouette-fit`에 `"keep_static_bones": true`를 지정하면 정지 스킨 본도 2-키 정적 채널로 기록된다.
2. **엔진 이벤트 자동 임베드**: `retarget`과 `clip-edit` 출력 GLB의 애니메이션 `extras.formframe_events`에 `hit_frame`, `hit_s`, `tell_end_frame`, `foot_contacts`가 자동 내장된다.
3. **4족 자동 매핑**: `front_left_paw` 키포인트 존재 시 자동 4족 모드(3점 척추 `back_middle`, 골반/머리 `lateral` 롤, 중앙값 스케일, `pole_space: "local"`)로 진입한다.
4. **타격 프레임 보호 & `motion_diff`**: `hit_frame ± hit_protect`로 타격 포즈 훼손을 막고, 모션 변경 명령은 핵심 본의 `fwd`/`right`/`up` 변위·경고 요약(`motion_diff`)과 `checkpoint_id`를 반환해 `undo`/`motion-sheet`와 폐쇄 루프를 구성한다.
5. **바인드 포즈 참조**: `"clip": "@rest"`는 클립 없는 바인드 포즈를 뜻한다.

---

## 실전 레시피

### 레시피 3 — 멀티뷰 2D → 3D 모션 추출 + 자가 치유 리타겟 + QA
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
      }
    ]
  }]
}
```
> 양손 무기 고정 시 `retarget.ik_targets`에 `[{"bones":["upper_arm.L","forearm.L","hand.L"],"target_bone":"hand.R","target_offset":[0,0.22,0]}]` 추가.

### 레시피 4 — `clip-edit` 무비디오 키포즈 합성 · 호흡/시선 · 물리 베이크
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

### 레시피 9 & 10 — 실루엣 피팅 (`calibrate-camera` → `silhouette-fit`)
- **기존 클립 보정**: `calibrate-camera` (`@cal.cameras`) → `silhouette-fit(source_clip, views2d, keypoint_weight: 0.15, root_first: true, pyramid: [96, 256, 512], part_weights, fit_ik, warm_start, robust_panels, fit_tail, keep_static_bones: true)`.
- **스켈레톤 없는 직접 모캡 (`from_video`)**: `source_clip` 생략 + `from_video: true`, `use_hull: true`, `auto_limits: true`, `bg_mode: "bilinear"`, `shadow_suppress: true`, `auto_foot_lock: true`, `smooth_sigma: 0.8`.
