# FormFrame Optional VFX Craft Guide (Opt-In · Non-Enforcing)

> **비강제 가이드 (Opt-In · Project-First)**: 이 문서는 FormFrame의 필수 규칙이 아니며, **고퀄리티 VFX 샷 제작·튜닝 시에만** 선택적으로 참고한다. 프로젝트 자체 이펙트 규칙이나 사용자 요구가 있으면 항상 그쪽이 우선한다. 일반 모델링·리깅·컷신 작업에는 읽지 않아도 된다.
>
> **바로 쓰기**: `formframe tool template vfx_slash --json` · `vfx_water_wave` · `vfx_explosion` · `vfx_beam` · `vfx_aura`

---

## 1. 핵심 4원칙 (Core Principles)

1. **실루엣과 박자 우선**: 프레임마다 무엇이 일어나는지 `0.3s` 안에 읽혀야 한다. 세부는 실루엣(`core` / `alpha_erosion` / `edge_color`)과 박자(`build → peak → linger`)가 잡힌 뒤에만 올린다.
2. **인과 5층 구조 (5-Layer Causality)**: 단일 레이어로 때우지 말고 **원인 → 본체 → 파편 → 공간 반응 → 여운**으로 분해한다. 모든 이펙트가 5층을 다 쓸 필요는 없으나, 빈약할 때 누락된 층부터 채운다.
3. **고대비 가독성 (3값 계층)**: 화면 밝기를 `배경 어둠 → 본체 색(midtone) → 백색 핵(white-hot core)` 3단으로 분리한다. 흰색이 `50%`를 넘기거나 주인공(`hero`)을 `35%` 이상 가리면 즉시 감산한다.
4. **절제 한도 (Restraint)**: 스타일·등급별 한도를 넘기면 화이트아웃(`hdr_highlight_clipping`)이나 시야 차단이 발생한다. 더하기 전에 먼저 큰 과잉을 뺀다(Veto-first).

---

## 2. 인과 5층 → FormFrame `shot` 매핑

| 층 | 역할 (비율) | FormFrame `shot` 주요 필드 |
|---|---|---|
| **1. Core / Source** | 예고·핵심 에너지 (`15–25%`) | `material_overrides`(UV 오라 흐름), `point_lights`, `vfx_particles`(`ring`/`bolt`/`decal`) |
| **2. Body / Motion** | 주 형상·궤적 (`45–60%`) | `vfx_trails`, `ghost_trail`, `custom_shader`(WPO 리본·파도), `mesh_sequence` |
| **3. Accent / Spark** | 파편·물보라·질량감 (`15–25%`) | `vfx_particles`(`sparks`/`ink_puff`/`embers`, `alpha_erosion`, `edge_color`) |
| **4. Environment Reaction** | 충격·바닥/주변 반응 (`5–15%`) | `hitstops`, `impact_frames`, `shake`, `point_lights`, `vfx_particles`(`decal`/`dust`) |
| **5. Residue / Aftermath** | 잔열·젖은 바닥·여운 (`5–10%`) | `life_s` 긴 `embers`/`smoke`/`decal`(`soft_depth`), `material_overrides` 거칠기(젖음) 변화 |

---

## 3. 스타일 × 등급 수치 한도 (H = 캐릭터 키 / 기준 반경 `1.0`)

| 등급 (Grade) | 백색 핵 지속 | 주 도달 반경 (`Reach`) | 화면 점유 (`screen_cover`) | 주인공 차폐 (`occlusion`) | 추천 `bloom` · `tonemap` |
|---|---|---|---|---|---|
| **일반기 (Basic)** | `1–3` frames | `0.6H` 이하 | `<= 20%` | `<= 3` frames | `intensity <= 0.35`, `agx` |
| **스킬 (Skill)** | `2–4` frames | `1.0H` 안팎 | `<= 40%` | `<= 6` frames | `intensity 0.35–0.55`, `agx` |
| **궁극기 (Ultimate)** | `3–5` frames | `1.5H+` | `<= 60%` | `<= 10` frames | `intensity 0.55–0.85`, `agx` |

