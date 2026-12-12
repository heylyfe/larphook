# Compatibility

Target: LarpCity `v1.3.1-amd-rc.4`, commit
`2554c234e05ef6e748407c03727e47ebd8eebe6f`, Windows x64, AMD RX 9060 XT.

## Feature matrix

| Feature | Status | Evidence |
|---|---|---|
| Load through `mods\` loader | Implemented, awaiting full hardware validation | Windows x64 build links; the DLL loaded in `larp.exe` once, then the run was stopped (no clean exit) |
| Config, migration, quarantine | Implemented and automatically tested | Unit tests |
| Package signing and trust | Implemented and automatically tested | Ed25519 block, trust store and `off`/`warn`/`require` policy tests |
| Executable hash pinning | Implemented and automatically tested | Streamed SHA-256 of `bin/larp.exe`, `exe_hash` `off`/`warn`/`require`, `verify-executable` command |
| Rotating log | Implemented and automatically tested | Unit tests |
| Session record and recovery report | Implemented and automatically tested | Unit tests |
| Event bus | Implemented and automatically tested | Unit tests |
| Scheduler and budgets | Implemented and automatically tested | Unit tests |
| Package manifests and resolver | Implemented and automatically tested | Unit tests |
| `.larpmod` install, backup, rollback | Implemented and automatically tested | Unit tests |
| Lua sandbox and limits | Implemented and automatically tested | Unit tests |
| Hot reload | Implemented and automatically tested | File watcher with a 150 ms debounce; marker polling is the fallback |
| C ABI v1 | Implemented and automatically tested | Rust layout test + C static asserts |
| CLI | Implemented; smoke tested | Manual smoke run |
| Native plugin panic guard | Implemented and automatically tested | A panicking plugin is caught, logged once and not called again; hard faults still end the process |
| Native lifecycle (`LarpHook_PluginInit` / `Shutdown`) | Implemented; loader tested on Windows, in-game load not tested | Linux mock-loader tests; Windows x64 test loaded the example DLL, called init and shutdown. In-game load not completed. Test steps: [Windows native package checklist](TEST_REPORT.md#windows-native-package-checklist) |
| In-game overlay | Not implemented | No verified render hook |
| Player / world / entity / camera | Blocked by upstream | No mod-facing interface |
| FPS and frame metrics | Blocked by upstream | No frame callback |
| Audio | API and null backend implemented and tested; no sound is played | No audio hook; `larphook_host::NullAudio` records calls |
| Interaction prompts | Registry implemented and tested; nothing is drawn | No draw hook; `larphook_host::NullUi` records prompts |
| Input hooks | Blocked by upstream | No input interface |
| Network access | Not implemented | Refused by design |
| File watcher | Implemented and automatically tested | `notify` watcher, 150 ms debounce, unload on delete; marker polling is the fallback |

## Compatibility scenarios

None of these is complete. Scenario 2 was started once: the DLL loaded and
initialised, then the run was stopped. The rest remain the acceptance list for
hardware validation.

| # | Scenario | Result |
|---|---|---|
| 1 | Unmodified LarpCity | Not run |
| 2 | LarpCity + LarpHook alone | Partial: loaded and initialised, no clean exit |
| 3 | LarpHook + one Lua mod | Not run |
| 4 | LarpHook + many Lua mods | Not run |
| 5 | LarpHook beside ViceHook | Not run |
| 6 | LarpHook beside an existing trainer | Not run |
| 7 | Safe mode | Framework logic tested with the mock host; in game not run |
| 8 | `LARP_NO_MODS=1` | Upstream behaviour read; not run |

## Unknown builds

`compatibility.toml` names the release, architecture and adapter version. A
mismatch logs `INCOMPATIBLE_BUILD`, keeps every game capability off and never
reuses another build's assumptions. An executable hash can be added to
`[build] executable_sha256`; `exe_hash = "off" | "warn" | "require"` (default
`warn`) decides what a different hash does. `require` refuses to start; a
missing `bin/larp.exe` only warns.

The same file sets the signature policy: `signature = "off" | "warn" |
"require"`, default `warn`. `require` refuses an unsigned, unknown or changed
package. The trusted public keys live in `trusted-keys.toml` beside it.

## Test environment

Linux x64, Rust 1.98.1, release and debug builds of this workspace. That proves
the framework logic, not the game integration.

Windows x64, Visual Studio 2022 (MSVC 14.44), Windows SDK 10.0.26100, Rust
1.98.1: the release DLL links, the example package builds, and the
`LoadLibraryW` loader initialises and shuts down the example DLL.
