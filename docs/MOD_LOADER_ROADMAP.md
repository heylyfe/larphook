# Mod loader roadmap

What a serious mod loader must do, and where LarpHook stands. "Needs game"
means the work cannot be finished without a verified interface in LarpCity.
Everything else is framework work.

## Loader jobs

| Job | State | Files | Needs game |
|---|---|---|---|
| Load packages at startup | Done | `crates/larphook-runtime/src/lib.rs`, `packages/src/resolver.rs` | No |
| Unload a mod cleanly (`OnUnload`, timers, events, audio, prompts) | Done | `crates/larphook-lua/src/lib.rs` | No |
| Sandboxed Lua (no `io`, `os.execute`, `require`, `load`) | Done | `crates/larphook-lua/src/lib.rs` | No |
| Per-mod limits (memory, instructions, timers, subscriptions) | Done | `crates/larphook-lua/src/lib.rs`, `larphook-scheduler` | No |
| Config file, validation, migration, quarantine | Done | `crates/larphook-core/src/config.rs` | No |
| Typed event bus | Done | `crates/larphook-events/src/lib.rs` | No |
| Timers and frame budget | Done | `crates/larphook-scheduler/src/lib.rs` | No |
| Persistent storage | Done | `crates/larphook-lua/src/lib.rs` | No |
| Read-only package assets | Done | `crates/larphook-lua/src/lib.rs`, `core/src/paths.rs` | No |
| Audio | Partial: `Larp.Audio` and a recording null backend exist | `crates/larphook-host/src/audio.rs`, `larphook-lua/src/lib.rs` | Yes, for playback |
| On-screen prompts and HUD | Partial: `Larp.UI.prompt` registry exists, nothing is drawn | `crates/larphook-host/src/ui.rs`, `larphook-lua/src/lib.rs` | Yes, for drawing |
| Input binding | Blocked: no input hook | `crates/larphook-host/src/lib.rs`, `larphook-lua/src/lib.rs` | Yes |
| Model and mesh access | Blocked: no render or asset hook; only raw bytes via `Larp.Assets` | `larphook-host/src/lib.rs`, `larphook-lua/src/lib.rs` | Yes |
| Entity and world access | Blocked: no world interface | `larphook-host/src/lib.rs`, `larphook-lua/src/lib.rs` | Yes |
| Package signing and trust | Done: ed25519 block over every file, trust store, `off`/`warn`/`require` policy | `packages/src/sign.rs`, `core/src/buildinfo.rs`, `larphook-cli/src/main.rs`, `larphook-runtime/src/lib.rs` | No |
| Dependency resolution | Done: order, cycles, conflicts, optional deps | `crates/larphook-packages/src/resolver.rs` | No |
| Per-mod permissions | Done: `storage`, `input`, `ui`, `network`, `assets`, `audio`, `ui.prompts` | `packages/src/manifest.rs`, `larphook-lua/src/lib.rs` | No |
| Crash isolation for Lua | Done: errors are logged and quarantined, the game keeps running | `crates/larphook-lua/src/lib.rs`, `larphook-runtime/src/lib.rs` | No |
| Crash isolation for native plugins | Partial: a panic in init or shutdown is caught, logged once and the plugin is not called again; an illegal instruction or hard fault still kills the process | `crates/larphook-host/src/native.rs`, `crates/larphook-runtime/src/load.rs` | No |
| Logging and diagnostics | Done: rotating log, session recovery, `Larp.Diagnostics` | `crates/larphook-core/src/logging.rs`, `larphook-diagnostics` | No |
| Hot reload | Done: explicit call, real file watcher, `config.toml` watch, deleted folder unloads the mod | `crates/larphook-runtime/src/lib.rs`, `crates/larphook-runtime/src/watch.rs` | No |
| File watcher (no marker file) | Done: `notify` watcher with a 150 ms debounce; marker polling only as a fallback when no watcher starts | `crates/larphook-runtime/src/watch.rs` | No |
| Version compatibility | Done: semver per mod, `compatibility.toml` per build, unknown builds keep game capabilities off | `packages/src/manifest.rs`, `core/src/buildinfo.rs` | No |
| Executable hash pinning | Done: streamed SHA-256 of `bin/larp.exe`, `exe_hash = "off" \| "warn" \| "require"`, `larphook-cli verify-executable`; the pin itself comes from the player's install | `core/src/buildinfo.rs`, `core/src/paths.rs`, `larphook-cli/src/main.rs` | No |

## What the game blocks

These need a verified interface in LarpCity before any code can back them:

- Input: key and button binding, so `input.keyboard` stays off.
- UI: a draw hook for the overlay and for prompts, so `ui.overlay` stays off.
  `ui.prompts` only records prompts today; nothing appears on screen.
- Audio: a playback or mixer hook. `audio` exists, but the only backend plays
  nothing and records calls.
- World: entity enumeration, transforms, player position, camera control.
  `world.entities`, `player.position` and `camera.control` stay off.
- Models: a way to register or replace a mesh. `Larp.Assets` returns bytes
  only.

Until the game exposes one of these, the loader reports the capability as
unavailable and every call fails with `UNSUPPORTED` instead of pretending.