### 스타일별 질감·후처리 규칙

| 스타일 | 경계 처리 (`cutout`) | 색 램프 / 명도 대비 | 궤적 / 잔상 | 후처리 (`lens` / `tonemap`) |
|---|---|---|---|---|
| **Cartoon / Stylized** | `alpha_erosion` + `edge_color` + `ink_edge` (단단한 셀 경계) | 2~3단 명도 스텝, 채도 높은 림 | 굵은 `vfx_trails` + `ghost_trail` + `impact_frames` | `bloom` 절제, `agx`, **세부 물보라엔 모션블러 끔** |
| **Fantasy / Organic** | `soft_depth` + 노이즈 침식(`noise`) | 다단 색 온도 전이(황백 → 주황 → 암적/남색) | 불규칙 `dust`/`embers` + 중력/난류 | `bloom.threshold 1.0–1.2`, 따뜻한 광원 감쇠 |
| **Sci-Fi / Energy** | 고대비 `additive` 중심선 + 얇은 헤일로 | 무채 핵(`3.0+`) + 단일 원색 림(`cyan`/`violet`) | 다분절 `bolt` + 직선 `ring` + 짧은 감쇠 | 색수차/스트릭 절제, 디지털 `hitstops` |

---

## 4. 고품질 실전 기법 (Hybrid · UV Anticipation · Sharp Cutout)

1. **하이브리드 에셋 분업 (Hybrid Asset Split)**:
   - **주 실루엣(파도·검기·기둥)**: 절차적 WPO 리본 / `custom_shader`로 부피와 방향성을 만든다.
   - **고주파 디테일(물보라·거품·화염 혀)**: Seamless 텍스처 + `alpha_erosion` 또는 `mesh_sequence` / 플립북으로 밀도를 채운다.
2. **예고 UV 오라 (Anticipation Surface Aura)**:
   - 본 타격/발사 `0.15–0.3s` 전에 무기·발사체 메시에 `material_overrides` 발광/흐름을 먼저 태워 "곧 터진다"는 예고를 준다.
3. **선명한 마스킹 컷아웃 & 선택적 모션블러**:
   - 물보라·거품·카툰 파편은 `blend: "alpha"`(또는 Masked) + `alpha_erosion` + `edge_color`로 덩어리가 뭉개지지 않게 자른다.
   - `lens` 모션블러를 강하게 걸면 미세 물방울·스파크 형태가 뭉개지므로, 고주파 입자가 많은 샷에서는 모션블러를 낮추거나 끄고 `ghost_trail` / 짧은 `trail_s`로 속도감을 대신한다.
4. **스티커형 데칼 방지 (`RGBA` 4채널 젖음/법선 패킹)**:
   - `decal`이 바닥에 스티커처럼 떠 보이면 `soft_depth`를 켜고, 바닥 `point_lights` 반사 + `material_overrides`(낮은 `roughness`로 젖음 표현) 또는 RGBA 패킹(`R/G=Normal`, `B=Specular`, `A=Alpha`) 기반 텍스처로 접지감을 만든다.

---

## 5. 3-Pass 양방향 튜닝 루프 (감산 우선)

- **Pass 1 — 형태·박자 확인**: `look_preset`와 카메라만 잡고 5층 중 1~3층만 켜서 실루엣과 `build → peak → linger` 박자를 잡는다. (`visual-readability`로 `vfx_silhouette_occlusion` 확인)
- **Pass 2 — 색·광량 균형**: `exposure` · `tonemap_mode: "agx"` · `bloom`을 맞추고 `hdr_highlight_clipping <= 5%` 이내로 백색 핵 면적을 줄인다.
- **Pass 3 — 환경 반응·여운 추가**: `hitstops`, `impact_frames`, `shake`, `point_lights`, `decal`/바닥 거칠기 여운을 얹고 `framing-qa` + `visual-readability`를 통과시킨다.

> 세부 8대 유형 레시피는 [recipes.md](recipes.md), 문제 증상별 즉시 패치는 [diagnosis.md](diagnosis.md) 참고.
