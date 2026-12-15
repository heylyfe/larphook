# Compatibility

Target: LarpCity `v1.3.1` (tag `v1.3.1`, commit
`354ae05c07240474a31cff0fe77d8512199324a9`; `release/v1.3.1` branch head
`01a5913403c77f5f86823079791e963f92998daf`, 11 Dec 2026; `main`
`93e415bab4cab031070f6c8b55096b6bdad54130`). Windows x64.

## Feature matrix

| Feature | Status | Evidence |
|---|---|---|
| Load through `mods\` loader | Implemented; Windows CI proves `LoadLibraryW` startup, package load, log and timer for the built DLL in a normal Windows process. It also checks another working directory with a space, a blocked log folder, a second copy in `Larp\bin\mods`, the `loaded` proof line and the final `shutdown` line on process exit. **Actual game run not done here** | `the_dll_starts_the_runtime_and_loads_a_package_when_loaded`, `the_dll_finds_its_own_folder_when_the_working_directory_is_elsewhere`, `the_dll_still_loads_when_logs_cannot_be_written`, `two_copies_of_the_dll_start_the_runtime_only_once` and `the_log_starts_with_loaded_and_ends_with_shutdown_on_process_exit` on `windows-latest`; upstream `mods.rs` calls only `LoadLibraryW` |
| Loader proof in the log | Implemented; the first line of a run has the loader version, full DLL path, full process path and time, and `doctor` shows the last one | Windows DLL test checks all facts; Linux logging and CLI `doctor` tests check the line format and one-line output |
| Config, migration, quarantine | Implemented and automatically tested | Unit tests |
| Package signing and trust | Implemented and automatically tested | Ed25519 block, trust store and `off`/`warn`/`require` policy tests |
| Executable hash pinning | Implemented and automatically tested | Streamed SHA-256 of `bin/larp.exe`, `exe_hash` `off`/`warn`/`require`, `verify-executable` command |
| Rotating log | Implemented and automatically tested | Unit tests |
| Session record and recovery report | Implemented and automatically tested | Unit tests |
| Event bus | Implemented and automatically tested | Unit tests |
| Scheduler and budgets | Implemented and automatically tested | Unit tests |
| Package manifests and resolver | Implemented and automatically tested | Unit tests |
| `.larpmod` install, backup, rollback | Implemented and automatically tested | Unit tests + Windows CI end-to-end `install`, `ls`, `uninstall` tests |
| Lua sandbox and limits | Implemented and automatically tested | Unit tests |
| Hot reload | Implemented and automatically tested | File watcher with a 300 ms debounce; marker polling is the fallback |
| C ABI v1 | Implemented and automatically tested | Rust layout test + C static asserts |
| CLI | Implemented; Windows CI runs `doctor`, `install`, `ls`, `run` and `mock` end to end. `doctor` prints the last load from the log as one `last load` line | `tools/e2e.ps1` on `windows-latest`; `crates/larphook-cli/tests/doctor.rs` |
| Native plugin panic guard | Implemented and automatically tested | A panicking plugin is caught, logged once and not called again; hard faults still end the process |
| Native lifecycle (`LarpHook_PluginInit` / `Shutdown`) | Implemented; Windows loader test loads the example DLL, in-game load not tested | Windows CI `native` test with `LARPHOOK_TEST_NATIVE_DLL`; Linux mock-loader tests |
| Game callbacks: draw, audio, prompt, frame, input, game state | Not available | LarpCity v1.3.1 gives mods no callbacks (`docs/UPSTREAM_ANALYSIS.md`) |
| In-game overlay | Not implemented | No verified render hook |
| Player / world / entity / camera | Blocked by upstream | No mod-facing interface |
| FPS and frame metrics | Blocked by upstream | No frame callback |
| Audio | API and null backend implemented and tested; no sound is played | No audio hook; `larphook_host::NullAudio` records calls |
| Interaction prompts | Registry implemented and tested; nothing is drawn | No draw hook; `larphook_host::NullUi` records prompts |
| Input hooks | Blocked by upstream | No input interface |
| Network access | Not implemented | Refused by design |
| File watcher | Implemented and automatically tested | `notify` watcher, 300 ms debounce, unload on delete; marker polling is the fallback |

## Compatibility scenarios

These are the acceptance scenarios for a real game run. The load and startup
path is proven in a normal Windows process by CI; the actual game was not run
here because this repository never launches LarpCity and has no game copy.

| # | Scenario | Result |
|---|---|---|
| 1 | Unmodified LarpCity | Not run here |
| 2 | LarpCity + larphook.dll alone | Windows CI: DLL starts the runtime, writes the `loaded` proof line and the log beside the DLL even from another working directory, and leaves a final `shutdown` line when the process exits |
| 3 | larphook.dll + one Lua mod | Windows CI: package in `mods\LarpHook\packages` loads, `framework.ready` fires, timer ticks; a blocked log or cache folder still lets the DLL and package load |
| 4 | LarpHook + many Lua mods | Automated tests outside the game |
| 5 | LarpHook beside ViceHook | Upstream source read; not run here |
| 6 | LarpHook beside an existing trainer | Not run here |
| 7 | Safe mode | Framework logic tested with the mock host; in game not run |
| 8 | `LARP_NO_MODS=1` | Upstream source read; not run here |

## Unknown builds

`compatibility.toml` names the release, architecture and adapter version. The
shipped file names `release = "v1.3.1"`, `architecture = "x86_64"` and
`adapter_version = "0.5.0"`. A mismatch logs `INCOMPATIBLE_BUILD`, keeps every
game capability off and never reuses another build's assumptions. LarpHook
still loads packages with only framework capabilities. Executable hash
pinning (`exe_hash`) is optional; `off` | `warn` | `require` decides what a
different hash does. `require` refuses to start; a missing `bin/larp.exe` only
warns.

The same file sets the signature policy: `signature = "off" | "warn" |
"require"`, default `warn`. `require` refuses an unsigned, unknown or changed
package. The trusted public keys live in `trusted-keys.toml` beside it.

## Test environment

Linux x64, local container: `cargo fmt`, clippy, all workspace tests, the C ABI
layout check and the release build. That proves the framework logic, not the
game integration.

Windows x64, GitHub Actions `windows-latest` (Windows PowerShell 5.1, no bash):
`build.ps1`, `package.ps1`, `e2e.ps1` (install helper, `doctor`, `install`,
`ls`, `run`, `mock`), the native SDK example build, and the in-process
`LoadLibraryW` tests of the built `larphook.dll`: normal load and the `loaded`
proof line, another working directory with a space, blocked log and cache
folders, two copies in `Larp\mods` and `Larp\bin\mods`, and a child process
exit that leaves a final `shutdown` line. **Not tested here:** launching LarpCity with
the DLL, an in-game session, shutdown during game exit, overlay and all
game-state APIs (unavailable by upstream design).
