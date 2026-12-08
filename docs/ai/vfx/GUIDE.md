# FormFrame Optional VFX Craft Guide (Opt-In · Non-Enforcing)

> **비강제 가이드 (Opt-In · Project-First)**: 이 문서는 FormFrame의 필수 규칙이 아니며, **고퀄리티 VFX 제작·튜닝 시에만** 선택 참고한다. 프로젝트 규칙이나 사용자 연출 의도가 항상 우선한다. 일반 모델링·리깅·컷신 작업에는 읽지 않아도 된다.
>
> **바로 쓰기**: `formframe tool template vfx_slash --json` · `vfx_water_wave` · `vfx_explosion` · `vfx_beam` · `vfx_aura`

---

## 1. 과한 구속 배제 원칙 (Anti-Over-Constraint)

> **"원리는 엄격하되, 수치·레이어·스타일 구속은 느슨하게."** 과한 체크리스트는 비용만 늘리고 정작 강렬한 실전 연출을 죽인다.

1. **얇게 시작 (Start Lean — 2~3층 먼저)**: 아래 인과 5층은 "모자랄 때 꺼내 보는 팔레트"이지 매번 5개를 다 채우는 의무 체크리스트가 아니다. 선명한 2~3층이 어수선한 5층보다 낫다.
2. **기준선이지 상한선이 아님 (Intent-First)**: 수치표(핵 지속·반경·`bloom`)는 "대체로 안전한 기본값"이다. 애니메이션 스타일의 전 화면 임팩트, 강렬한 보스 궁극기, 의도적 눈부심이 목표라면 과감히 넘겨도 된다. **의도치 않게 주인공이나 타격이 묻힐 때만** 감산한다.
3. **스타일 고정관념 대신 광학 원리**: 특정 색(`cyan/violet`, `주황/적`)이나 무조건적 금지("모션블러 절대 끔")를 따르지 말고, **원리(명도 3단 분리: 배경 어둠 / 본체 중간색 / 발광 핵, 실루엣 보존 vs 속도감 트레이드오프)**로 판단한다.
4. **빠른 2단계 루프**: `초안 렌더 → 눈 + visual_readability(shot result / batch metrics) 확인 → 가장 약한 1~2개 요소만 수정` (매번 변수를 1개씩만 바꾸는 경직된 순서를 강제하지 않는다).

---

## 2. 인과 팔레트 (5 Layers) & FormFrame 실전 무기 매핑

| 층 | 역할 (비율 감각) | FormFrame `shot` 실제 기능 | 핵심 팁 (시간·바인딩) |
|---|---|---|---|
| **1. Core / Source** | 예고·핵심 에너지 (`15–25%`) | `material_keys`(발광 예고 곡선), `light_keys`(`0→peak→0`), `ring`/`bolt` | **반드시 `light_keys`/`material_keys`로 예고→폭발→소멸 곡선을 준다** (상수 점등 금지) |
| **2. Body / Motion** | 주 형상·궤적 (`45–60%`) | `vfx_trails`, `ghost_trail`, **`vfx_fluid_2d`**, `mesh_sequence`, `custom_shader`(GPU FS) | 연기·화염·안개는 **`vfx_fluid_2d`**가 2D 빌보드보다 압도적 |
| **3. Accent / Spark** | 파편·물보라·질량감 (`15–25%`) | `vfx_particles`: **`kind: "mesh"`**(3D 파편) / `sparks` / `ink_puff`(`alpha_erosion`) | `attach` + `trigger: {"kind":"on_hitstop"\|"on_contact"\|"bone_speed_above"}`로 캐릭터에 동적 결합 |
| **4. Environment Reaction** | 충격·바닥/주변 반응 (`5–15%`) | `hitstops`, `impact_frames`, `shake`, `point_lights` | 타격 프레임에 `hitstops` + `impact_frames` 동기화 |
| **5. Residue / Aftermath** | 잔열·젖음·여운 (`5–10%`) | `decal`(`soft_depth: 0.4`), `embers`/`smoke`, `material_keys` 바닥 `roughness` 변화 | 바닥 `wet_concrete` 또는 `roughness` 하향으로 스티커 느낌 제거 |

