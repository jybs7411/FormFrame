# FormFrame VFX Diagnosis & Instant Patches (Opt-In)

> **목적**: `visual-readability` 경고(`high_vfx_silhouette_occlusion`, `hdr_highlight_clipping`)가 뜨거나 눈으로 보기에 퀄리티가 떨어질 때, 원인을 추정하지 말고 아래 **증상 → FormFrame JSON 즉시 처방** 표에서 해당 행만 적용한다.

| 증상 (Symptom) | 주요 원인 (Root Cause) | FormFrame 즉시 처방 (Patch) |
|---|---|---|
| **화면이 하얗게 날아감 (`hdr_highlight_clipping > 5%`)** | 과도한 `bloom.intensity` + 다중 `additive` 겹침 + 고노출 | `tonemap_mode: "agx"` 지정, `bloom.intensity <= 0.55` & `bloom.threshold >= 1.0` 상향, `vfx_particles`/`vfx_trails` `intensity`를 `3.5` 이하로 감산 |
| **주인공 포즈가 안 보임 (`high_vfx_silhouette_occlusion > 35%`)** | 코어 앞쪽을 큰 입자·연기가 덮고 색 대비가 없음 | 앞면 입자 `count`/`size` 30% 축소, `opacity` 하향, `attach`/`offset`을 타격점 외곽으로 이동, `ghost_trail`로 주인공 윤곽 보강 |
| **데칼·장판이 바닥에 스티커처럼 떠 보임** | `soft_depth` 미적용 + 주변 반사/거칠기 반응 부재 | `decal`에 `soft_depth: 0.4` 적용, `point_lights` 반사광 보강, `material_overrides`로 바닥 `shader: "wet_concrete"`(또는 낮은 `roughness`)를 써서 젖음·그을음 접지 표현(또는 RGBA 4채널 Normal/Spec/Alpha 텍스처 사용) |
| **물보라·파편이 뭉개지고 뿌옇게 번짐** | 고주파 입자에 강한 모션블러 + 단순 알파 페이드 | `lens` 모션블러를 약화/비활성화하고, 입자에 `blend: "alpha"` + `alpha_erosion` + `edge_color`를 적용해 외곽선을 날카롭게 커팅 |
| **이펙트가 종이처럼 얇고 속이 비어 보임** | 인과 5층 중 `Body`만 있고 `Core`·`Accent`·`Env` 누락 | 중심 `point_lights` + 고휘도 `ring`(Core) 추가, 파편 `sparks`(Accent)와 `shake`/`hitstops`(Env) 1개 이상 보강 |
| **타격감이 밋밋하고 박자가 평평함** | 예고(Anticipation) 없음 + `peak`와 `linger` 길이 동일 | 본 타격 `0.15s` 전 `material_overrides` 예고 오라 추가, `peak` 시점에 `hitstops`(`3–6f`) + `impact_frames`(`1–2f`) 배치, `trail_s` 단축 |
| **바닥·벽과 만나는 경계선이 칼같이 잘림** | 반투명 입자가 지오메트리와 교차하며 깊이 감쇠 없음 | 연기·바닥 링·데칼에 `soft_depth: 0.4`~`1.0` 활성화 |
| **색이 탁하고 칙칙하게 뭉침** | 명도 3단(어둠-중간색-핵) 붕괴 및 동색 겹침 | `core`는 고명도 무채색, `body`는 채도 있는 주색, 외곽 `edge_color`/`smoke`는 어두운 보색/저명도로 명도 계층 분리 |
| **물·파도 리본이 단순 플라스틱 띠처럼 보임** | 궤적 단일 텍스처만 쓰고 7단 셰이더 분해 생략 | `custom_shader`로 WPO 말림 + Fresnel 반사 + 2중 코스틱스/노멀 스크롤을 넣고, `ink_puff`/`sparks` 거품 입자를 `alpha_erosion`으로 얹음 |

---

## 자동 진단 연계 (`visual-readability`)

1. 샷 렌더 후 `formframe visual-readability --input <out_dir> --json` 실행.
2. `warnings`에 `high_vfx_silhouette_occlusion` 또는 `hdr_highlight_clipping`이 뜨면 위 표 상단 2행부터 **감산 패치** 적용.
3. 패치 후 동일 프레임에서 1개 변수만 바꿔 재측정(`Pass 1→2→3` 순차 확인).
