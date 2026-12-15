# Upstream analysis: LarpCity v1.3.1

Source of truth: `https://git.larpcity.xyz/larpcity/larp` (the GitHub
`larpcity/larp` repository is a read-only mirror).

Verified on 2026-12-15 from public source and docs only:

| Ref | Commit | Note |
|---|---|---|
| tag `v1.3.1` | `354ae05c07240474a31cff0fe77d8512199324a9` | current stable release line |
| branch `release/v1.3.1` | `01a5913403c77f5f86823079791e963f92998daf` | 11 Dec 2026; the loader code is unchanged for mods |
| branch `main` | `93e415bab4cab031070f6c8b55096b6bdad54130` | 15 Dec 2026; same `LoadLibraryW` path |

Line numbers are not quoted here because they move between releases. The
functions named below are the stable references. This document records
behaviour, not addresses: no game offset, signature or native ID is claimed
anywhere.

## Decision

Use the existing `mods\` loader. `larphook.dll` is an ordinary mod DLL; there
is no proxy DLL, no patched `larp.exe` and no second loader. Upstream
`AGENTS.md` lists "game mods" as an explicit non-goal for pull requests, so
this project does not send an upstream patch and does not ask upstream to add
hooks.

Consequence: a native mod receives **no callbacks**. The framework therefore
provides real, tested services (Lua, timers, events, storage, packages) and
reports every game capability as unavailable.

## Findings (verified in `apps/larp/src/mods.rs` and `main.rs`)

| # | Area | Function / file | Behaviour |
|---|---|---|---|
| 1 | Mod trigger | `main.rs`, `Command::Run` | `mods::load_all(host)` runs when the command is `run ... --execute`; the usual launchers use that path. Without `--execute` no mods are loaded. |
| 2 | Load order | `mods::load_all` | Loads MFG Unlocker, notes frame-generation tools, loads `winmm.dll`, then calls `mods::load_mods`. |
| 3 | Folders | `mods::load_mods` | Scans `<larp-root>\mods`, `<exe-dir>\mods` (usually `Larp\bin\mods`) and `%LOCALAPPDATA%\larp\mods` for files ending in `.dll` or `.asi`. Subfolders are not scanned. File names are deduplicated by lower-case name in that order. |
| 4 | Kill switch | `mods::load_mods` | `LARP_NO_MODS=1` returns before any folder is read. |
| 5 | Load call | `mods::load_library` | Calls `LoadLibraryW` on the full path of each file. A failure logs the Windows error code and returns the error. It does **not** call `GetProcAddress` and expects **no export**. Only `DllMain` runs. |
| 6 | Export requirement | none | `larphook.dll` needs no exported init function. `LarpHook_GetAPI` is an optional extra for other native plugins that want the LarpHook C ABI. |
| 7 | ViceHook | `ASI_HOSTS`, `mods::load_folders` | `.asi` files beside a loaded `ViceHook.dll` are left to ViceHook. A `.dll` such as `larphook.dll` is loaded by LarpCity itself. |
| 8 | Mod lifecycle | none | No init, frame, shutdown, draw, audio, prompt, input or game-state callback exists for mods. `docs/controls-and-input.md` section 4 ("Native `mods\` Loader") confirms the same. |
| 9 | Logging | `crates/larp-core/src/logging.rs` | Upstream writes `play.log`; LarpHook writes its own `larphook.log`. |
| 10 | Graphics | `crates/larp-gpu` | Present and submit paths exist in the host, but nothing exposes them to a mod. |
| 11 | Input | `crates/larp-hle/src/modules/gameinput.rs` | No mod-facing input interface. |
| 12 | Config | `crates/larp-core/src/config.rs` | Upstream reads `settings.ini` and `options.ini`; `config.toml` belongs to LarpHook only. |
| 13 | Build info | `apps/larp/Cargo.toml` / `build.rs` | No release export for mods. LarpHook reads the version resource of `bin\larp.exe` and otherwise hashes the executable. |

## What this means for integration

1. **Startup is real.** `larphook.dll` is loaded by LarpCity with
   `LoadLibraryW`; `DllMain` starts the runtime on its own thread and the
   runtime uses `Larp\mods\LarpHook` derived from the module handle Windows
   gives to `DllMain`, never from the working directory. A DLL in
   `Larp\bin\mods` maps to the same folder, and a second copy starts no second
   runtime. If a folder or the log cannot be written, the DLL still loads and
   writes nothing outside the mods folder.
2. **Game state is not reachable.** No frame tick, draw, audio, prompt, world
   epoch, player pointer or input queue is published. Any adapter that used
   guessed offsets would violate the project rules, so none exists.
3. **Anything that needs a frame hook stays blocked**, including an in-game
   overlay, FPS metrics, camera tools and entity handles.

## Process for a future adapter

When a verified integration point exists (for example an upstream-signed
callback or a documented host interface):

1. Record the exact upstream commit and the interface's definition.
2. Add a new adapter crate version; do not edit the old adapter's assumptions.
3. Add its release and executable hash to `compatibility.toml`, with only the
   capabilities the interface really provides.
4. Write a failure test: unknown build must keep every game capability off.
5. Run the compatibility scenarios in `docs/COMPATIBILITY.md` on hardware.

## Loader risks that remain

- Native mods are trusted code with the game's privileges. Loader-lock mistakes
  in a mod can hang the process; LarpHook only starts a thread in `DllMain` and
  catches a panic in that thread.
- `LoadLibraryW` never unloads. Native hot unloading stays unsupported.
- The loader sorts by file name; a `mods\` plugin that expects an earlier mod
  must retry. A native package in `packages/` is loaded by LarpHook instead and
  receives init and shutdown.
- `LARP_NO_MODS=1` disables every mod, including LarpHook.
