# Test report

Date: 2026-12-15. Linux local run: Linux x64 container, Rust 1.98.1, no game
and no GPU. Windows run: GitHub Actions `windows-latest` (Windows x64,
Windows PowerShell 5.1, no bash).

## Automated tests (Linux, local)

```text
cargo test --workspace
391 passed, 0 failed (9 ignored benchmarks)
```

| Crate / suite | Tests |
|---|---|
| `larphook-cli` (unit) | 12 |
| `larphook-cli` (install, ls, mock, run, scaffold, toggle, trust) | 67 |
| `larphook-core` (unit, includes text guards) | 62 |
| `larphook-core` (unsafe count guard) | 2 |
| `larphook-diagnostics` | 3 |
| `larphook-events` | 9 |
| `larphook-fuzz` (seeds and mutation runs) | 4 |
| `larphook-host` | 28 |
| `larphook-lua` (unit) | 41 |
| `larphook-lua` (API doc, site page) | 15 |
| `larphook-packages` (unit, hardening, signing, supply) | 73 |
| `larphook-runtime` (unit) | 16 |
| `larphook-runtime` (assets, config reload, examples, exe hash, unload, native, native guard, refusals, reload, sample, samples, shipped compatibility, signature, watch) | 56 |
| `larphook-scheduler` | 9 |

Two tests exist only on Windows and run there in CI:
`the_dll_starts_the_runtime_and_loads_a_package_when_loaded` (in-process
`LoadLibraryW` of the built `larphook.dll`) and
`the_windows_loader_initialises_a_real_plugin_dll` (native example DLL).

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
logger starts is used. Native guard tests show a panicking init caught and
logged once, a second call refused without running the plugin again, and the
other native and Lua mods still loading, running and shutting down. Headless
`run` tests load a real sample mod and see three timer ticks inside one second
of real time, fire an event with a JSON payload, and check exit 1 for a broken
manifest, exit 2 for a Lua error, exit 3 for a simulated native panic with the
other mod unloading, exactly one reload line for `--reload`, and identical
lines from two identical runs. Refusal tests cover a broken `mod.toml`, an
unsigned package under `require`, a changed signature, a refused network
permission, a missing dependency and a missing entry, and assert that each
sentence names the mod and says `To fix:`. Sample tests load each package in
`samples/`, run it, reload it and check that the unload callback ran exactly
twice: once at the reload and once at exit, which fails if the old script was
left behind.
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
log path, size and rotation. Audio and prompt tests check the recording null
backends: a call with the permission or capability off is refused, a call with
the permission on records the exact request, an escaping name is refused, a
prompt can be listed, activated, removed and is removed when the mod unloads.
The shipped compatibility test checks that `package/mods/LarpHook/compatibility.toml`
names `v1.3.1`, `x86_64`, adapter version `0.5.0` and keeps every game
capability false. The path test checks that a DLL in `Larp\bin\mods\larphook.dll`
maps back to `Larp\mods\LarpHook`.

## Checks run

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | Pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | Pass |
| `cargo test --workspace` (Linux) | 391 pass, 0 fail, 9 ignored |
| `cargo run -q -p larphook-lua --bin larphook-apidoc` then git diff on `docs/api.html`, `docs/index.html` | Pass in Linux CI |
| Local C ABI layout (C compiler, Linux) | Pass; run by Linux CI |
| Linux CI release asset check (`tools/site.toml` vs GitHub release `v0.5.0`) | Run by Linux CI |
| Windows `build.ps1`: format, clippy, tests, debug DLL build, release build, checksums | Run by Windows CI on `windows-latest` |
| Windows in-process DLL test (`LARPHOOK_TEST_DLL`, real `LoadLibraryW`) | Run by Windows CI |
| Windows `tools\package.ps1 -OutDir dist` | Run by Windows CI |
| Windows `tools\e2e.ps1`: `install.ps1`, `doctor`, `mods pack`, `install`, `ls`, `run`, `mock` | Run by Windows CI |
| Windows native SDK example: `cmake -S examples/native-example -B build-native -A x64` and `cmake --build build-native --config Release` | Run by Windows CI |
| Windows native test `the_windows_loader_initialises_a_real_plugin_dll` (`LARPHOOK_TEST_NATIVE_DLL`) | Run by Windows CI |

