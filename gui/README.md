# FormFrame Studio (prototype)

Desktop UI for FormFrame: operation inspector, job queue and output viewer.
It is a separate Tauri app that calls the FormFrame CLI, so the engine keeps
its zero-external-crate rule.

## Run

Needs Node, Rust, the platform's [Tauri prerequisites](https://tauri.app/start/prerequisites/),
and a built FormFrame binary (`bin/formframe.exe` on Windows,
`target/release/formframe` elsewhere). Only Windows has been tried.

```powershell
npm install
npm run tauri dev                    # development
npm run tauri build -- --no-bundle   # src-tauri/target/release/gui.exe
```

The FormFrame folder is fixed at build time to this repository. Set
`FORMFRAME_DIR` to point somewhere else. Relative paths in jobs start there.

## How it works

- Operation list and forms come from `tool index` and `tool describe --op`.
- Run submits with `async: true`. If `output` already exists it moves to `_v2`,
  `_v3`, and so on, and it creates the output folder.
- The 3D view (three.js) is for navigation. Render a `shot` to judge the look.
- Recent outputs lists files under `results/`.

## Not done yet

- Node graph for `batch` (edit it as JSON).
- Applying `suggested_patches` from QA results.
- Installers, and a bundled engine binary.

`src/schema.ts` supplies the `vec3` definition that `job.schema.json` references
but does not define.
