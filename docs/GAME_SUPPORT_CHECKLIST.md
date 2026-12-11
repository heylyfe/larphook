# Game support checklist

What must be true before LarpHook can claim a LarpCity build. Read from the
loader code on 2026-12-11. This file holds no values: we do not have the game
files, so nothing here is guessed.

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

Path: `Larp\mods\LarpHook\compatibility.toml`, next to `LarpHook.dll` and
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
| 1 | Game release string | Must equal `BuildInfo.release` exactly. The in-game loader reports `unknown` (`host_build_info`), so no manifest can match today. | Only the game developer can supply a version export. The loader has no other source. |
| 2 | Architecture | Must equal `BuildInfo.architecture`. The loader uses the architecture of the running process, so a 64-bit Windows build reports `x86_64`. | The user can read it: `larphook-cli version` prints `platform`, and the log shows the host hash. |
| 3 | Adapter version | Must equal `BuildInfo.adapter_version`. Today this is the LarpHook version. | `larphook-cli version` prints it. No game input. |
| 4 | Executable hash | Optional. When present it must equal the SHA-256 of `Larp\bin\larp.exe`. | Only the user's own copy gives this value. In PowerShell: `Get-FileHash -Algorithm SHA256 "C:\path\to\Larp\bin\larp.exe"`. |
| 5 | Executable path | The loader hashes `<root>\bin\larp.exe`, where `<root>` is the parent of `mods\`. If the game is not installed in that shape, the hash is empty and no manifest that names a hash can match. | The user's install folder. |
| 6 | Signature | Nothing in the loader reads a signature, a certificate or a public key. There is no Authenticode check. | Not checked today. A signature check would be new code. |
| 7 | Capability list | Each name must be in `GAME_CAPABILITIES` and the host must claim it. The in-game host (`DetachedHost`) claims framework capabilities only, so a manifest cannot turn a game capability on. | Loader code change. |
| 8 | `ui.overlay` | Needs all of: a verified render hook in the loader; the host claiming `ui.overlay`; `ui.overlay = true` in the manifest; `ui = true` in the mod manifest; Lua functions that draw. | Item 8a, the render hook, is blocked: upstream gives mods no frame or present callback (`docs/UPSTREAM_ANALYSIS.md`, items 8 and 10). Only the game developer can supply it. |
| 9 | Frame tick | An overlay and FPS metrics need a per-frame callback. No such callback exists. | Game developer. |
| 10 | Hardware run | The scenarios in `docs/COMPATIBILITY.md` must run on the real build. | The user's PC. |

## What only Nate can supply

- The exact `larp.exe` from his install, so its SHA-256 and size are known.
- The release string the game reports. Today the loader reports `unknown`.
- A run of the compatibility scenarios on his hardware.
- Anything from the game developer: a version export, a frame or present
  callback, or a documented host interface.

## What the loader must change first

1. Report a real release string instead of `unknown`.
2. Let the host claim game capabilities, not only framework ones.
3. Implement a render hook before `ui.overlay` can be true.

Until then, `compatibility.toml` can only confirm a build. It cannot unlock a
game capability.