The Windows CI job uses `shell: powershell`, PowerShell scripts and Cargo only.
It has no bash, WSL, Git Bash, MSYS or Unix tool step.

## Windows native package checklist

Run this on Windows x64 with the MSVC C++ tools and the Windows SDK. Windows CI
builds the example DLL and proves its init and shutdown with the real
`LoadLibraryW` loader outside the game. Loading inside the game (steps 4–6) is
not tested.

1. Build the loader and install it: `powershell -ExecutionPolicy Bypass -File
   build.ps1`, then `powershell -ExecutionPolicy Bypass -File tools\install.ps1
   -LarpRoot "C:\Larp"`. This copies `larphook.dll`, `config.toml` and
   `compatibility.toml` into `Larp\mods\` and creates the folders.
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
remove the "not tested" marker. A DLL placed in `Larp\mods\` still gets no init
or shutdown call; record that as a separate case.

## In-process DLL test (Windows CI)

The Windows test copies the built `larphook.dll` into
`<temp>\mods\larphook.dll`, copies `samples\event-loop` into
`<temp>\mods\LarpHook\packages\sample.event-loop`, writes a minimal
`config.toml` and a stub `bin\larp.exe`, then calls `LoadLibraryW` on the DLL.
It waits up to 20 seconds for the log file to contain:

- `[packages] [sample.event-loop] loaded`
- `event loop ready in`
- `loop tick 1`

It also checks that the log says `LarpHook` and that startup notes the missing
`compatibility.toml`. No game process is started, no game files are used, and
the temporary folder is left for the OS to clean after process exit because
the loaded DLL stays mapped.

## Benchmarks

Release build, Linux container, framework only. These are not game measurements.

| Measurement | Result |
|---|---|
| Idle runtime tick (scheduler + event pump) | 830 ns |
| Script call, empty timer body | 1.24 µs |
| Event dispatch, 10 listeners | 5.91 µs (591 ns each) |
| Event dispatch, 100 subscribers | 50.5 µs (505 ns each) |
| 1000 timers due in one tick | 1.66 ms (1.66 µs each) |
| Storage set / get, one key | 75.1 µs / 12.2 µs |
| Hot reload | 1.14 ms |
| Log line | 2.46 µs |
| Hot reload | 303 µs |
| Log line | 1.29 µs |

Method: `cargo test -p larphook-runtime --release --test benchmarks -- --ignored --nocapture`.
Each figure is a mean over 100–50,000 iterations. The brief's targets for idle
overhead (< 0.2 ms per frame) and script budget (< 1 ms) are met by the
framework alone. Game frame impact is unmeasured because no frame hook exists.

## Not tested

- Inside the actual LarpCity game. `larphook.dll` is proven with `LoadLibraryW`
  in a normal Windows test process, not as a mod inside `larp.exe`; this
  repository never launches the game and holds no game copy.
- In-game shutdown, game exit timing, session recovery across a real game exit.
- `LARP_NO_MODS=1` and coexistence with ViceHook or another trainer in the real
  loader.
- In-game FPS, frame time, VRAM usage and crash behaviour.
- The in-game overlay, draw, audio, prompts on screen, frame ticks, input and
  game state: LarpCity v1.3.1 gives mods no callbacks yet.
- Long sessions on real hardware, and frame-generation interaction.
- Hard faults in native plugins: the panic guard catches panics, not access
  violations.

`MockHost` is a test double and is not reachable from the shipped DLL path: the
DLL constructs `DetachedHost`, which refuses every game operation.
