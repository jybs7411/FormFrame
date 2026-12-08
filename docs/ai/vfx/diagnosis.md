# FormFrame VFX Diagnosis & Instant Patches (Opt-In)

> **사용 원칙**: `shot`/`batch` 출력의 **`visual_readability`** 경고나 육안 검수에서 **의도치 않은 퀄리티 저하**가 보일 때만 아래 표에서 해당 원인을 고친다. (의도적 연출이라면 수치를 억지로 깎지 않는다.)

| 증상 (Symptom) | 주요 원인 (Root Cause) | FormFrame 즉시 처방 (Patch) |
|---|---|---|
| **화면이 의도치 않게 하얗게 날아감 (`hdr_highlight_clipping`)** | 과도한 `bloom.intensity` + 다중 `add` 겹침 | `tonemap_mode: "agx"`, `bloom.threshold >= 1.0` & `bloom.intensity` 하향, `vfx_particles`/`vfx_trails` `intensity` 감산 |
| **주인공 포즈가 묻힘 (`high_vfx_silhouette_occlusion`)** | 코어 앞쪽을 큰 입자·연기가 덮어 실루엣 차폐 | 앞면 입자 `count`/`size` 축소 또는 `attach`/`offset` 외곽 이동, `ghost_trail`로 주인공 윤곽 보강 |
| **칼날 빛/폭발 광원이 0프레임부터 계속 켜져 있음** | `point_lights`/`material_overrides`를 상수로 둠 | **`light_keys`**와 **`material_keys`**로 `frame 0(0.0) → peak → 소멸(0.0)` 시간 곡선 지정 |
| **캐릭터가 움직이면 이펙트가 허공에서 터짐** | 고정 좌표(`pos`) + 고정 시간(`t0`) 하드코딩 | **`attach: {"actor":0,"bone":"..."}`** + **`trigger: {"kind":"on_contact"\|"on_hitstop"\|"bone_speed_above"}`**로 교체 |
| **연기·불꽃이 평면 빌보드 덩어리처럼 보임** | `smoke` 2D 입자만 단조롭게 겹침 | **`vfx_fluid_2d`**(`vorticity`, `erode`, `colliders`) 또는 **`kind: "mesh"`** 3D 파편(`floor_mode: "bounce"`) 사용 |
| **데칼·장판이 바닥에 스티커처럼 떠 보임** | `soft_depth` 미적용 + 바닥 질감/반사 반응 없음 | `decal`에 `soft_depth: 0.4`+, `material_keys`/`material_overrides`로 바닥 `shader: "wet_concrete"` 또는 `roughness` 하향 + `point_lights` 반사 |
| **물보라·파편 실루엣이 뭉개지고 뿌옇게 번짐** | 고주파 입자에 강한 모션블러 + 단순 알파 페이드 | `lens.motion_blur` 완화/해제, 입자에 `blend: "alpha"` + `alpha_erosion` + `edge_color` 적용 |
| **이펙트가 종이처럼 얇거나 타격감이 평평함** | 예고·환경 반응 부재 (모든 요소가 동시에 1박자로 끝남) | 발동 전 `material_keys` 예고 오라, `peak`에 `hitstops` + `impact_frames` + `light_keys` 순간 섬광 추가 |
| **`custom_shader` 실행이 실패하거나 형태가 안 휘어짐** | CPU 렌더러에서 호출했거나 FS에서 WPO를 시도함 | `--renderer gpu`(또는 GPU `auto`) 확인; `custom_shader`는 **FS(`vec4 shade_custom()`) 전용**이므로 메시 변형은 `mesh_sequence` / 본으로 분리 |

---

## `shot` 실행 결과와 연계 확인

1. `shot` 실행 시 `result.visual_readability`(단독 실행) 또는 `metrics.visual_readability`(`batch` 스텝 로그)에 자동 계산되어 반환된다 (`status`, `vfx_occlusion_ratio`, `highlight_clipping_pct`, `figure_ground_contrast`, `warnings`, `hints`).
2. `warnings`를 보고 필요할 때만 해당 항목을 패치한 뒤 렌더 이미지와 함께 다시 확인한다. (독립 CLI 명령 `visual-readability`는 존재하지 않는다.)
