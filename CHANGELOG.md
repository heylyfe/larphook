# Changelog

## 0.5.0 — 2026-12-12

### Added

- Windows first: the loader DLL is now `larphook.dll`. LarpCity `v1.3.1`
  loads it from `Larp\mods\` (also `Larp\bin\mods\` and
  `%LOCALAPPDATA%\larp\mods`) with `LoadLibraryW` and needs no export, only
  `DllMain`. A DLL in `Larp\bin\mods\` maps back to `Larp\mods\LarpHook`.
  The shipped `compatibility.toml` now names `v1.3.1` and `adapter_version`
  `0.5.0` so the version check can match this build.
- Windows test that loads the built `larphook.dll` with `LoadLibraryW` in a
  normal Windows process and checks runtime startup, package discovery in
  `mods\LarpHook\packages`, `framework.ready`, timer ticks and the log file.
- `build.ps1` at the repository root: one-step Windows build (format, clippy,
  tests, release DLL and CLI) with Windows PowerShell 5.1 and no bash.
- `tools\e2e.ps1`: PowerShell-only end-to-end check of `install.ps1`,
  `doctor`, `install`, `ls`, `run` and `mock` against a temporary Larp folder.
  The Windows CI job runs on `windows-latest` with no bash and also builds and
  tests the native example DLL.
- Release zip now includes the `LarpHook` config files and the install and
  uninstall scripts, with PowerShell-only player steps.

### Fixed

- PowerShell scripts no longer use `Path.GetRelativePath` or
  `-Encoding utf8NoBOM`, which fail in Windows PowerShell 5.1 on a stock
  Windows 10/11 PC.
- The startup thread catches a panic and writes it to the log instead of
  losing the message.
- Docs use PowerShell commands only, with no Unix line continuations, and say
  clearly that LarpCity gives mods no draw, audio, prompt, frame, input or
  game-state callbacks yet.

### Security

- Hardened every file a stranger can write. Each refusal is one sentence and
  happens before a byte is written:
  - `.larpmod` entry names: path escapes, absolute paths, drive letters,
    backslashes and symbolic links were already refused. Duplicate names
    (compared without case), a file used as a folder, an entry inside another
    file, a part that ends with a dot or a space, a Windows device name and a
    path over 512 bytes are now refused too.
  - A `mod.toml` over 32 KiB, with a NUL byte or with brackets nested deeper
    than 32 is refused before the TOML parser runs. The manifest also caps the
    author (200), entry (260), version range (200) and each dependency table
    (64 entries).
  - `signature.toml` is capped at 1 MiB and 4,096 files, every signed path must
    stay inside the package, every hash must be 64 hex digits and no path may
    appear twice. Verification uses a map, so a hostile block with thousands of
    entries cannot make it quadratic.
  - `trusted-keys.toml` is capped at 1 MiB and 256 keys, each with a valid
    32-byte key and a unique key id.
  - `compatibility.toml` and `config.toml` are read with a 64 KiB cap, and
    `compatibility.toml` caps its build fields and capability flags.
  - `Larp.Assets.read` refuses a symbolic link and a name over 512 bytes.
  - Every limit is stated in `docs/SECURITY.md`.
- `crates/larphook-fuzz`: two seeded fuzz targets, one for the package reader
  and one for the manifest parser. `cargo test` runs a fixed list of 15 package
  inputs and 11 manifest inputs plus a one-second mutation run of each target,
  so every CI run covers them. `fuzz_package` and `fuzz_manifest` run the same
  code for longer. No new toolchain.
- `docs/SAFETY.md`: all 58 unsafe occurrences, one line each, with the rule used
  to count them. `cargo test -p larphook-core --test safety` fails when the
  count changes without that file. The audit found no block that could be
  removed: each one crosses the Win32 or C ABI or calls a function pointer.
- Supply check: `cargo test -p larphook-packages --test supply` fails on an
  unlisted duplicate crate version, a licence with no permissive choice and an
  open advisory for a locked crate. The policy is in
  `tools/supply-policy.toml` and `tools/advisories.toml`; the reasons for the
  four duplicate pairs and the seven reviewed advisories are in
  `docs/SUPPLY.md`.

### Changed

- Workspace version 0.5.0.

## 0.4.0 — 2026-12-12

### Added

- `larphook-cli run --root <folder> [--mod <id>] [--seconds <n>]
  [--event <name> [--payload <json>]] [--reload <file>]`: a headless host that
  uses the real load path and the null backends. It accepts one mod folder, a
  folder of mods or a Larp folder, copies the mods into a temporary layout so
  nothing in the source is touched, and prints one line per load, event, log
  line, refusal and unload. Exit codes: 0 clean, 1 a mod was refused, 2 a Lua
  error, 3 a panic was caught.
- The headless clock is deterministic: `Runtime::tick` already takes the time
  from its caller, so `run` adds 100 ms of mod time per step and runs the steps
  back to back. A 5 second timer fires many times in a moment, no wall clock is
  read for mod time, log timestamps are dropped and the temporary path is
  replaced by `.`, so two identical runs print identical lines. The output says
  the clock is fast.
- `--simulate-panic <id>` loads a stand-in native plugin that panics in
  `LarpHook_PluginInit`, so the panic guard and exit code 3 can be checked on
  any platform without a Windows build.
- `docs/TESTING_YOUR_MOD.md`: how to run a mod folder, every exit code, how to
  fire an event, how to try hot reload, and what only the game can show.

### Changed

- Workspace version 0.4.0, because `run` is a new command.

## 0.3.0 — 2026-12-12

### Added

- `larphook-cli new <mod-id> --dir <folder>` writes a ready Lua mod: a
  `mod.toml`, a `main.lua` with one event handler, one timer and a clean
  unload, and a `README.md` with a tests note. It refuses an invalid id, an id
  that is already installed and a target folder that holds files, and it never
  overwrites a file. `mods pack` and `mods sign` work on the result with no
  edits, and a test loads it, runs it and unloads it with the null backends.
- `docs/PERFORMANCE.md`: measured numbers for one script call from Rust into
  Lua, one event dispatch to ten listeners, a thousand timers in the wheel and
  storage get/set, with the machine, the build and what each number includes.
- `tools/package.ps1` and a `Package` workflow: a zip for a release holds the
  Windows x64 loader and CLI, `docs/`, the three samples and a plain
  `README.txt` that says what the loader is, that it does not work with the
  game yet and how to run `doctor`. The script prints the size and SHA-256, and
  the workflow attaches the zip to a published release.
- Hot reload for Lua packages: set `hot_reload = true` in `compatibility.toml`
  and a change inside a running package reloads that one package 300 ms after
  the writes stop. Other packages keep running with their timers and storage;
  `Larp.Storage` and `Larp.Config` values survive the reload. A refused new
  version (broken `mod.toml`, Lua error, permission the settings do not allow)
  leaves the old version running, logs one line with the reason, and is not
  tried again until a file changes. Off by default, because a reload restarts
  the mod.
- Log rotation from `compatibility.toml`: `[logging] max_file_size_mb = 4` and
  `retained_files = 3`, so at most four files stay and a long session cannot
  fill the disk. `larphook-cli doctor` reports the log path, its size and the
  rotation in effect. New command `larphook-cli logs --tail 50` prints the end
  of the newest log and the paths of the older files.
- `larphook-cli doctor --root <Larp>` now prints one read-only report: the game
  folder, the executable, its hash against the pinned value, the loader build,
  `compatibility.toml` and what it sets, every package with its version,
  signature, trust state and permissions, the trust store, and the last five
  log lines. Every line says `OK`, `WARN` or `FAIL`; a warning or failure ends
  with `To fix: ...`. It never writes a file and never starts the game. A
  permission a package asks for but `compatibility.toml` does not allow is a
  `FAIL` that names both files.
- Readable load refusals: each one is one sentence with the mod name, the file,
  the reason and `To fix: ...`, followed by the error code in the log. Covers a
  broken `mod.toml`, signatures under `require`, native and network
  permissions, missing and conflicting dependencies, cycles, missing entries
  and native load or init failures. TOML errors are flattened to one line, and
  no refusal contains Rust debug output.
- `samples/`: three small mods. `settings-menu` uses `Larp.Config` defaults and
  `Larp.Storage`; `event-loop` uses one event and one timer with a clean
  `Larp.OnUnload`; `asset-permission` declares `assets = true` and reads a
  shipped file. Each is loaded, reloaded and unloaded by
  `crates/larphook-runtime/tests/samples.rs`.
- `docs/MOD_AUTHORS.md`: a short guide to the folder layout, `mod.toml`,
  permissions, the Lua API, testing with the recording backends, packing and
  signing, and what the game still does not allow.
- Package signing: an ed25519 `signature.toml` inside a `.larpmod` archive or a
  package folder covers the path and SHA-256 of every shipped file, so a
  changed, added or missing file breaks it. New commands
  `larphook-cli mods keygen`, `mods sign <file>`, `mods verify <file>` and
  `mods trust <public-key-file>`, plus a `trusted-keys.toml` store in the
  LarpHook folder. `compatibility.toml` gains
  `signature = "off" | "warn" | "require"` (default `warn`); `require`
  refuses an untrusted package and `warn` logs one line. Unsigned packages
  stay readable. A signature proves who made a package, not that its code is
  safe.
- Executable hash pinning: `compatibility.toml` now reads the SHA-256 of
  `bin/larp.exe` in 64 KiB chunks and compares it with
  `[build] executable_sha256`. A new `exe_hash = "off" | "warn" | "require"`
  setting (default `warn`) decides the result: `off` skips the check, `warn`
  logs one line and starts, `require` refuses a different hash with
  `INCOMPATIBLE_BUILD`. A missing file always only warns. New command
  `larphook-cli verify-executable` prints the real hash to paste in.
- Native plugin panic guard: `LarpHook_PluginInit` and
  `LarpHook_PluginShutdown` run inside a panic guard. A panicking plugin is
  caught, logged once with its id, marked failed and never called again, so the
  other mods keep running. This is a guard, not a sandbox: an illegal
  instruction or a hard fault still kills the process.
- Hot reload now uses a real file watcher (`notify`) in development mode:
  saving a file reloads its mod after 150 ms of quiet, a burst of writes is one
  reload, and deleting a package folder unloads its mod. Marker polling stays
  as the fallback when a watcher cannot start.

- `Larp.Audio`: `play(name, opts)`, `stop(handle)`, `setMasterVolume(volume)` and
  `masterVolume()`. It needs `audio = true` in `mod.toml` (default off) and the
  `audio` capability, and it reuses the `Larp.Assets` name rules. A new
  `larphook_host::AudioHost` trait backs it; the only backend is `NullAudio`,
  which plays nothing and records calls. Real playback needs a game host.
- `Larp.UI.prompt`, `Larp.UI.prompts` and `Larp.UI.removePrompt`: interaction
  prompts with a label, a distance and an `on_activate` callback. They need
  `"ui.prompts" = true` in `mod.toml` (default off) and the `ui.prompts`
  capability. `larphook_host::UiHost` backs it; the only backend is `NullUi`,
  which draws nothing and records prompts. Activation callbacks run in the
  sandbox, and unloading a mod removes its prompts.
- `docs/MOD_LOADER_ROADMAP.md`: every loader job, its state, the files it
  touches and whether it needs the game.
- `Larp.Assets`: `read(name)` and `size(name)` read a file the package ships,
  such as a `.glb` model. It needs `assets = true` in `mod.toml` and is off by
  default. Names resolve with `safe_join`, so `..`, absolute paths, drive
  letters and backslashes are refused. Failures return `nil, "CODE: reason"`.
  Reading a file does not draw it; there is still no model or render API.
- Config watch in development mode: a changed `config.toml` reloads that mod
  within about 250 ms, so `Larp.Config` edits apply without a restart. The bytes
  are compared, so an unchanged save does nothing.
- `Larp.OnUnload(callback)`: one cleanup callback per mod. It runs at a hot
  reload, a quarantine unload and a clean exit, before the mod's timers and
  subscriptions are removed. A failing callback is logged and does not stop the
  unload.

### Changed

- Event dispatch uses a per-event index and a reused snapshot buffer instead
  of scanning every subscriber and allocating on each dispatch. The API is
  unchanged.
- The workspace version is now 0.3.0.
- Hot reload is now controlled by `hot_reload` in `compatibility.toml` instead
  of `framework.development_mode`, so one file decides it and the default is
  off. The debounce before a reload is 300 ms.
- The Bolt-On mod, its loadout editor and its Blender models moved to the
  `heylyfe/larphook-bolt-on` repository. This repository is the loader only.
  `crates/larphook-runtime/tests/sample_mod.rs` now covers package loading with
  the shipped `hello-world` and `camera-tools` samples.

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
