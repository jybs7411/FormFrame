# FormFrame VFX Recipes (8 Core + 4 Universal Patterns · Opt-In)

> **사용법**: 핵심 2~3층으로 먼저 뽑아 보고 필요할 때 나머지 층을 더한다. CLI 뼈대: `formframe tool template vfx_<slash|water_wave|explosion|beam|aura> --json`.

---

## 1. 타격 / 강타 (Hit Impact)
- **핵심 조합**: `ring`(Core) + `impact_frames` + `hitstops`(Env) + `sparks`(`trigger: {"kind":"on_hitstop"}`)
- **선택 여운**: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.5`) + `light_keys`(피격 1~3f 섬광)
- **팁**: 주인공과 겹칠 때는 `sparks`를 `attach`+오프셋으로 타격점 외곽에 둔다.

## 2. 검기 / 베기 (`vfx_slash`)
- **핵심 조합**:
  - `Core`: `material_keys`로 칼날 `emissive` 예고(`frame 0→4→14`) + `light_keys`(`0→peak→0`)
  - `Body`: `vfx_trails`(`from_bone`/`to_bone`, `trail_s: 0.16–0.22`, `noise`, `edge_color`) + `ghost_trail`
  - `Accent`/`Env`: `sparks`(`trigger: {"kind":"on_hitstop"}`, `alpha_erosion: 0.35`) + `hitstops` + `impact_frames`
- **스키마 주의**: `vfx_trails`에는 `alpha_erosion`이 없으므로 끝단 갈라짐은 `noise`·`texture`·`edge_color`로 만든다.

## 3. 물결 / 수류 파동 (`vfx_water_wave` — Hybrid Split)
- **구조 분담**:
  - **형상/말림**: `mesh_sequence`(파도 메시 시퀀스) 또는 `vfx_trails`(`noise` + `edge_color`)
  - **광학 표면 (`--renderer gpu`, FS 전용)**: `material_overrides[].custom_shader` (`vec4 shade_custom()` 내부에서 Fresnel 내적 반사, 2중 UV 코스틱스 스크롤, 국소 색수차, 거품 `smoothstep` 컷아웃 처리; `#version` 금지, `u_time`/`v_uv0`/`v_world_pos`/`v_world_norm`/`u_view_eye` 내장 제공)
  - **고주파 물보라**: `ink_puff`/`sparks`(`alpha_erosion: 0.55`, `soft_depth: 0.4`) + `lens.motion_blur: 0.0` + `material_keys` 바닥 `roughness` 하향(젖음)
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
- **핵심 조합**: `light_keys` 섬광(`0→4.2→0`) + `ring` + **`vfx_fluid_2d`**(소용돌이 폭발 연기: `vorticity`, `erode`, `vents`) + `sparks`(`floor_mode: "bounce"`) + `shockwave_warp` + `shake`
- **팁**: `vfx_fluid_2d`를 쓰면 2D 스프라이트 연기보다 훨씬 입체적인 감김과 소멸(`erode`/`fray`)이 나온다.

## 5. 투사체 (Projectile)
- **핵심 조합**: `attach` + `point_lights` + `vfx_trails` + 착탄 `trigger: {"kind":"on_contact"}`
- **원리**: 진행 방향 가독성을 위해 **탄두 광량이 꼬리보다 항상 2배 이상** 밝게 둔다.

## 6. 빔 / 번개 (`vfx_beam`)
- **핵심 조합**: 수렴 `ring`(`size: [0.9, 0.12]`) → `bolt`(`branches`, `jitter`, `flicker_hz`) + `light_keys`(집속→발사→잔광) + 착탄 `sparks` + `hitstops`
- **리듬**: 균일한 선 1줄 대신 `수렴(0.05–0.2s) → 맥동 발사 → 가늘어지며 소멸`(`taper_over_life`)을 준다.

## 7. 오라 / 장판 (`vfx_aura`)
- **핵심 조합 (2~3층)**: 지면 `ring`(`soft_depth: 0.4`) + `light_keys` 저강도 호흡(`0.9→1.6→0.9`) + 상승 `embers`(`gravity: -1.1`)
- **팁**: 상시 오라는 `opacity`와 `intensity`를 캐릭터보다 한 단계 낮춰 본 동작을 방해하지 않게 한다.

## 8. 포털 / 궁극기 (Portal & Ultimate)
- **핵심 조합**: `material_keys` 예고 → 다층 `ring` + `vfx_fluid_2d`/`mesh_sequence` + `kind: "mesh"` 파편 + `hitstops`/`impact_frames` → 바닥 `decal` + `material_keys` 환경 변화

---

## 범용 확장 패턴 4종 (비전투 · 3D 파편 · 유체 환경)

| 유형 | 핵심 FormFrame 조합 (2~3층 시작) | 포인트 |
|---|---|---|
| **배리어 / 방어막** | `forma` 반구/육각 메시 + `material_overrides`(낮은 `opacity` / GPU Fresnel `custom_shader`) + 피격 시 `light_keys` 펄스 | 경계면만 밝게 띄워 내부 캐릭터 보존 |
| **치유 / 버프** | 지면 `ring`(`soft_depth: 0.5`) + 상승 `embers`(`gravity: -1.4`, `spin_deg_s`) + 부드러운 `material_keys` 림 발광 | `hitstops`/`shake` 없이 완만한 곡선(`smoothstep`) |
| **빙결 / 바위 파쇄** | **`vfx_particles` `kind: "mesh"`**(`model: "@shard"`, `scale_range`, `floor_mode: "bounce"`, `align_velocity: true`) + `dust` | 2D 입자가 아닌 **실제 3D 지오메트리 파편**과 바닥 바운스 |
| **환경 화염 · 안개 · 비** | **`vfx_fluid_2d`**(상승 열기/저층 안개, `standing_clear`, `colliders`) + `rain`/`embers` + `atmosphere` 안개 | 캐릭터 `colliders`를 넣으면 인물이 지날 때 안개가 갈라짐 |
