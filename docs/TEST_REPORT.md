# Test report

Date: 2026-12-12. Environment: Linux x64 container (Intel Xeon Platinum 8488C,
2 vCPU, 3 GB RAM), Rust 1.98.1, no game and no GPU.

## Automated tests

```text
cargo test --workspace
298 passed, 0 failed (9 ignored benchmarks)
```

| Crate | Tests |
|---|---|
| `larphook-core` (unit, includes 6 text guards) | 61 |
| `larphook-core` (unsafe count guard) | 2 |
| `larphook-events` | 9 |
| `larphook-scheduler` | 9 |
| `larphook-packages` (unit) | 32 |
| `larphook-packages` (signing) | 17 |
| `larphook-packages` (hostile input) | 20 |
| `larphook-packages` (supply policy) | 4 |
| `larphook-host` | 21 |
| `larphook-lua` | 32 |
| `larphook-diagnostics` | 3 |
| `larphook-runtime` (unit) | 15 |
| `larphook-runtime` (assets, config reload, unload, sample) | 8 |
| `larphook-runtime` (signature policy) | 7 |
| `larphook-runtime` (file watcher) | 4 |
| `larphook-runtime` (examples) | 5 |
| `larphook-runtime` (executable hash) | 5 |
| `larphook-runtime` (native panic guard) | 1 |
| `larphook-runtime` (native lifecycle) | 4 (+1 on Windows) |
| `larphook-runtime` (readable refusals) | 6 |
| `larphook-runtime` (`samples/` load, reload, unload) | 4 |
| `larphook-runtime` (hot reload: swap, storage, refused versions) | 5 |
| `larphook-cli` (unit) | 12 |
| `larphook-cli` (run: sample mod, event, refusal, Lua error, panic, reload, identical runs) | 7 |
| `larphook-cli` (scaffold: `new` → pack → sign → load → run → unload) | 1 |
| `larphook-fuzz` (15 package seeds, 11 manifest seeds, mutations, 1 s runs) | 4 |
| C ABI layout (C, gcc) | 1 program |

