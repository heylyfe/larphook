# LarpHook progress

## Milestones

| Milestone | State |
|---|---|
| 1. Real host integration | Loader path verified in LarpCity v1.3.1 source: `LoadLibraryW` only, no export needed. `larphook.dll` starts the runtime on a thread from `DllMain` and loads packages from `mods\LarpHook\packages`. Windows CI proves the built DLL starts via `LoadLibraryW` in a normal Windows process; an actual game run has not been done here (no game copy; never launch the game). |
| 2. Framework foundation | Done and tested: config, logging, events, scheduler, manifests, resolver, errors, capabilities, lifecycle. |
| 3. Lua scripting | Done and tested: sandbox, limits, timers, events, storage, config, diagnostics, reload. |
| 4. Verified game integration | Blocked by upstream: no frame, draw, audio, prompt, input, world or player interface for native mods. Every game capability is reported unavailable. |
| 5. Developer SDK and CLI | Done: C ABI v1, headers, C++ helper, Lua annotations, templates, CLI. |
| 6. Mod management | Done in CLI and installer: list, enable/disable, validate, pack, install, rollback, doctor, diagnostics. In-game manager is not implemented (no UI hook). |
| 7. Quality assurance | Linux checks and Windows CI with no bash: format, clippy, tests, release build, packaging, in-process DLL test and an end-to-end CLI run (`doctor`, `install`, `ls`, `run`, `mock`). Hardware validation inside the game is not done. |

## What exists

- 12-crate workspace (runtime, core, events, scheduler, packages, host, lua,
  diagnostics, win, dll, cli, fuzz).
- Executable hash pinning (`exe_hash` in `compatibility.toml`,
  `larphook-cli verify-executable`) and a native plugin panic guard, both
  tested without the game.
- `larphook.dll` cdylib with minimal `DllMain`, a panic guard on the startup
  thread, shutdown signal and `LarpHook_GetAPI`.
- Compatibility manifest for `v1.3.1` with game capabilities off.
- Examples: hello world, performance HUD, persistent settings, camera tools
  (blocked), native C++ plugin, faulty test fixture, mock demo.
- Windows PowerShell 5.1 scripts: `build.ps1`, `tools\build.ps1`,
  `tools\install.ps1`, `tools\uninstall.ps1`, `tools\package.ps1`,
  `tools\e2e.ps1`. No bash, WSL or Unix tools are needed.
- CI for Linux and Windows. The Windows job runs on `windows-latest` with
  PowerShell and no bash.

## Known bugs and limits

- LarpCity gives mods no callbacks: no overlay, frame metrics, input, audio
  output, on-screen prompts, player, camera, vehicle or world state. Calls in
  those areas are refused or recorded and do nothing.
- Native packages load only with `security.allow_native_packages = true`.
  LarpHook calls `LarpHook_PluginInit` and `LarpHook_PluginShutdown`; the
  `LoadLibraryW` loader is tested on Windows x64 with the example DLL; loading
  inside the game is not tested. A panic in a call is caught; an illegal
  instruction or hard fault still kills the process.
- Native plugins placed directly in `mods\` still start their own thread and
  resolve `LarpHook_GetAPI` themselves.
- Shutdown of the DLL runtime runs from `DLL_PROCESS_DETACH`; Windows may end
  the process before the runtime thread finishes its clean shutdown, so the
  next start can report an unclean previous session. That report does not
  blame a mod.
- Lua isolation is a safety limit, not a security boundary.
- Idle pump sleeps 2 ms; timers have ~2 ms granularity, not frame-exact.
- Hot reload watches `packages/` with `notify` in development mode. When the
  platform cannot watch, it falls back to marker polling every 250 ms.
- `larphook.dll` loaded from `%LOCALAPPDATA%\larp\mods` keeps its data in
  `%LOCALAPPDATA%\larp\mods\LarpHook`; the CLI needs `--root` there for that
  copy. The main supported install is `Larp\mods\larphook.dll`.

## Next steps

1. On a Windows PC with LarpCity: run `powershell -ExecutionPolicy Bypass -File
   build.ps1`, then `tools\install.ps1 -LarpRoot "C:\Larp"`, put
   `samples\event-loop` into `Larp\mods\LarpHook\packages\`, start LarpCity
   through `run --execute`, and confirm `larphook.log` has
   `[sample.event-loop] loaded`, `event loop ready` and `loop tick` lines.
2. Repeat with `LARP_NO_MODS=1` and with ViceHook present.
3. Record the results in `docs/TEST_REPORT.md` and the compatibility matrix.
4. Measure in-game idle overhead and memory with the real build; adjust
   `idle_sleep_ms` and `frame_budget_ms` from measurements.
5. If upstream publishes a mod-facing callback or interface, add a new adapter
   version and its compatibility entry; do not reuse guesses.
