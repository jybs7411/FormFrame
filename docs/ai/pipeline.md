# FormFrame Domain Guide: `pipeline` (7 ops)

> **CLI 드릴다운**: `formframe tool domain pipeline --json` | `formframe tool describe --op <op> [--fields a,b] --json` | `formframe tool template async_qa_gated_batch --json`

## 소속 명령 (7개)
- **`batch`**: DAG 병렬 다단계 파이프라인 (`@step_id` 참조, `only_if_pass: "@qa"`, `async: true`, `max_parallel: 1..=256`, SHA-256 캐시).
- **`score`**: 물리·기하·실루엣 통합 QA (`arc_metrics`, `dynamics`, 8부위 실루엣, `suggested_patches`, `hitstops`/`impact_frames` 면제).
- **`diff`**: 기준 클립 대비 최대 15개 클립의 본 회전·마커 궤적·타이밍 차이 비교.
- **`job-status` / `job-wait` / `job-cancel` / `job-list`**: 데몬 비동기 잡 상태 조회, 무폴링 대기(`any: true`, `job_ids`, `timeout_ms`), 즉시 취소, 목록 필터링.

---

## 배치 참조 · 비동기 · 리소스 제어

### `@step_id` 참조 문법
- `@id`: 해당 스텝의 주 산출물 파일 경로(`.glb`/`.png`/`.mp4`/`.json`)
- `@id.cameras`: `calibrate-camera`가 출력한 보정 `cameras.json`
- `@id.camera_track` / `@id.light_track`: `shot`이 내보낸 트랙 JSON
- `@id.result.<field>`: 직전 스텝의 JSON 응답 필드 직접 주입(예: `@bake.result.source_frames`)
- **조건부 게이트**: `"only_if_pass": "@qa"` 지정 시 `result.status == "pass"` 또는 `result.passed == true`일 때만 실행.
- **비동기 실행**: `"async": true` 스텝을 참조하는 후속 스텝도 `"async": true` 지정.

### 병렬 · 리소스 CLI 플래그
| CLI 플래그 | 환경변수 | 기본값 및 동작 |
|---|---|---|
| `--threads N\|auto` | `FORMFRAME_THREADS` | 생략 시 `floor(cores×3/4)` (`2..=32`), `--cpu-pct`만 지정 시 `floor(cores×pct/100)` (`1..=128`), `auto`=전체 코어(최대 `256`) |
| `--renders N\|auto` | `FORMFRAME_RENDERS` | 기본=선택된 `--threads` 수 (`1..=256`) |
| `--cpu-pct N` | `FORMFRAME_CPU_PCT` | 기본 `80`% (`10..=100`, Windows Job Object 상한; 해제 시 `--cpu-pct 100`) |
| `--renderer cpu\|gpu\|auto` | `FORMFRAME_RENDERER` | 기본 `"cpu"`, GPU 가속은 `"gpu"`/`"auto"` |
| `--mem-mb N` | `FORMFRAME_MEM_MB` | `256..=65536` (생략 시 280 MB 또는 `threads×128 MiB`) |
| `--pipe NAME` | `FORMFRAME_PIPE` | 데몬 파이프 격리 (`\\.\pipe\formframe-<NAME>` / `/tmp/formframe-<NAME>.sock`) |
| `--standalone` | — | 파이프 없이 현재 프로세스에서 직접 실행(완료까지 대기 후 종료) |

---

## 레시피 7 — QA 통과 조건부 비동기 비디오 큐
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
> 다수 비동기 잡을 냈다면 `{"op":"job-wait","job_ids":["...","..."],"any":true}`로 먼저 끝나는 잡부터 무폴링 수신한다. `score`는 `status: "fail"`여도 종료 코드 `0`을 반환하므로 반드시 `result.status`를 확인한다.

---

## 자주 만나는 오류와 즉시 해결
| 증상 / 오류 | 원인 | 해결 |
|---|---|---|
| `output already exists` | 원자적 덮어쓰기 방지 | 새 출력 파일명 또는 새 `batch` `version` 지정 |
| `shot exceeds working memory estimate` | 메모리 예산 초과 | `--mem-mb` 확장(최대 `65536`) 또는 `--renders` 축소 |
| `ssaa: 2` 요청 거부 | 2×2 작업 버퍼가 `8,388,608`픽셀 초과 | 해상도 축소 또는 `ssaa: 1` 사용 |
| `edit` 전환(`transition`) 오류 | 전환 `duration_s`가 인접 클립 길이 이상 | 더 짧은 쪽 클립 길이 미만으로 `duration_s` 조정 |
| `ambiguous bone ...` | 동일 이름 노드가 2개 이상 | `inspect` 결과의 `"#index"`로 지정 |
| `AssignProcessToJobObject ... os error 5` | Windows `--standalone` 풀 충돌 | `--standalone --cpu-pct 100` 또는 `FORMFRAME_CPU_PCT=100` 지정 |
| `bin/formframe.exe` 교체 후 구버전 응답 | 상주 데몬이 구 바이너리로 유지됨 | 기존 `formframe.exe` 종료 후 `--auto-start`로 재시작 |