Coverage includes: config migration and quarantine, log rotation, event ordering
and panic isolation, bounded queues, timer coalescing, dependency cycles and
conflicts, archive traversal and size limits, rollback, sandbox globals,
infinite-loop interruption, memory limits, storage key escapes, duplicate-free
reload, failed reload rollback, session recovery, mod quarantine, every example
package loading in the real runtime, the C ABI layout, and native package
lifecycle through a mock loader (init with a compatible API, reverse-order
shutdown, rejected init, disabled native packages). Signing tests cover a good
signature, one changed byte, an extra file, a missing file, an unknown key, the
three policies, the trust store and a signed archive; runtime tests show
`require` refusing an unsigned or changed package, `warn` loading it with one
log line, `off` skipping the check, and a trusted signed package still running
its Lua. Watcher tests change a file, write a burst and delete a package
folder. Hash pinning tests cover a matching hash, a different hash under `warn`
and under `require`, a missing executable, `off`, and a 3 MiB file read in tiny
chunks with the same digest as a small stream. Hot reload tests load two
packages, change one file and check that the other kept its timer counter and
its own storage; they reload and check that `Larp.Storage` survived and the
unload callback ran once per swap; a Lua syntax error and a refused network
permission each keep the old version and log one line; six quick writes are one
reload; and nothing reloads while `hot_reload` is off. Log rotation tests write
past a small cap, then check the number of files and that a cap set after the
logger starts is used. Native guard tests show a
panicking init caught and logged once, a second call refused without running
the plugin again, and the other native and Lua mods still loading, running and
shutting down. Headless `run` tests load a real sample mod and see three
timer ticks inside one second of real time, fire an event with a JSON payload,
and check exit 1 for a broken manifest, exit 2 for a Lua error, exit 3 for a
simulated native panic with the other mod unloading, exactly one reload line
for `--reload`, and identical lines from two identical runs. Refusal tests
cover a broken `mod.toml`, an unsigned package
under `require`, a changed signature, a refused network permission, a missing
dependency and a missing entry, and assert that each sentence names the mod and
says `To fix:`. Sample tests load each package in `samples/`, run it, reload it
and check that the unload callback ran exactly twice: once at the reload and
once at exit, which fails if the old script was left behind.
Hardening tests feed hostile input to the real loader: an oversized manifest, a
deeply nested manifest, a NUL byte, too many dependencies, long author, entry
and range fields, duplicate entry names, case-only duplicates, a file used as a
folder, a name with a trailing dot or space, a reserved Windows name, a path
over 512 bytes, an oversized signature, a signature with 4,097 files, a bad
hash or an escaping path in a signature, a duplicate signed path, a short
signature, and an oversized or malformed trust store. Each one is refused with
one sentence and no newline, and a refused package leaves `packages/` absent.
The governor tests also prove that the entry guard refuses a duplicate and a
file/folder clash directly, and that no symbolic-link asset is read.
The supply test reads `cargo metadata` and fails on a duplicate crate version
that the policy does not name, a licence with no permissive branch, and an open
advisory for a locked version; the licence parser is tested with a copyleft
expression that must fail. The safety test counts the unsafe tokens in every
source file and compares the number with `docs/SAFETY.md`, and names every file
that holds one. The fuzz tests run all 26 seeds and a one-second mutation run
of each target, so normal CI exercises the fuzzer.
Scaffold tests run the real CLI: `new` writes a mod, `mods pack` builds the
archive, `mods keygen` and `mods sign` sign it, and the same folder then loads
in the runtime with the null backends, runs one timer and unloads with one
unload line. Two more CLI tests refuse an invalid id, an installed id and a
folder with files in it, and check that an edited file is left alone. Event bus
tests check that the per-event index follows `unsubscribe` and owner cleanup.
Doctor tests cover a good install, a missing executable, an unsigned package
under `warn`, a permission that `compatibility.toml` does not allow, and the
log path, size and rotation. Audio
and prompt tests
check the recording null backends: a call with the permission or capability
off is refused, a call with the permission on records the exact request, an
escaping name is refused, a prompt can be listed, activated, removed and is
removed when the mod unloads. One Windows-only test loads
the example DLL with the real `LoadLibraryW` loader. It ran on Windows x64 and
is skipped when `LARPHOOK_TEST_NATIVE_DLL` is unset.

## Checks run

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | Pass |
| `cargo test --workspace` | 260 pass |
| `cargo test --workspace` (Windows x64, `LARPHOOK_TEST_NATIVE_DLL` set) | Pass in the Windows CI job |
| `cargo build -p larphook-dll` (Linux cdylib) | Pass |
| `cargo check -p larphook-win --target x86_64-pc-windows-msvc` | Pass |
| `gcc -std=c11 tests/abi/abi_layout.c` | Pass (32-byte struct, expected offsets) |
| CLI smoke test (doctor/create/list/validate/pack/install/disable/enable/rollback) | Pass |
| `larphook-cli --root <fixture> logs --tail 2` | Pass; printed the last lines and the older file path |
| `larphook-cli run --root samples/event-loop --seconds 3` | Pass; 3 ticks, unload, exit 0 |
| Doctor on a fresh install layout | Correct: only the missing Windows DLL is reported |
| Doctor log line on a fixture install | Correct: path, size, 4 MiB cap and 3 old files reported |
| `cargo build --release -p larphook-dll` (Windows x64, MSVC) | Pass; exports `LarpHook_GetAPI` |
| Example native package build (`cl`, Windows x64) | Pass; exports the two plugin functions |
| `the_windows_loader_initialises_a_real_plugin_dll` (Windows) | Pass; real `LoadLibraryW` init and shutdown |

## Windows build

On Windows x64 (Visual Studio 2022, MSVC 14.44, Windows SDK 10.0.26100) the
release build links: `LarpHook.dll` exports `LarpHook_GetAPI`. The example
package builds with `cl` and exports `LarpHook_PluginInit` and
`LarpHook_PluginShutdown`. This needed one SDK fix: `sdk/include/larphook.h` now
declares both exports with `__declspec(dllexport)`; without it the example did
not compile (C2375, different linkage).

