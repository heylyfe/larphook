# LarpHook

A modding framework for LarpCity: a native `LarpHook.dll` that loads through
the game's existing `mods\` loader, a sandboxed Lua 5.4 runtime with per-mod
limits, a typed event bus, a budgeted scheduler, a package manager and a
versioned C ABI for native plugins.

Tested end to end on Linux for every framework component. **Not yet run inside
LarpCity**: this build environment has no Windows machine and no game
installation. Read [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) before you
believe any claim about the game.

## The Bolt-On mod

The gun-attachments mod, its loadout editor and its Blender models now live
in their own repository: `heylyfe/larphook-bolt-on`. This repository is the
loader only. The small samples in `examples/` stay here for tests.

## What works today

| Area | State |
|---|---|
| Loading `LarpHook.dll` through `Larp\mods` | Source complete; Windows build not produced here |
| Config, logging with rotation, session recovery | Implemented, unit tested |
| Event bus (order, isolation, bounded queue, re-entrancy) | Implemented, unit tested |
| Scheduler (timers, budget, cancellation, coalescing) | Implemented, unit tested |
| Package manifests, dependency resolver, `.larpmod` install/rollback | Implemented, unit tested |
| Lua runtime, sandbox, memory and instruction limits | Implemented, unit tested |
| Hot reload (`hot_reload` in `compatibility.toml`, 300 ms debounce) | Implemented, unit tested; off by default |
| Log rotation (4 MiB cap, 3 old files, set in `compatibility.toml`) | Implemented, unit tested |
| Package signing (ed25519) and trust store | Implemented, unit tested |
| Executable hash pinning (`exe_hash`, `verify-executable`) | Implemented, unit tested |
| Native plugin panic guard | Implemented, unit tested; catches panics only, a hard fault still ends the process |
| Native C ABI v1 and SDK headers | Implemented; layout checked against the C header |
| Native package init/shutdown (`security.allow_native_packages`) | Lifecycle tested with a mock loader; Windows loader ran on Windows x64 with the example DLL; in-game load not tested |
| CLI: doctor, logs, mods, pack, install, create, new, run, verify-executable | Implemented; smoke tested |
| Headless mod runner (`larphook-cli run`, fast deterministic clock) | Implemented, integration tested; no game hooks, null backends |
| Mod scaffold (`larphook-cli new`) | Implemented, unit tested; the result packs, signs, loads and unloads |
| Audio (`Larp.Audio`) | API and recording null backend implemented, unit tested; no sound is played (no game audio hook) |
| Interaction prompts (`Larp.UI`) | Registry and recording null backend implemented, unit tested; nothing is drawn (no game draw hook) |
| In-game overlay / UI | Not implemented: no verified render hook |
| Player, camera, world, entity APIs | Blocked: no verified game interface |

Full detail: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md).

## Install

LarpCity must be started with `run --execute`; the upstream loader only loads
mods on that path, and `LARP_NO_MODS=1` still disables everything.

```text
Larp/
  bin/larp.exe
  mods/
    LarpHook.dll
    LarpHook/
      config.toml
      compatibility.toml
      packages/
        example.hello-world/
      data/
      logs/
      cache/
```

Copy `package/mods/*` into `Larp\mods\`. Never copy into the original game
folder while the game is running. `tools/install.ps1` does the same with a
backup and an uninstall record.

## Build

Windows x64 with the pinned toolchain and the MSVC build tools:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release -p larphook-dll -p larphook-cli
```

The Lua runtime is compiled from source by `mlua`, so the MSVC C++ tools are
required. On Linux (no game) the same commands build and test every crate.

## Documentation

- [docs/UPSTREAM_ANALYSIS.md](docs/UPSTREAM_ANALYSIS.md): what the loader does, with source lines
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): crates, threads, startup sequence
- [docs/API_REFERENCE.md](docs/API_REFERENCE.md): Lua API and C ABI
- [docs/MOD_AUTHORS.md](docs/MOD_AUTHORS.md): short guide for mod authors
- [docs/MOD_AUTHOR_GUIDE.md](docs/MOD_AUTHOR_GUIDE.md): package format and examples
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): measured hot-path numbers and what they include
- [samples/](samples/): three small mods that load, run and unload cleanly
- [docs/MOD_LOADER_ROADMAP.md](docs/MOD_LOADER_ROADMAP.md): every loader job, done, missing or blocked
- [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md): what is real, blocked or missing
- [docs/GAME_SUPPORT_CHECKLIST.md](docs/GAME_SUPPORT_CHECKLIST.md): what a game build needs before it is supported
- [docs/SECURITY.md](docs/SECURITY.md): trust model and limits
- [docs/SAFETY.md](docs/SAFETY.md): every unsafe block, one line each, and the count guard
- [docs/SUPPLY.md](docs/SUPPLY.md): dependency licence, duplicate and advisory policy
- [docs/TEST_REPORT.md](docs/TEST_REPORT.md): tests, benchmarks, what was not run
- [PROGRESS.md](PROGRESS.md): milestone state and next steps

## Licence

GPL-3.0-or-later, matching upstream LarpCity. See [LICENSE](LICENSE).
