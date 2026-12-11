# Changelog

## Unreleased

### Added

- Config watch in development mode: a changed `config.toml` reloads that mod
  within about 250 ms, so `Larp.Config` edits apply without a restart. The bytes
  are compared, so an unchanged save does nothing.
- Bolt-On models: a Blender 5.3 script builds 47 attachment models with a
  shared M1913 mount, six proxy guns, 47 GLB files and 54 renders. Geometric
  only; no real gun meshes exist in this repo.
- Bolt-On loadout editor: one offline HTML file with the full catalogue, live
  stats, per-part change lines, the net line, conflict checks and `config.toml`
  export. Not an in-game menu; LarpHook has no render or input hook.
- `the_gui_catalogue_matches_the_mod` fails when the editor's catalogue copy
  drifts from `main.lua`.
- Bolt-On example mod: after the plan line it logs one line per fitted part
  with that part's change against the stock gun, then one net line for the whole
  loadout. The text sheet shows the same lines. The numbers are still a plan
  only; the applier stays `UNSUPPORTED`.
- `Larp.OnUnload(callback)`: one cleanup callback per mod. It runs at a hot
  reload, a quarantine unload and a clean exit, before the mod's timers and
  subscriptions are removed. A failing callback is logged and does not stop the
  unload.

### Fixed

- `mods disable` and `mods enable` used the mod id as the folder name, so they
  failed for a package in a folder with another name. They now find the folder
  by the id inside `mod.toml`.

## 0.2.0 — 2026-12-11

First functional foundation after the loader proof of concept.

### Added

- Cargo workspace: core, events, scheduler, packages, host, lua, diagnostics,
  runtime, win, dll, cli.
- Config schema with validation, migration, atomic save and corrupt-file
  quarantine.
- Rotating logger with rate limiting and a stable line format.
- Event bus: ordering, panic isolation, bounded re-entrant queue, owner cleanup,
  subscription stats.
- Scheduler: one-shot and repeating timers, budget, cancellation, coalescing,
  bounded game-command queue.
- Package manifests, deterministic resolver with cycles, conflicts, duplicates,
  optional dependencies, and `.larpmod` install with staging, backup, rollback
  and path-traversal checks.
- Lua 5.4 runtime per mod: sandbox, memory limit, instruction budget, timers,
  events, storage, config snapshot, diagnostics.
- Hot reload with rollback on failure and a development-mode marker file.
- Session records, crash recovery report and diagnostic ZIP export.
- Native C ABI v1 with `LarpHook_GetAPI`, headers, C++ helper and layout tests.
- CLI: doctor, version, mods list/validate/enable/disable/pack/install/rollback/
  reload, create lua/native, export-diagnostics.
- Examples, SDK templates, PowerShell install/uninstall/package scripts and CI.

### Changed

- Verified the full upstream commit `2554c234e05e` at tag `v1.3.1-amd-rc.4`.
- Game capabilities stay off: `compatibility.toml` names them false and the
  detached host returns `UNSUPPORTED`.

## 0.1.0 — earlier handoff

- Loader proof of concept: `DllMain`, init thread, `larphook.log`, `enabled`
  switch and an upstream analysis document.
