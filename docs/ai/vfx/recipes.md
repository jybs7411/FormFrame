# FormFrame VFX Recipes (8 Archetypes · Opt-In)

> **사용법**: 각 레시피는 [GUIDE.md](GUIDE.md)의 인과 5층을 FormFrame `shot` 파라미터로 옮긴 요약 카드다. 전체 JSON 뼈대는 `formframe tool template vfx_<name> --json`으로 바로 뽑아 쓴다.

---

## 1. 타격 / 강타 (Hit Impact)
- **박자**: `0.00s` 예고/점멸(`1–2f`) → `0.03s` 백색 핵+링 → `0.06–0.18s` 파편 확산 → `0.4s` 연기·바닥 흔적
- **5층 구성**:
  1. `Core`: `ring`(`t0: 0.0`, `intensity: 3.2`) + 순간 `point_lights`
  2. `Body`: `impact_frames`(`t0`, 짧은 흑백/보색 반전 `2f`)
  3. `Accent`: `sparks`(`count: 24–40`, `gravity: 6–12`, `alpha_erosion`)
  4. `Env`: `hitstops`(`4–6f`) + 단발 `shake` + `dust`
  5. `Residue`: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.5+`)
- **주의**: `ring` 크기를 캐릭터 키 `0.8H` 이상으로 키우면 주인공 포즈가 가려진다.

## 2. 검기 / 베기 궤적 (Slash Trail · `vfx_slash`)
- **박자**: `0.00s` 칼날 예고 발광 → `0.08–0.22s` 호(Arc) 전개 → `0.25–0.5s` 끝단 갈라짐 소멸
- **5층 구성**:
  1. `Core`: 무기 림 `material_overrides` + 타격점 `point_lights`
  2. `Body`: `vfx_trails`(`from_bone`/`to_bone`, `trail_s: 0.14–0.22`, `edge_color`, `intensity: 2.5–3.5`) + `ghost_trail`
  3. `Accent`: 궤적 끝단 따라가는 `sparks`(`trigger: "on_event"` 또는 `t0` 맞춰 배치)
  4. `Env`: 피격 프레임 `hitstops`(`3–5f`) + `impact_frames`
  5. `Residue`: 잔열 `embers`(`life_s: 0.8–1.2`, `gravity: -0.5`)
- **주의**: 궤적 투명도를 `alpha_erosion`으로 깎아야 칼날 끝이 뭉뚝한 리본처럼 보이지 않는다.

## 3. 물결 / 수류 파동 7단 셰이더 분해 (Water / Liquid Wave · `vfx_water_wave`)
> 하이브리드 구조: **리본/WPO `custom_shader`(주 실루엣) + Seamless 물보라 `texture` & `alpha_erosion`(고주파 디테일)**.
- **절차적 7단 노브(Knob) 설계**:
  1. **WPO (Vertex Displacement)**: 파도 리본 정점을 진행 방향으로 말아 올리고(Curl) 끝단을 뾰족하게 테이퍼
  2. **Dot Product Reflection**: 시선(`V`)·노멀(`N`) 내적(`Fresnel`)으로 수면 가장자리 하늘/광원 반사 강조
  3. **Caustics + Normal Blend**: 서로 다른 속도로 스크롤되는 2장 노멀·코스틱스를 합성해 출렁임 생성
  4. **In-Shader Chromatic Aberration**: 파도 굴절 경계 UV에 RGB 미세 오프셋을 셰이더 내부에서 적용(전체 화면 `lens` 색수차 남발 방지)
  5. **Foam (거품 마스크)**: 노이즈 컷아웃 + 파고 높은 능선에 흰 거품 레이어 분리
  6. **Edge Width / Strength**: `edge_color`와 가장자리 림 두께로 카툰/반실사 수류 경계 분리
  7. **Edge Shape**: 파도 끝을 톱니/물방울 형태로 침식(`alpha_erosion`)
- **FormFrame 5층 매핑**:
  1. `Core`: 무기/시전자 표면 UV 오라 (`material_overrides` 발광 예고)
  2. `Body`: WPO 파동 `custom_shader`(또는 `mesh_sequence`) + `vfx_trails`(`color` 청록, `edge_color` 백청)
  3. `Accent`: Masked/Erosion 물보라 `ink_puff`/`sparks`(`soft_depth: 0.4`, 모션블러 최소화)
  4. `Env`: `point_lights`(시안 반사광) + 짧은 `hitstops`
  5. `Residue`: `decal` 물웅덩이(`soft_depth: 0.4`) + 바닥 거칠기 감소(젖은 바닥 반사)

## 4. 폭발 (Explosion · `vfx_explosion`)
- **박자**: `0.00s` 수축 암전/예고(`2f`) → `0.03s` 백색 핵+쇼크웨이브 → `0.10–0.45s` 버섯구름·파편 → `1.5s` 잔연
- **5층 구성**:
  1. `Core`: 고휘도 `point_lights` + `ring`(`intensity: 3.5`)
  2. `Body`: 다층 `smoke`/`ink_puff`(중앙 고명도 → 외곽 저명도 색 램프)
  3. `Accent`: `sparks`/`embers`(`count: 40+`, 방사형 속도 + `gravity: 8–14`)
  4. `Env`: `shake` + `impact_frames` + 방사형 `dust`
  5. `Residue`: 상승 잔열 `embers` + 바닥 그을음 `decal`(`life_s: 2.0+`)
- **주의**: `bloom.intensity`가 `0.85`를 넘으면 연기의 입체 명암(밝음→암흑 그라데이션)이 전부 날아간다.

## 5. 투사체 (Projectile)
- **박자**: 발사 예고(`0.1s`) → 비행(꼬리 리본 일정 유지) → 탄착(소형 Hit Impact 호출)
- **5층 구성**:
  1. `Core`: 탄두 `point_lights` + 작은 `ring`/`bolt`
  2. `Body`: `vfx_trails`(`trail_s: 0.18–0.3`)
  3. `Accent`: 비행 궤적 따라 흘리는 소량 `embers`/`sparks`
  4. `Env`: 발사구 `dust` / 착탄 `shake`
  5. `Residue`: 착탄 지점 `decal` + 연기
- **주의**: 탄두 밝기(`intensity`)보다 꼬리 밝기가 같거나 크면 날아가는 방향이 안 읽힌다. 항상 **탄두 > 꼬리 (`2:1` 이상)**.

## 6. 빔 / 번개 (Beam & Lightning · `vfx_beam`)
- **박자**: `0.00–0.20s` 집속(수렴 링) → `0.20–0.55s` 발사(`flicker_hz` 맥동) → `0.55–0.85s` 껍질 붕괴
- **5층 구성**:
  1. `Core`: 발사구/착탄점 `point_lights` + 집속 `ring`
  2. `Body`: 중심 고휘도 코어 + 다중 `bolt`(`jitter`, `branches`, `flicker_hz: 18–30`)
  3. `Accent`: 빔 외곽 회전 `sparks` + 방사형 파편
  4. `Env`: 발사 순간 `hitstops` + 연속 미세 `shake` + 착탄 `dust`
  5. `Residue`: 바닥 `decal` 그을음 + 상승 `smoke`
- **주의**: 빔 전체가 균일한 굵기면 레이저 포인터처럼 약하다. **집속 → 굵은 펄스 맥동 → 가늘어지며 끊어짐** 3박자를 반드시 준다.

## 7. 오라 / 장판 (Aura & Ground Ring · `vfx_aura`)
- **박자**: 발동 확산(`0.2s`) → 순환 루프(저강도 맥동) → 종료 소멸
- **5층 구성**:
  1. `Core`: 바닥 `ring` + 캐릭터 주변 `point_lights`
  2. `Body`: 완만한 `vfx_trails` 공전 또는 지면 회전 `decal`
  3. `Accent`: 천천히 상승하는 `embers`(`gravity: -1.0`, `count: 15–25`)
  4. `Env`: 캐릭터 발밑 미세 `dust` / 지면 `soft_depth` 결합
  5. `Residue`: 잔광 `embers`
- **주의**: 상시 오라가 주인공보다 밝으면 전투 가독성이 망가진다. `intensity <= 1.8`, `screen_cover <= 25%` 유지.

## 8. 포털 / 궁극기 (Portal & Ultimate)
- **박자**: `0.0–0.3s` 시야 정리(주변 감광 + 예고 오라) → `0.3–0.8s` 코어 전개/폭발 → `0.8–1.8s` 여운 + 환경 상태 변화
- **5층 구성**:
  1. `Core`: 다층 `ring` + 강렬한 `point_lights` + 캐릭터 `material_overrides`
  2. `Body`: `custom_shader` / `mesh_sequence` 주 형상 + `ghost_trail`
  3. `Accent`: 대량 `sparks` + `ink_puff`(`alpha_erosion`)
  4. `Env`: `hitstops`(`6–10f`) + `impact_frames` + `shake`
  5. `Residue`: 넓은 범위 환경 상태 변화(젖은/탄 `decal` + 바닥 거칠기 변화 + 체공 `embers`)
- **주의**: 등급 한도(`white flash <= 5f`, `occlusion <= 10f`) 내에서 **주인공 실루엣이 끊기지 않는 틈**을 1~2프레임 확보한다.
