# LarpHook

A mod loader for LarpCity. `larphook.dll` is an ordinary native mod: LarpCity's
`mods\` loader calls `LoadLibraryW` on every `.dll` and `.asi` it finds there at
startup, and that starts the LarpHook runtime inside the game process. The
runtime discovers and starts the installed packages in
`Larp\mods\LarpHook\packages\`, runs Lua 5.4 mods in a sandbox with per-mod
limits, writes a log file, and exposes a versioned C ABI for native packages.

LarpCity gives mods **no callbacks yet**: no draw, audio, prompt, frame, input
or game-state interface. The loader runs safely without them, and those
features are marked "not available" in the docs and refused by the API.

The Windows CI job loads the built `larphook.dll` with `LoadLibraryW` in a
normal Windows process and proves startup, package discovery, a Lua mod load,
`framework.ready`, timer ticks and the log file. It also loads the DLL from a
process with a different working directory that has a space in its path, checks
that two copies start the runtime only once, and checks that a blocked log
folder still lets the DLL and its packages load. **Not yet run inside the real
game from this repository**: this project has no game copy and never launches
the game. Read [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) before you
believe any claim about the game.

## The Bolt-On mod

The gun-attachments mod, its loadout editor and its Blender models now live
in their own repository: `heylyfe/larphook-bolt-on`. This repository is the
loader only. The small samples in `examples/` and `samples/` stay here for
tests.

## What works today

| Area | State |
|---|---|
| Loading `larphook.dll` through `Larp\mods` | Implemented. LarpCity v1.3.1 loads `.dll`/`.asi` from `Larp\mods`, `Larp\bin\mods` and `%LOCALAPPDATA%\larp\mods` with `LoadLibraryW`; no export is needed, only `DllMain`. The DLL finds its own folder from the module handle Windows gives to `DllMain`, so the log and packages work from any working directory and with spaces in the path. A read-only folder still loads the DLL and its packages, and a second copy starts no second runtime. Windows CI checks all of this with `LoadLibraryW`. In-game run not done here |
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
| Native package init/shutdown (`security.allow_native_packages`) | Lifecycle tested with a mock loader and a real Windows DLL; in-game load not tested |
| CLI: doctor, logs, mods, pack, install, uninstall, disable/enable, trust, create, new, run, mock, verify-executable | Implemented; Windows CI runs doctor, install, ls, run and mock end to end |
| Headless mod runner (`larphook-cli run`, fast deterministic clock) | Implemented, integration tested; no game hooks, null backends |
| Mod scaffold (`larphook-cli new`) | Implemented, unit tested; the result packs, signs, loads and unloads |
| Game callbacks: draw, audio, prompt, frame, input, game state | Not available: LarpCity gives mods no callbacks yet. Calls are refused or recorded and do nothing |
| In-game overlay / UI | Not implemented: no verified render hook |
| Player, camera, world, entity APIs | Not available: no verified game interface |

Full detail: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md).

## Install in LarpCity (Windows, PowerShell only)

No bash, WSL, Git Bash or MSYS is needed. LarpCity only loads mods on its
`run --execute` path, and `LARP_NO_MODS=1` still disables every mod.

```text
Larp\
  bin\larp.exe
  mods\
    larphook.dll
    LarpHook\
      config.toml
      compatibility.toml
      packages\
        example.hello-world\
      data\
      logs\larphook.log
      cache\