### CPU vs GPU 렌더러 기능 경계

| 기능 | CPU (`--renderer cpu`) | GPU (`--renderer gpu` / `auto`) | 비고 |
|---|---|---|---|
| `vfx_particles` (`mesh`/`ink_puff`/`sparks`/`bolt`/`ring`/`decal`), `vfx_trails`, `vfx_fluid_2d` | **지원** | **지원** | 결정적(Deterministic) 시뮬레이션 |
| `light_keys`, `material_keys`, `hitstops`, `impact_frames`, `ghost_trail`, `vfx_trigger` | **지원** | **지원** | 시간축 곡선 & 이벤트 자동 동기화 |
| `material_overrides[].custom_shader` (사용자 GLSL) | **미지원 (즉시 에러)** | **전용 지원** | **프래그먼트 셰이더(`vec4 shade_custom()`) 전용**, 버텍스(WPO) 변위는 `mesh_sequence` / `morph_keys` 사용 |

---

## 3. 참고 기준선 (Safe Defaults — 연출 의도 시 자유 확장)

| 등급 감각 | 백색 핵 지속 (참고) | 도달 반경 (`H`=키) | `occlusion` (참고) | 추천 `bloom` · `tonemap` |
|---|---|---|---|---|
| **일반기 (Basic)** | `1–3` frames | `0.6H` 안팎 | `<= 3` frames | `intensity ~ 0.35`, `agx` |
| **스킬 (Skill)** | `2–4` frames | `1.0H` 안팎 | `<= 6` frames | `intensity 0.35–0.55`, `agx` |
| **궁극기 / 연출 샷** | `3–5+` frames | `1.5H+` | 의도에 따라 허용 | `intensity 0.55–0.85+`, `agx` |

### 광학 · 실전 품질 노하우 4가지

1. **형태 vs 질감 분업 (`mesh_sequence` × `custom_shader`)**:
   - 파도·기둥처럼 **메시 자체가 휘고 말리는 움직임**은 `mesh_sequence` 또는 `forma`+리깅/본으로 만들고, **물 표면의 Fresnel 반사·2중 코스틱스·국소 색수차·거품 컷아웃**만 GPU `custom_shader`(`shade_custom()`)로 처리한다.
2. **예고·박자 애니메이션 (`material_keys` · `light_keys`)**:
   - 정적인 `emissive`/`point_lights` 대신 `frame`별 키프레임(`0 → 피크 → 0`)을 넣으면 이펙트 발동 직전의 긴장감과 소멸 여운이 살아난다.
3. **고주파 디테일 보존 (Cutout vs Motion Blur 트레이드오프)**:
   - 물보라·거품·만화 파편처럼 **날카로운 알갱이 실루엣**이 생명이면 `blend: "alpha"` + `alpha_erosion` + `edge_color`를 쓰고 `lens.motion_blur`를 낮추거나 끈다. 반대로 **초고속 섬광/잔상**이 목표면 모션블러를 살려 속도감을 강조한다.
4. **바닥 접지감 (`soft_depth` · `wet_concrete` · RGBA 패킹)**:
   - 바닥 데칼은 `soft_depth: 0.4` 이상을 주고, `material_keys`로 바닥 `roughness`를 낮추거나(`wet_concrete` 프리셋) RGBA 4채널 텍스처(`R/G=Normal`, `B=Specular`, `A=Alpha`)와 `point_lights` 반사를 결합해 "붙인 스티커" 느낌을 없앤다.

> 유형별 8+4 레시피는 [recipes.md](recipes.md), 문제 증상별 즉시 처방은 [diagnosis.md](diagnosis.md) 참고.
