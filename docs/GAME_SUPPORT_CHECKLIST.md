# Game support checklist

What must be true before LarpHook can claim a LarpCity build. Read from the
loader code on 2026-12-15 (LarpCity `v1.3.1`). This file holds no game values:
we do not have the game files, so nothing here is guessed.

## How the check works

1. At startup the runtime reads `Larp\mods\LarpHook\compatibility.toml`
   (`load_compatibility`, `crates/larphook-runtime/src/lib.rs`).
2. If the file is missing, the log says
   `no compatibility.toml: game capabilities disabled (host <hash>)` and every
   game capability stays off.
3. If the file is present, `CompatibilityManifest::parse` reads it and
   `CompatibilityManifest::check` compares it with the real build
   (`crates/larphook-core/src/buildinfo.rs`).
4. The status is `Verified` only when every compared field matches. Otherwise
   each problem is logged with `INCOMPATIBLE_BUILD`, then
   `unknown build: game capabilities stay disabled`.
5. The final capability set is the host's set, kept only where the manifest says
   `true` (`CapabilitySet::retain_verified`). A manifest can remove a capability.
   It can never add one.

## The file

Path: `Larp\mods\LarpHook\compatibility.toml`, next to `larphook.dll` and
`config.toml`.

Shape, schema version 1. Unknown fields are refused.

```toml
schema_version = 1

[build]
release = "<the game release the loader reports>"
architecture = "<the architecture the loader reports>"
adapter_version = "<the LarpHook version>"
executable_sha256 = "<optional; empty means any executable of this release>"

[capabilities]
# Only names the host really provides, set to true.
```

## Checklist

| # | Item | What must be true | Where it comes from |
|---|---|---|---|
| 1 | Game release string | Must equal `BuildInfo.release` exactly. The loader reads it from the version resource of `Larp\bin\larp.exe` (`larphook_win::release_string`): the file version, else the product version. Without one it is `unknown`. | The user can read the same value: right-click `larp.exe`, Properties, Details, File version. |
| 2 | Architecture | Must equal `BuildInfo.architecture`. The loader uses the architecture of the running process, so a 64-bit Windows build reports `x86_64`. | The user can read it: `larphook-cli version` prints `platform`, and the log shows the host hash. |
| 3 | Adapter version | Must equal `BuildInfo.adapter_version`. Today this is the LarpHook version (`0.5.0`). | `larphook-cli version` prints it. No game input. |
| 4 | Executable hash | Optional. When present it must equal the SHA-256 of `Larp\bin\larp.exe`. | Only the user's own copy gives this value. In PowerShell: `Get-FileHash -Algorithm SHA256 "C:\path\to\Larp\bin\larp.exe"`. |
| 5 | Executable path | The loader hashes `<root>\bin\larp.exe`, where `<root>` is the Larp folder above `mods\` (also when the DLL was loaded from `bin\mods`). If the game is not installed in that shape, the hash is empty and no manifest that names a hash can match. | The user's install folder. |
| 6 | Signature | Nothing in LarpCity's loader reads a signature, a certificate or a public key. There is no Authenticode check. | Not checked today. A signature check in LarpHook applies to packages only. |
| 7 | Capability list | Each name must be in `GAME_CAPABILITIES` and the host must claim it. `DetachedHost` passes through what it claims, but `start_from_dll` claims framework capabilities only, so a manifest cannot turn a game capability on. | Loader code change. |
| 8 | `ui.overlay` | Needs all of: a verified render hook in the loader; the host claiming `ui.overlay`; `ui.overlay = true` in the manifest; `ui = true` in the mod manifest; Lua functions that draw. | Item 8a, the render hook, is blocked: upstream gives mods no frame or present callback (`docs/UPSTREAM_ANALYSIS.md`, items 8 and 10). Only the game developer can supply it. |
| 9 | Frame tick | An overlay and FPS metrics need a per-frame callback. No such callback exists. | Game developer. |
| 10 | Hardware run | The scenarios in `docs/COMPATIBILITY.md` must run on the real build. | The user's PC. |

## What only Nate can supply

- A real game run: put `larphook.dll` in `Larp\mods\`, put a sample mod in
  `Larp\mods\LarpHook\packages\`, start LarpCity with `run --execute`, and
  check `Larp\mods\LarpHook\logs\larphook.log`.
- The exact `larp.exe` from his install, if he wants its SHA-256 and size
  pinned in `compatibility.toml` (read it with `larphook-cli
  verify-executable --root C:\Larp`).
- Anything from the game developer: a frame or present callback, audio or
  prompt hooks, or a documented host interface.

## What is still missing, with file and function names

1. **Capabilities the host claims.** `DetachedHost::with_capability` and
   `DetachedHost::with_capabilities` let a host claim what it really provides,
   and `DetachedHost::capabilities` returns that set. `start_from_dll` still
   calls `DetachedHost::new`, which claims framework capabilities only. A
   manifest cannot add a capability: `CapabilitySet::retain_verified` in
   `crates/larphook-core/src/capabilities.rs` keeps only names the host has.
2. **The render hook.** No function exists. `ui.overlay` needs a present or
   swapchain hook in a new adapter crate, plus a claim through
   `DetachedHost::with_capability(names::UI_OVERLAY)`. Upstream gives mods no
   frame or present callback (`docs/UPSTREAM_ANALYSIS.md`, items 8 and 10), so
   only the game developer can supply it.
3. **A frame tick.** `GameHost::frame_info` in
   `crates/larphook-host/src/lib.rs` returns `UNSUPPORTED` for `DetachedHost`. A
   real frame counter needs the same hook as item 2.
4. **Audio and prompt hooks.** `larphook_host::NullAudio` and `NullUi` record
   calls only. Real playback and on-screen prompts need a host implementation
   that LarpCity does not provide yet.
5. **Input and game state.** No input, player, camera, vehicle or world read
   interface exists in LarpCity for mods.

Until then, `compatibility.toml` can only confirm a build. It cannot unlock a
game capability.