```

Build the DLL first with the one-step command:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

Or use the release zip, which holds `larphook.dll`, `larphook-cli.exe`,
`install.ps1`, `uninstall.ps1`, `LarpHook\config.toml`,
`LarpHook\compatibility.toml`, the docs and the samples.

Close LarpCity, then install from the repository root:

```powershell
powershell -ExecutionPolicy Bypass -File tools\install.ps1 -LarpRoot "C:\Larp"
```

`install.ps1` refuses while `larp.exe` runs, backs up replaced files, never
touches other mods or game files, and records every path it wrote for
`uninstall.ps1`. The release zip has the same helper at its root; run
`powershell -ExecutionPolicy Bypass -File .\install.ps1 -LarpRoot "C:\Larp"`
from the folder where you unpacked it.

Copy a mod folder into `Larp\mods\LarpHook\packages\` (for example
`samples\event-loop`), then check and start:

```powershell
.\package\tools\larphook-cli.exe --root C:\Larp doctor
.\package\tools\larphook-cli.exe --root C:\Larp logs --tail 50
```

Start LarpCity through its normal `run --execute` launcher. The log is
`Larp\mods\LarpHook\logs\larphook.log`.

`larphook.dll` finds its own folder from the module handle Windows passes to
`DllMain`. It never uses the current working directory or `argv[0]`. This
means the log and `Larp\mods\LarpHook\packages` work when the game starts from
a launcher in another folder, or when the install path holds spaces.

If the log file or a LarpHook folder cannot be written, the DLL still loads
and `DllMain` still returns `TRUE`. Packages that can be read still load. The
DLL does not fall back to the working directory or the temp folder, so it
never writes outside the mods folder.

The first line of each run in `larphook.log` is a `loaded` line. It gives the
loader version, the full DLL path, the full process path and the time. This
line is written at every log level. At process exit the loader tries to append
a final `shutdown` line. That last line is skipped when the log cannot be
written or Windows does not give the loader a safe moment.

`larphook-cli --root C:\Larp doctor` reads the newest `loaded` line from the
log and prints it as one `last load` line with the same facts. That shows
which DLL and which `larp.exe` the loader last saw.

A DLL placed in `Larp\bin\mods` maps back to the same `Larp\mods\LarpHook`
folder. If both `Larp\mods\larphook.dll` and `Larp\bin\mods\larphook.dll` are
loaded, the runtime starts only once. A DLL in `%LOCALAPPDATA%\larp\mods` uses
`%LOCALAPPDATA%\larp\mods\LarpHook`; pass `--root "$env:LOCALAPPDATA%\larp"` to
the CLI for that copy. Never copy while the game is running, and never edit
game files.

## Build

Windows x64 with the pinned toolchain and the MSVC build tools:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`build.ps1` runs `cargo fmt --all -- --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo test --workspace` and the release build,
then copies the outputs to `package\mods` and `package\tools` and writes
`SHA256SUMS.txt`. It works in Windows PowerShell 5.1 with no other shell.
Speed it up with `-SkipTests`.

The raw Cargo commands are the same everywhere:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p larphook-dll
cargo test --workspace
cargo build --workspace --release -p larphook-dll -p larphook-cli
```

On Linux the same commands build and test every crate. The Lua runtime is
compiled from source by `mlua`, so the MSVC C++ tools are required on Windows.

Build the release zip on Windows:

```powershell
powershell -ExecutionPolicy Bypass -File tools\package.ps1 -OutDir dist
```

Run the Windows end-to-end check (PowerShell only, fake Larp folder in a
temporary directory, never starts the game):

```powershell
powershell -ExecutionPolicy Bypass -File tools\e2e.ps1
```

## Documentation

- [docs/UPSTREAM_ANALYSIS.md](docs/UPSTREAM_ANALYSIS.md): what LarpCity v1.3.1 does, with source references
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): crates, threads, startup sequence
- [docs/API_REFERENCE.md](docs/API_REFERENCE.md): Lua API and C ABI
- [docs/MOD_AUTHORS.md](docs/MOD_AUTHORS.md): short guide for mod authors
- [docs/MOD_AUTHOR_GUIDE.md](docs/MOD_AUTHOR_GUIDE.md): package format and examples
- [docs/MOCK.md](docs/MOCK.md): the stand-in game for testing mods
- [docs/TESTING_YOUR_MOD.md](docs/TESTING_YOUR_MOD.md): checks without the game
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
