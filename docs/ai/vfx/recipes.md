# FormFrame VFX Recipes (8 Core + 4 Universal Patterns · Opt-In)

> **사용법**: 모든 레시피는 [GUIDE.md](GUIDE.md)의 **인과 5층(`Core → Body → Accent → Env → Residue`)**과 등급 한도(`screen_cover` / `white flash` / `occlusion`)를 기준으로 조립한다. CLI 뼈대: `formframe tool template vfx_<slash|water_wave|explosion|beam|aura> --json`.

---

## 1. 타격 / 강타 (Hit Impact)
- **5층 구성**:
  1. `Core`: `ring`(`t0: 0.0`, `intensity: 3.2`) + `light_keys` 순간 섬광(`0→3.5→0`)
  2. `Body`: `impact_frames`(`impact_flash`, `2f`) + 중심 파열 호/코어
  3. `Accent`: `sparks`(`trigger: {"kind":"on_hitstop"}`, `count: 24–40`, `gravity: 6–12`, `alpha_erosion: 0.35`)
  4. `Env`: `hitstops`(`4–6f`) + `shake` + 지면 `dust`
  5. `Residue`: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.5`) + 잔광 `embers`

## 2. 검기 / 베기 (`vfx_slash`)
- **5층 구성**:
  1. `Core`: `material_keys`로 칼날 `emissive` 예고(`frame 0→4→14`) + `light_keys`(`0→3.0→0`)
  2. `Body`: `vfx_trails`(`from_bone`/`to_bone`, `trail_s: 0.16–0.22`, `noise`, `edge_color`) + `ghost_trail`
  3. `Accent`: `sparks`(`attach` + `trigger: {"kind":"on_hitstop"}`, `alpha_erosion: 0.35`)
  4. `Env`: `hitstops` + `impact_frames` + `shake`
  5. `Residue`: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.4`)
- **스키마 주의**: `vfx_trails`에는 `alpha_erosion`이 없으므로 끝단 갈라짐은 `noise`·`texture`·`edge_color`로 만든다.

## 3. 물결 / 수류 파동 (`vfx_water_wave` — Hybrid Split)
- **5층 구성**:
  1. `Core`: `material_keys` 무기 표면 오라(`0→peak→0`) + `light_keys` 시안 반사광
  2. `Body`: `mesh_sequence`(파도 메시 말림) 또는 `vfx_trails`(`noise` + `edge_color`) + GPU FS `custom_shader`(`shade_custom()` Fresnel/2중 코스틱스/국소 색수차/거품 컷아웃)
  3. `Accent`: `ink_puff`/`sparks` 물보라(`alpha_erosion: 0.55`, `edge_color`, `soft_depth: 0.4`) + `lens.motion_blur: 0.0`
  4. `Env`: `hitstops` + `material_keys`로 바닥 `wet_concrete` 거칠기 감소(`0.75→0.16`)
  5. `Residue`: 물웅덩이 `decal`(`soft_depth: 0.5`, `life_s: 1.8`)
```glsl
// custom_shader 스타터 예시 (--renderer gpu 전용, #version 생략)
vec4 shade_custom() {
  vec3 N = normalize(v_world_norm);
  vec3 V = normalize(u_view_eye - v_world_pos);
  float fresnel = pow(1.0 - max(dot(N, V), 0.0), 3.0);
  float wave = sin(v_uv0.x * 18.0 - u_time * 8.0) * 0.5 + 0.5;
  float foam = smoothstep(0.65, 0.72, wave + fresnel * 0.45);
  vec3 col = mix(u_color_deep, u_color_crest, fresnel) + vec3(foam);
  return vec4(col, clamp(fresnel + foam, 0.0, 1.0));
}
```

