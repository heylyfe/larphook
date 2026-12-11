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

`examples/bolt-on` is a gun-attachments mod for LarpCity. It adds 47 parts in
9 slots: muzzle, barrel, optic, underbarrel, magazine, stock, ammo, charm and
paint. Each part changes the gun's stats and has a trade-off. The mod logs the
plan, the change for each part, and the net change against the stock gun.

The mod is Lua and runs in the LarpHook sandbox. It is not tested in the game.

### Open the loadout editor

1. Open `tools/bolt-on-gui/bolt-on-editor.html` in a browser. It is one file
   with everything inside, so it needs no server.
2. Pick a gun family, then one part per slot.
3. Press **Export config.toml**.
4. Put the file at `Larp\mods\LarpHook\packages\bolt-on\config.toml`.

### Rebuild the models

1. Install Blender 5.3.
2. Build the models and the sheet pictures:

   ```text
   "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/bolt-on-models/build_models.py
   ```

3. Make the small pictures for the editor:

   ```text
   "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background --python tools/bolt-on-models/make_thumbs.py
   py -3 tools/bolt-on-gui/make_thumbs.py
   node tools/bolt-on-gui/build.js
   ```

The models are primitives on proxy guns. The repo has no real gun meshes, so
the fit is geometric only.

## What works today

| Area | State |
|---|---|
| Loading `LarpHook.dll` through `Larp\mods` | Source complete; Windows build not produced here |
| Config, logging with rotation, session recovery | Implemented, unit tested |
| Event bus (order, isolation, bounded queue, re-entrancy) | Implemented, unit tested |
| Scheduler (timers, budget, cancellation, coalescing) | Implemented, unit tested |
| Package manifests, dependency resolver, `.larpmod` install/rollback | Implemented, unit tested |
| Lua runtime, sandbox, memory and instruction limits | Implemented, unit tested |
| Hot reload (explicit and marker-file) | Implemented, unit tested |
| Native C ABI v1 and SDK headers | Implemented; layout checked against the C header |
| Native package init/shutdown (`security.allow_native_packages`) | Lifecycle tested with a mock loader; Windows loader ran on Windows x64 with the example DLL; in-game load not tested |
| CLI: doctor, mods, pack, install, create | Implemented; smoke tested |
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
- [docs/MOD_AUTHOR_GUIDE.md](docs/MOD_AUTHOR_GUIDE.md): package format and examples
- [docs/ATTACHMENTS_MOD.md](docs/ATTACHMENTS_MOD.md): design for the Bolt-On attachments mod
- [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md): what is real, blocked or missing
- [docs/SECURITY.md](docs/SECURITY.md): trust model and limits
- [docs/TEST_REPORT.md](docs/TEST_REPORT.md): tests, benchmarks, what was not run
- [PROGRESS.md](PROGRESS.md): milestone state and next steps

## Licence

GPL-3.0-or-later, matching upstream LarpCity. See [LICENSE](LICENSE).
