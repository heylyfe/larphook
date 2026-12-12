# Mod author guide

New to LarpHook? Read the shorter [MOD_AUTHORS.md](MOD_AUTHORS.md) first, then
come back here for the full package rules. `samples/` has three working mods.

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
  example DLL; loading inside the game is not tested. A panic in either call is
  caught, logged once with the plugin id, and the plugin is not called again.
  This is a guard, not a sandbox: an illegal instruction or a hard fault in
  your code still kills the process.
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

Hot reload is off by default. Turn it on in `Larp/mods/LarpHook/compatibility.toml`:

```toml
hot_reload = true
```

It is off by default because a reload restarts the mod, which can drop what it
was doing. Keep it off for normal play. Then either call `Runtime::reload(id)`
from the runtime API or run:

```powershell
larphook-cli --root C:\Larp mods reload example.performance-hud
```

The runtime watches `packages/` with a real file watcher, so the usual way is
to save the file. That mod reloads after the folder has been quiet for 300 ms,
so a burst of writes is one reload. A broken edit leaves the working version
running, and the same broken files are not tried again until they change. A
deleted package folder unloads its mod; a native plugin stays loaded until the
game restarts.

The watcher also covers each Lua mod's `config.toml`, so `Larp.Config` changes
take effect without a restart. The check reads the file and compares the bytes;
a save with the same content does nothing. Write the whole file rather than
patching it in place: a half-written file is read as empty config, and the next
save fixes it with one more reload.

When the platform cannot watch files, the runtime keeps the old fallback: a
`.reload-<id>` marker written by `larphook-cli mods reload` is polled every
250 ms. With `hot_reload = false`, nothing is watched; a new `config.toml` is
read at the next start.

## Log rotation

`compatibility.toml` sets the log cap and the file count:

```toml
[logging]
max_file_size_mb = 4
retained_files = 3
```

The log becomes `larphook.log.1` at the cap, and the oldest file is dropped, so
at most four files stay. `larphook-cli logs --root C:\Larp --tail 50` prints the
last lines and the older file paths; `larphook-cli doctor` shows the size.

## Signing your package

A signature proves who made a package and that its files did not change. It
does not prove that the code is safe.

```powershell
# Once per author. Keep the private key out of every package.
larphook-cli mods keygen --key C:\keys\author.key --label "Your name"

larphook-cli mods pack .\my-mod --output .\my-mod-1.0.0.larpmod
larphook-cli mods sign .\my-mod-1.0.0.larpmod --key C:\keys\author.key
larphook-cli mods verify .\my-mod-1.0.0.larpmod
```

`mods sign` also accepts a package folder; it writes `signature.toml` into the
folder or the archive. The block lists the path and SHA-256 of every file, and
the ed25519 signature covers that list. A changed file, an added file or a
missing file fails the check. Old packages without a signature still load.

Share the `.pub` file. Players add it once:

```powershell
larphook-cli --root C:\Larp mods trust .\author.pub --label "Your name"
```

That writes `Larp/mods/LarpHook/trusted-keys.toml`. The policy lives in
`Larp/mods/LarpHook/compatibility.toml`:

| `signature` | Effect |
|---|---|
| `"off"` | No check at all. |
| `"warn"` (default) | Load the package and log one line when it is unsigned, unknown or changed. |
| `"require"` | Refuse the package. The log names the reason and the mod does not run. |

`signature.toml` and the player's `config.toml` are never signed, so a player
can edit the config without breaking the signature.

## Debugging

Logs: `Larp/mods/LarpHook/logs/larphook.log`, one line per event, with the mod
ID. Use `larphook-cli --root C:\Larp doctor` to check the installation and
`larphook-cli mods validate <folder>` before shipping.

Test your script without the game: copy the workspace, add your folder under a
temporary `packages/`, and run the runtime tests against it. The framework does
not need the game for Lua checks.