## 4. 폭발 (`vfx_explosion` — `vfx_fluid_2d` + 파편)
- **5층 구성**:
  1. `Core`: `light_keys` 섬광(`0→4.2→0`) + 충격 `ring`
  2. `Body`: **`vfx_fluid_2d`**(소용돌이 폭발 연기: `vorticity`, `erode`, `vents`)
  3. `Accent`: `sparks`(`floor_mode: "bounce"`, `gravity: 11.0`) 또는 `kind: "mesh"` 파편
  4. `Env`: `impact_frames`(`shockwave_warp`) + `shake`
  5. `Residue`: 바닥 그을음 `decal`(`soft_depth: 0.5`, `life_s: 2.0`)

## 5. 투사체 (Projectile)
- **5층 구성**: `Core`(탄두 `attach`+`light_keys`) → `Body`(`vfx_trails`, 탄두 광량 `2:1` 이상 우세) → `Accent`(비행 `sparks`/`embers`) → `Env`(착탄 `trigger: {"kind":"on_contact"}` + `shake`) → `Residue`(착탄 `decal` + 연기).

## 6. 빔 / 번개 (`vfx_beam`)
- **5층 구성**:
  1. `Core`: 수렴 `ring`(`size: [0.9, 0.12]`) + `light_keys` 집속→발사→소멸
  2. `Body`: `bolt`(`branches`, `jitter`, `flicker_hz`, `taper_over_life`)
  3. `Accent`: 착탄 `sparks` + 외곽 스파크
  4. `Env`: `hitstops` + 연속 `shake`
  5. `Residue`: 바닥 그을음 `decal` + 잔연 `smoke`

## 7. 오라 / 장판 (`vfx_aura`)
- **5층 구성**:
  1. `Core`: `light_keys` 호흡 광원(`0.9→1.6→0.9`)
  2. `Body`: 지면 공전 `ring`(`soft_depth: 0.4`, `opacity: 0.65`)
  3. `Accent`: 상승 `embers`(`gravity: -1.1`, 저강도)
  4. `Env`: `material_keys` 주인공 림 발광 연동(`emissive` 저강도 맥동)
  5. `Residue`: 바닥 장판 잔광 `decal`(`soft_depth: 0.5`, `opacity: 0.35`, `blend: "alpha"`)

## 8. 포털 / 궁극기 (Portal & Ultimate)
- **5층 구성**: `Core`(`material_keys` 예고 + 다층 `ring`/`light_keys`) → `Body`(`vfx_fluid_2d`/`mesh_sequence` + `ghost_trail`) → `Accent`(대량 `sparks` + `kind: "mesh"`/`ink_puff`) → `Env`(`hitstops` + `impact_frames` + `shake`) → `Residue`(넓은 `decal` + 바닥 거칠기 변화 + 체공 `embers`).

---

## 범용 확장 패턴 4종 (5층 기반 FormFrame 조합)

| 유형 | 5층 FormFrame 조합 (`Core → Body → Accent → Env → Residue`) | 한도·포인트 |
|---|---|---|
| **배리어 / 방어막** | `light_keys` 코어 → `forma` 반구 + GPU Fresnel `custom_shader` → 피격 `sparks`(`on_hitstop`) → `shake`/`hitstops` → 지면 `ring` 여운 | 경계만 밝혀 내부 캐릭터 차폐 억제 |
| **치유 / 버프** | `light_keys` 코어 → 지면 `ring`(`soft_depth: 0.5`) → 상승 `embers`(`gravity: -1.4`) → `material_keys` 림 발광 → 바닥 은은한 `decal` | 타격감(`hitstops`/`shake`) 대신 `smoothstep` 사용 |
| **빙결 / 바위 파쇄** | `light_keys` 타격점 → `forma` 얼음/바위 메시 → **`kind: "mesh"` 3D 파편**(`floor_mode: "bounce"`, `align_velocity`) → `hitstops` + `dust` → 바닥 `decal` | 3D 지오메트리 파편과 바닥 반사 결합 |
| **환경 화염 · 안개 · 비** | `point_lights` 화점 → **`vfx_fluid_2d`**(`standing_clear`, `colliders`) → `rain`/`embers` → `atmosphere` 볼류메트릭 → `wet_concrete` 바닥 | `colliders`로 인물이 지날 때 안개가 갈라짐 |
