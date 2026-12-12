# LarpHook progress

## Milestones

| Milestone | State |
|---|---|
| 1. Real host integration | Partly done. Loader path verified at the tag; DLL source complete; Windows link and in-game load not run (no Windows machine here). |
| 2. Framework foundation | Done and tested: config, logging, events, scheduler, manifests, resolver, errors, capabilities, lifecycle. |
| 3. Lua scripting | Done and tested: sandbox, limits, timers, events, storage, config, diagnostics, reload. |
| 4. Verified game integration | Blocked by upstream: no frame, world or input interface for native mods. Every game capability is reported unavailable. |
| 5. Developer SDK and CLI | Done: C ABI v1, headers, C++ helper, Lua annotations, templates, CLI. |
| 6. Mod management | Done in CLI and installer: list, enable/disable, validate, pack, install, rollback, doctor, diagnostics. In-game manager is not implemented (no UI hook). |
| 7. Quality assurance | Automated tests, clippy, fmt, benchmarks and an ABI check pass. Hardware validation is not done. |

## What exists

- 11-crate workspace, 223 automated tests.
- Executable hash pinning (`exe_hash` in `compatibility.toml`,
  `larphook-cli verify-executable`) and a native plugin panic guard, both
  tested without the game.
- `LarpHook.dll` cdylib with minimal `DllMain`, clean shutdown signal and
  `LarpHook_GetAPI`.
- Compatibility manifest for `v1.3.1-amd-rc.4` with game capabilities off.
- Examples: hello world, performance HUD, persistent settings, camera tools
  (blocked), native C++ plugin, faulty test fixture.
- Scripts: build, install, uninstall, package.
- CI for Linux and Windows.

## Known bugs and limits

- Windows DLL not linked here: no Windows SDK in the container.
- Overlay absent: no verified render hook. No FPS or frame metrics.
- Native packages load only with `security.allow_native_packages = true`.
  LarpHook calls `LarpHook_PluginInit` and `LarpHook_PluginShutdown`; the
  `LoadLibraryW` loader ran on Windows x64 with the example DLL; loading inside
  the game is not tested (Linux tests use a mock). A panic in a call is caught
  and the plugin is marked failed; an illegal instruction or hard fault still
  kills the process.
- Native plugins placed directly in `mods\` still start their own thread and
  resolve `LarpHook_GetAPI` themselves.
- Lua isolation is a safety limit, not a security boundary.
- Idle pump sleeps 2 ms; timers have ~2 ms granularity, not frame-exact.
- Hot reload watches `packages/` with `notify` in development mode. When the
  platform cannot watch, it falls back to marker polling every 250 ms.

## Next steps

1. On Windows x64: `cargo build --release -p larphook-dll`, copy the DLL and
   `package/mods/LarpHook` into a test `Larp\`, launch with `--execute`, confirm
   `larphook.log` lines, then repeat with `LARP_NO_MODS=1` and ViceHook.
2. Record the results in `docs/TEST_REPORT.md` and the compatibility matrix.
3. Measure in-game idle overhead and memory with the real build; adjust
   `idle_sleep_ms` and `frame_budget_ms` from measurements.
4. If upstream ever publishes a mod-facing frame or world interface, add a new
   adapter version and its compatibility entry; do not reuse guesses.