Inside the Linux container, `cargo check -p larphook-dll --target
x86_64-pc-windows-msvc` still stops in `mlua`'s bundled Lua C sources: no
`windows.h` there.

## Benchmarks

Release build, this container, framework only. These are not game measurements.

| Measurement | Result |
|---|---|
| Idle runtime tick (scheduler + event pump) | 259 ns |
| Script call, empty timer body | 407 ns |
| Event dispatch, 10 listeners | 888 ns (89 ns each) |
| Event dispatch, 100 subscribers | 9.84 µs (98 ns each) |
| 1000 timers due in one tick | 232 µs (232 ns each) |
| Storage set / get, one key | 72.9 µs / 6.78 µs |
| Hot reload | 303 µs |
| Log line | 1.29 µs |

Method: `cargo test -p larphook-runtime --release --test benchmarks -- --ignored --nocapture`.
Each figure is a mean over 100–50,000 iterations. The brief's targets for idle
overhead (< 0.2 ms per frame) and script budget (< 1 ms) are met by the
framework alone. Game frame impact is unmeasured because no frame hook exists.

## Windows native package checklist

Run this on Windows x64 with the MSVC C++ tools and the Windows SDK. Steps 1–3
and the loader ran on Windows x64. Steps 4–6 (the game) were not completed; the
in-game load is not tested.

1. Build the host DLL: `cargo build --release -p larphook-dll`. Copy
   `target\release\LarpHook.dll` and `package\mods\LarpHook\` into
   `Larp\mods\`.
2. Build the example package:
   `cmake -S examples\native-example -B build -A x64` and
   `cmake --build build --config Release`. Copy
   `build\Release\larphook_native_example.dll` and `mod.toml` into
   `Larp\mods\LarpHook\packages\native.example\`.
3. Enable native packages: set `security.allow_native_packages = true` in
   `Larp\mods\LarpHook\config.toml`. Edit the file while the game is closed.
4. Start LarpCity through the mod-loading command (`run --execute`), then exit
   the game in the normal way.
5. Open `Larp\mods\LarpHook\logs\larphook.log` and confirm these lines, in this
   order:
   - `[native] native example started` (from `LarpHook_PluginInit`)
   - `[packages] [native.example] native plugin loaded`
   - `[native] [native.example] shutdown`
   - `[native] native example stopped` (from `LarpHook_PluginShutdown`)
   - `[core] stopped`
6. Run the negative case: set `allow_native_packages = false` and start again.
   Confirm the log has no `[packages] [native.example] native plugin loaded`
   line and no `[native] [native.example] shutdown` line, and that
   `initialised with N package(s)` does not count `native.example`.

Record these facts:

| Item | Value |
|---|---|
| Date and tester | |
| Windows build and game version | |
| LarpHook commit | |
| Step 1–6 result: pass or fail | |
| Log lines from step 5, copied as-is | |
| Exact error text, if a step failed | |
| `native example started` and `native example stopped` each appear once | |
| Shutdown ran before `[core] stopped` | |
| Game exited without a crash or hang | |
| Negative case rejected the package | |

After a pass, update the native lifecycle row in `docs/COMPATIBILITY.md` and
remove the "not tested on Windows" markers. A DLL placed in `Larp\mods\` still
gets no init or shutdown call; record that as a separate case.

## Not tested

- A full in-game session. `LarpHook.dll` loaded once in `larp.exe` and the
  native init ran, but that run was stopped, so an in-game shutdown and a clean
  exit are not tested.
- `LARP_NO_MODS=1` and ViceHook coexistence in the real loader.
- In-game FPS, frame time, VRAM usage and crash behaviour.
- The in-game overlay (not implemented).
- Windows execution of the C ABI inside the game. The Windows `LoadLibraryW`
  loader and the native init/shutdown ran on Windows x64 against the example
  DLL, outside the game.
- Long sessions on real hardware, and frame-generation interaction.

`MockHost` is a test double and is not reachable from the shipped DLL path: the
DLL constructs `DetachedHost`, which refuses every game operation.
