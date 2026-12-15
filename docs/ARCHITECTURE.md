# Architecture

## Crates

| Crate | Purpose |
|---|---|
| `larphook-core` | Errors, config, logging, capabilities, lifecycle, paths, build fingerprint, C ABI layout |
| `larphook-events` | Typed event bus with ordering, isolation and bounded queues |
| `larphook-scheduler` | Timers, budgets, cancellation, deferred game commands |
| `larphook-packages` | `mod.toml`, dependency resolution, `.larpmod` validation and install |
| `larphook-host` | `GameHost` trait, lifecycle guard, `MockHost`, `DetachedHost` |
| `larphook-lua` | Lua 5.4 states, sandbox, limits, `Larp.*` API |
| `larphook-diagnostics` | Session record, recovery, diagnostic ZIP |
| `larphook-runtime` | Startup sequence, package loading, script pump, ABI state |
| `larphook-win` | `kernel32` glue: module paths, `DisableThreadLibraryCalls` |
| `larphook-dll` | The `larphook.dll` cdylib: `DllMain`, `LarpHook_GetAPI` |
| `larphook-cli` | `larphook-cli.exe` |

## Threads

```text
Game main thread            LarpHook init thread (detached)
  LoadLibraryW(mods)  --->   DllMain returns
                             runtime::start_from_dll
                               startup sequence
                               loop: tick, sleep 2 ms
                               on DLL_PROCESS_DETACH: set stop flag;
                               on process exit append "shutdown" line

LarpCity gives the DLL no callbacks. The init thread never enters the game
thread; every game operation is refused by `DetachedHost`.
```

- Everything Lua, timers and packages run on the init thread. The game thread is
  never entered, so no thread-affinity rule can be broken by a script.
- `DllMain` does three things only: disable thread notifications, start the
  thread, and on detach set the stop flag. When Windows says the process is
  terminating, detach also tries to append a final `shutdown` line to the log
  inside the LarpHook folder. That append takes no logger lock and ignores any
  error, so it never blocks or fails the game exit. `DllMain` always returns
  `TRUE`. A panic in the startup thread is caught and logged so it cannot end
  the game process.
- The DLL gets its own path from the module handle Windows gives to `DllMain`.
  It never uses the current working directory or `argv[0]`, so spaces in the
  path and a launcher in another folder are safe.
- The DLL derives `<Larp>` from that path (`Larp\mods\larphook.dll` or
  `Larp\bin\mods\larphook.dll`) and uses `Larp\mods\LarpHook` for all files.
  A DLL in `Larp\bin\mods` maps back to `Larp\mods\LarpHook`.
- One named mutex per Larp folder and process lets only one copy start the
  runtime. A second copy of the DLL returns without starting a second runtime.
- Folder creation, the log and `session.json` are best effort. If one cannot
  be written, startup logs a warning when it can and still loads packages.
  There is no fallback outside the LarpHook folder.
- The ABI statics are set before any plugin can resolve `LarpHook_GetAPI`.

## Startup sequence

```text
ensure directories
  load config (corrupt file quarantined, defaults used)
  open logger with rotation
  install diagnostic logger handle
  write the loader "loaded" line (version, DLL path, process path, time)
  build fingerprint + capability set from the host adapter
  begin session record (previous unclean session reported)
  load compatibility.toml, intersect capabilities
  build scheduler, event bus, script host
  discover packages -> validate manifests -> permissions -> resolve graph
  load Lua mods in dependency order
  dispatch framework.ready, then mod.enabled per mod
```

Any single package failure is recorded and skipped; the rest continue. A
failure to write the log, a folder or `session.json` does not stop startup:
the runtime continues without that file. A failure before the script host
exists returns a diagnostic and no runtime, unless it is only a write error.

## Loader proof in the log

When the DLL starts the runtime, the first line of that run is:

```text
[time] [INFO ] [loader] loaded: LarpHook <version> | dll <full DLL path> | process <full process path> | time <time>
```

The DLL path comes from the module handle Windows gave to `DllMain`. The
process path comes from `GetModuleFileNameW(NULL, ...)`. The line is written
even when the configured log level hides INFO. The runtime ends a clean stop
with a final `shutdown` line; on process termination `DllMain` appends the same
line directly without the logger lock. `larphook-cli doctor` reads the newest
`loaded` line and prints its facts as one `last load` line.

## Event bus

- Subscriptions are delivered in registration order (numeric handle).
- A callback list is snapshotted under a short lock; no lock is held while a
  callback runs. Subscribing or unsubscribing inside a callback is safe.
- Panics and `Err` returns are contained per subscriber and counted.
- A re-entrant dispatch is queued (bounded) and drained by the outer dispatch.
- `unsubscribe_owner` removes everything for a mod on unload.
- Lua callbacks never run inside the bus: they are queued to the script thread
  through a bounded channel, so a slow script cannot hold the bus.

## Scheduler

- Time is a caller-supplied `now_ms`; tests are deterministic.
- One-shot and repeating timers; cancellation by handle or by owner.
- Missed intervals are coalesced (one run, then one full interval later).
- Per-tick job cap and a time budget; unrun work stays due.
- Timer errors carry the owner so the runtime can quarantine a mod.
- No sleeps and no threads inside the scheduler.

## Lua isolation

Per mod: separate `Lua` state, separate globals, separate data folder, separate
subscription map, separate timer tokens, separate error counter.

Removed: `io`, `package`, `debug`, `dofile`, `loadfile`, `load`, `require`,
`collectgarbage`, `os.execute/exit/remove/rename/tmpname/setlocale/getenv`.
Kept: base, `string`, `table`, `math`, `utf8`, `coroutine`, `os.time/clock/date`.

Limits: memory limit at state creation, instruction hook on every 500 VM
instructions with a per-call budget, per-mod caps on timers and subscriptions.

Lua is **not** a security boundary. A determined script can still consume the
whole budget every tick; the runtime quarantines repeated errors, and the user
can start in safe mode.

## Hot reload

```text
build new state -> run entry -> flush its timers
  swap into the slots
  unload old state: cancel timers, unsubscribe owner, free registry values
```

- A compile or entry-time failure returns an error and the old state keeps
  running untouched.
- Reload removes the old callbacks, so repeated reloads cannot duplicate them.
- Explicit: `Runtime::reload(id)`.
- Development mode: a `.reload-<id>` marker in `packages/` is polled at most
  four times a second. No file watcher is used, so nothing spins while idle.

## Native ABI

`LarpHook_GetAPI` returns a process-lifetime `LarpHookAPI` v1: `abi_version`,
`struct_size`, `log`, `has_capability`, `version`. Layout is pinned by a Rust
test and a C static-assert test. Native plugins are trusted code.

LarpHook loads native packages from `packages/` itself when
`security.allow_native_packages = true`: `LoadLibraryW`, then
`LarpHook_PluginInit(api)`. At clean shutdown it calls
`LarpHook_PluginShutdown` in reverse load order and leaves the DLL loaded.
The loader sits behind a `NativePluginLoader` trait so Linux tests use a mock.
The loader ran on Windows x64 with the example DLL; loading inside the game is
not tested. The built `larphook.dll` is loaded with `LoadLibraryW` in Windows CI
to prove runtime startup and package loading in a normal process, from another
working directory with a space, with blocked log and cache folders, with a
second copy in `Larp\bin\mods` that must not start a second runtime, with the
loader `loaded` line facts, and with a child process that exits and leaves a
final `shutdown` line.

## Deliberate non-features

No proxy DLL, no executable replacement, no second loader, no memory scanning,
no guessed offsets, no overlay hook, no admin requirement, no antivirus
changes, no network access.
