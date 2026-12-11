# Mod author guide

## Package layout

```text
my-mod/
  mod.toml
  main.lua
  config.toml      (optional, exposed as Larp.Config)
  assets/
  README.md
```

Install by copying the folder into `Larp/mods/LarpHook/packages/`. The folder
name is free; the manifest `id` is what matters (lowercase letters, digits,
`.`, `-`, `_`, at most 64 characters).

## Manifest

```toml
schema_version = 1

[mod]
id = "example.performance-hud"
name = "Performance HUD"
version = "1.0.0"
author = "Example Author"
description = "Displays runtime performance metrics"
type = "lua"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"

[dependencies]
"lib.shared" = "^1.0.0"

[optional_dependencies]
"lib.extra" = "^1.0.0"

[conflicts]
"old.hud" = "<2.0.0"

[permissions]
storage = true
input = false
ui = false
network = false
assets = false
audio = false
"ui.prompts" = false
```

Rules:

- `type` is required: `lua` or `native`.
- `entry` must be relative, must match the type (`.lua`, `.dll`/`.asi`) and may
  not leave the package.
- Dependencies load first. Missing required dependencies reject the package and
  its dependents; unrelated packages still load.
- Cycles, duplicate IDs, conflicts and incompatible versions are reported with
  the reason. Nothing is guessed.
- `native` packages are refused unless `security.allow_native_packages = true`.
  LarpHook loads the DLL, calls `LarpHook_PluginInit(api)` and calls
  `LarpHook_PluginShutdown` at clean exit. A non-zero init result rejects the
  package. The DLL is never unloaded. The loader ran on Windows x64 with the
  example DLL; loading inside the game is not tested.
  A DLL placed directly in `mods\` is loaded by the upstream loader instead and
  must resolve `LarpHook_GetAPI` itself.
- `network = true` is refused unless the user sets
  `security.allow_network_access = true`; there is no network API anyway.
- `assets = true` lets the mod read files it ships, through `Larp.Assets`. It
  is off by default. Names are relative to the package folder and cannot leave
  it. Reading a file does not draw it: there is no model or render API yet.
- `audio = true` lets the mod call `Larp.Audio`. It is off by default. The only
  backend today records calls and plays nothing; the game has no audio hook.
- `"ui.prompts" = true` lets the mod register interaction prompts through
  `Larp.UI`. It is off by default. Nothing is drawn yet; the game has no draw
  hook. Unloading the mod removes its prompts.

## Lifecycle

```lua
Larp.Events.on("framework.ready", function(payload) end)
Larp.Events.on("framework.shutdown", function() end)
Larp.OnUnload(function() end)
```

Your script's top level runs once at load. It should register callbacks and
return. Do not block, loop forever or sleep.

`Larp.OnUnload` runs when the mod is unloaded or replaced by a hot reload. Use
it to put back anything the mod changed outside its own state. It runs before
the mod's timers and subscriptions are removed. An error there is logged and
does not stop the unload.

## Limits

Defaults from `config.toml`:

| Limit | Default |
|---|---|
| Memory per state | 32 MiB |
| Instructions per callback | 100,000 |
| Timers per mod | 128 |
| Event subscriptions per mod | 128 |
| Error quarantine threshold | 5 |

Exceeding a limit raises `LIMIT_EXCEEDED`. Repeated errors unload the mod with a
`mod.error` event; the game keeps running.

## Storage

`Larp.Storage` gives each mod a private folder under `data/<id>/`. Keys are
restricted; writes are atomic. Use it for small settings, not for large caches.

## Reload during development

```toml
[framework]
development_mode = true
```

Then either call `Runtime::reload(id)` from the runtime API or run:

```powershell
larphook-cli --root C:\Larp mods reload example.performance-hud
```

The marker is picked up within about 250 ms. A broken edit leaves the working
version running.

In development mode the runtime also watches each Lua mod's `config.toml`. Save
the file and that mod reloads within about 250 ms, so `Larp.Config` changes take
effect without a restart. The check reads the file and compares the bytes; a
save with the same content does nothing. Write the whole file rather than
patching it in place: a half-written file is read as empty config, and the next
save fixes it with one more reload.

Outside development mode, nothing is watched. A new `config.toml` is read at the
next start.

## Debugging

Logs: `Larp/mods/LarpHook/logs/larphook.log`, one line per event, with the mod
ID. Use `larphook-cli --root C:\Larp doctor` to check the installation and
`larphook-cli mods validate <folder>` before shipping.

Test your script without the game: copy the workspace, add your folder under a
temporary `packages/`, and run the runtime tests against it. The framework does
not need the game for Lua checks.
