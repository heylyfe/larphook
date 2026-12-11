# Upstream analysis: LarpCity v1.3.1-amd-rc.4

Source: `https://git.larpcity.xyz/larpcity/larp` (mirror `github.com/larpcity/larp`),
tag `v1.3.1-amd-rc.4`.

Verified in this session:

```text
git clone --depth 1 --branch v1.3.1-amd-rc.4 https://git.larpcity.xyz/larpcity/larp.git
git rev-parse HEAD  -> 2554c234e05ef6e748407c03727e47ebd8eebe6f
```

That matches the expected prefix `2554c234e0`. The earlier handoff only saw the
short SHA; the full hash is now confirmed.

All line numbers below are from that tree. This document records behaviour, not
addresses: no game offset, signature or native ID is claimed anywhere.

## Decision

Use the existing `mods\` loader. `LarpHook.dll` is an ordinary mod DLL; there is
no proxy DLL, no patched `larp.exe` and no second loader. Upstream `AGENTS.md`
lists "game mods" as an explicit non-goal for pull requests, so this project does
not send an upstream patch and does not ask upstream to add hooks.

Consequence: a native mod receives **no callbacks**. The framework therefore
provides real, tested services (Lua, timers, events, storage, packages) and
reports every game capability as unavailable.

## Findings

| # | Area | Location | Behaviour | Thread | Verdict |
|---|---|---|---|---|---|
| 1 | Mod trigger | `apps/larp/src/main.rs:292` `let host = execute.then(host_name::apply);` | Mods load only with the `run --execute` command. | Main thread | Verified |
| 2 | Load call | `main.rs:301-303` `advisor::check(..); mods::load_all(host);` | Runs after the host name is set and before `run::run` starts the title. | Main thread | Verified |
| 3 | Loader order | `apps/larp/src/mods.rs:497` `load_all` | `load_mfg`, `note_fg_tools`, `load_winmm`, `load_mods`, then the host-name guard is dropped. | Main thread | Verified |
| 4 | Folders | `mods.rs:439-454` `load_mods` | Scans `<root>\mods`, `<exe-dir>\mods` and `%LOCALAPPDATA%\larp\mods` for `.dll` and `.asi`; subfolders are not scanned; file names are deduplicated across folders. | Main thread | Verified |
| 5 | Kill switch | `mods.rs:440` | `LARP_NO_MODS=1` returns before any folder is read. | Main thread | Preserved |
| 6 | Load | `mods.rs:26-39` `load_library` | `LoadLibraryW` on the full path; failure returns the Windows error code. | Main thread, loader lock inside the call | Verified |
| 7 | ViceHook | `mods.rs:355` `ASI_HOSTS`, `mods.rs:386` `load_folders` | `.asi` files beside a loaded `ViceHook.dll` are left to ViceHook; the DLL itself still loads. Duplicate host names are skipped. | Main thread | Preserved; LarpHook is a `.dll` in `mods\`, so this path does not apply |
| 8 | Mod lifecycle | none | No init, frame, world or shutdown callback exists for mods. Only `DllMain` runs. | n/a | **Blocker** |
| 9 | Logging | `crates/larp-core/src/logging.rs:63` `init` | Upstream writes `play.log`. | n/a | Not reused; LarpHook writes `larphook.log` |
| 10 | Graphics | `crates/larp-gpu/src/host.rs` | Present and submit paths exist in the host, but nothing exposes them to a mod. | Render thread | Not used |
| 11 | Input | `crates/larp-hle/src/modules/gameinput.rs` | The game's input module is translated in-process; no mod-facing interface. | Game thread | Not used |
| 12 | Config | `crates/larp-core/src/config.rs` | Upstream reads `settings.ini` and `options.ini`; `config.toml` belongs to LarpHook only. | n/a | Not used |
| 13 | Build info | `apps/larp/src/build.rs` | Exports two D3D12 agility data symbols. No version export for mods. | n/a | Fingerprint the executable instead |

## What this means for integration

1. **Startup is real.** `LarpHook.dll` is loaded by upstream; the DLL can start
   its own thread and run the full framework.
2. **Game state is not reachable.** No frame tick, world epoch, player pointer
   or input queue is published. Any adapter that used guessed offsets would
   violate the project rules, so none exists.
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
  in a mod can hang the process; LarpHook only starts a thread in `DllMain`.
- `LoadLibraryW` never unloads. Native hot unloading stays unsupported.
- The loader sorts by file name; a `mods\` plugin that expects an earlier mod
  must retry. A native package in `packages/` is loaded by LarpHook instead and
  receives init and shutdown.
