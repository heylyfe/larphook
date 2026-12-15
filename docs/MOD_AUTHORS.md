# Mod authors: start here

This page is the short guide. The long reference is
[API_REFERENCE.md](API_REFERENCE.md), and [MOD_AUTHOR_GUIDE.md](MOD_AUTHOR_GUIDE.md)
has more detail on packages and signing.

Open [api.html](api.html) for the API lookup page: every table and function,
its parameters, what it returns, the errors it raises, the permission it needs
and one example. The page has a filter box and works from disk, with no
network.

## Folder layout

A mod is one folder:

```text
my-mod/
  mod.toml          required, the manifest
  main.lua          the script named by entry
  config.toml       optional, read once and given to Lua as Larp.Config
  assets/           optional files the mod may read
  README.md         optional
```

Copy the folder into `Larp/mods/LarpHook/packages/` and start LarpCity through
its `run --execute` launcher (LarpCity loads mods only on that path). The
folder name does not matter; the `id` in `mod.toml` does.

```text
Larp/
  bin/larp.exe
  mods/larphook.dll
  mods/LarpHook/config.toml
  mods/LarpHook/compatibility.toml
  mods/LarpHook/trusted-keys.toml
  mods/LarpHook/packages/<your mod>/
  mods/LarpHook/data/<your mod id>/   written by Larp.Storage
  mods/LarpHook/logs/larphook.log
```

## `mod.toml`

```toml
schema_version = 1

[mod]
id = "you.my-mod"            # lowercase letters, digits, . - _ ; at most 64
name = "My Mod"
version = "1.0.0"
author = "Your name"
description = "One sentence"
type = "lua"                 # "lua" or "native"
entry = "main.lua"

[compatibility]
larphook = ">=0.2.0, <1.0.0"

[permissions]
storage = true
input = false
ui = false
network = false
assets = false
audio = false
"ui.prompts" = false
```

Rules that produce a clear refusal:

- `type` is required. A Lua entry must end in `.lua`; a native entry must end
  in `.dll` or `.asi`.
- `entry` is relative and may not leave the package folder.
- `[dependencies]`, `[optional_dependencies]` and `[conflicts]` use mod ids and
  version ranges such as `^1.0.0`.
- Unknown keys are refused, so a typo cannot silently disable a setting.

## Permissions

Every permission is off unless `mod.toml` asks for it.

| Permission | Lets the mod | Also needs |
|---|---|---|
| `storage` | `Larp.Storage` read and write | nothing; on by default in new manifests |
| `assets` | `Larp.Assets.read` and `size` on files it ships | `assets = true` in `compatibility.toml` |
| `audio` | `Larp.Audio.play`, `stop`, `setMasterVolume` | `audio = true` in `compatibility.toml`; the game has no audio hook, so nothing is heard |
| `ui.prompts` | `Larp.UI.prompt` and `removePrompt` | `ui.prompts = true` in `compatibility.toml`; the null backend draws nothing |
| `input` | Nothing today | `input.keyboard`, which no build provides yet |
| `ui` | Nothing today | `ui.overlay`, which no build provides yet |
| `network` | Nothing today | `security.allow_network_access = true` in `config.toml`; there is no network call |

Ask only for what you use. `larphook-cli doctor --root <Larp>` names each
package and shows a `FAIL` when a permission is not allowed by
`compatibility.toml`.

## API

Open [api.html](api.html) and type a name in the filter box to find one call.
The short list:

All calls are on the script thread and none blocks the game.

| Table | Calls |
|---|---|
| `Larp.System` | `hasCapability(name)`, `capabilities()`, `version()`, `lifecycle()` |
| `Larp.Log` | `info`, `warn`, `error`, `debug`, `trace`; `print` goes to `info` |
| `Larp.Events` | `on(name, function)` returns a handle; `off(handle)` |
| `Larp.Timer` | `after(ms, fn)`, `every(ms, fn)`, `cancel(token)` |
| `Larp.Storage` | `set(key, string)`, `get(key)`, `remove(key)`; files live in `data/<id>/` |
| `Larp.Assets` | `read(name)` returns bytes or `nil, "CODE: reason"`; `size(name)` |
| `Larp.Audio` | `play(name, opts)`, `stop(handle)`, `setMasterVolume(v)`, `masterVolume()` |
| `Larp.UI` | `prompt{label, distance, on_activate}`, `removePrompt(id)`, `prompts()` |
| `Larp.Draw` | `text(text, x, y, size)`, `rect(x, y, w, h)`, `clear()`; in LarpCity every call is refused with `UNSUPPORTED` (no draw hook); `larphook-cli mock` records them |
| `Larp.World` | `player()` gives x, y, z and heading; `get(name)`; refused in LarpCity (no world hook); answers from `--values` in the mock |
| `Larp.Time` | `now()` gives milliseconds since the host started (the loader's own clock) |
| `Larp.Input` | `isDown(key)`, `mouse()` gives x and y; refused in LarpCity (no input hook); answers from `--input` in the mock |
| `Larp.OnFrame` | `Larp.OnFrame(function() ... end)`; one callback; never called in LarpCity (no frame hook), called once per frame in the mock |
| `Larp.Config` | The package's `config.toml`, read once at load |
| `Larp.Diagnostics` | `info()` returns module id, counts of errors, timers, subscriptions, sounds, prompts |
| `Larp.OnUnload` | `Larp.OnUnload(function() ... end)`; one callback, runs at reload and exit |

Events emitted today: `framework.ready`, `framework.lifecycle`,
`framework.shutdown`, `mod.enabled`, `mod.reloaded`, `mod.error`. Names such as
`game.ready`, `world.*`, `frame.update` and `input.*` are declared but never
emitted until a verified host hook exists.

`Larp.OnUnload` is the place to cancel timers, unsubscribe and save. An error in
it is logged and does not stop the unload. The old script's callback runs after
the new version starts on a reload.

## Test a mod

The fastest way to see a mod run is `larphook-cli mock path/to/my-mod`. It runs
the mod against a stand-in game on a fake clock: one frame every 16 ms, your
`Larp.OnFrame` callback once per frame, due timers first. It records every
draw, sound, prompt, input read, world read and storage write in order, answers
prompts from a file of answers or from an input script (`2 key.down w`, then
`4 key.up w`), and keeps the first frames on the screen while `--frames-log`
writes every line. It needs no game and no game data. See [MOCK.md](MOCK.md).

1. Start with a sample. `samples/settings-menu`, `samples/event-loop` and
   `samples/asset-permission` each show one thing and unload cleanly. To make
   your own without typing the boilerplate:

   ```text
   larphook-cli new example.hud --dir path/to/mods
   ```

   It writes `mod.toml`, `main.lua` (one event handler, one timer, a clean
   unload) and a `README.md` with a tests note. It refuses a taken id, an
   invalid id and a folder that already holds files, and it never overwrites a
   file. `mods pack` and `mods sign` work on it as it is.
2. Check the package without the game:

   ```text
   larphook-cli mods validate path/to/my-mod
   ```

3. Run it headlessly, with the real loader and the null backends:

   ```text
   larphook-cli run --root path/to/my-mod --seconds 20
   ```

   Timers run on a fast clock, `--event` fires a named event with a JSON
   payload, `--reload` proves hot reload, and the exit code says whether the
   run was clean. See [TESTING_YOUR_MOD.md](TESTING_YOUR_MOD.md).

4. Run the real runtime in a test. The default backends are the null ones:
   `larphook_host::audio::NullAudio` records every call and plays nothing,
   `larphook_host::ui::NullUi` records prompts and draws nothing,
   `larphook_host::draw::NullDraw` refuses every draw and
   `larphook_host::world::NullWorld` refuses every world read, because no
   render or read hook exists. Use `ScriptHost::with_audio`, `with_ui`,
   `with_draw` and `with_world` to pass your own recorder.
   `crates/larphook-runtime/tests/samples.rs` shows a full load, tick, reload
   and shutdown check.
5. Set `hot_reload = true` in `compatibility.toml`, start LarpCity, then save
   a file. The mod reloads after 300 ms of quiet. Deleting the package folder
   unloads it.
6. Read the log: `mods/LarpHook/logs/larphook.log`. Every refusal is one line
   with the mod name, the file, the reason and `To fix: ...`, then the error
   code in brackets. `larphook-cli doctor` shows the log path, its size and the
   last lines. `larphook-cli logs --tail 50` shows more, plus the older files.

## Reload while you work

Hot reload is off by default: turn it on with `hot_reload = true` in
`compatibility.toml`, and turn it off for play, because a reload restarts the
mod and can drop what it was doing.

When a file in a running Lua package changes, the loader waits 300 ms for the
writes to stop, unloads that one package and loads it again. Other packages
keep running. `Larp.Storage` and `Larp.Config` keep their values, because
storage lives in `data/<id>/` and the config file is read again.

If the new version is refused (a broken `mod.toml`, a Lua syntax error, a
permission that is not allowed), the old version keeps running and the log gets
one line with the reason. The same broken files are not tried again until you
change them, so the log does not fill up.

The log rotates on its own: `compatibility.toml` sets `[logging]
max_file_size_mb = 4` and `retained_files = 3`, so at most four files stay.

## Pack and sign

```text
larphook-cli mods pack path/to/my-mod --output you.my-mod-1.0.0.larpmod
larphook-cli mods keygen --key my-signing.key --label "Your name"
larphook-cli mods sign you.my-mod-1.0.0.larpmod --key my-signing.key
larphook-cli mods trust my-signing.pub
```

Keep the private key out of the package and out of version control. A signature
covers the path and SHA-256 of every shipped file; change one file and the
signature no longer matches. A signature proves who made the package, not that
the code is safe.

A user can set `signature = "warn"` or `"require"` in `compatibility.toml`.
`require` refuses an unsigned package, an unknown key and a changed file.

### Which key signs my mod

A signature carries one key id: the first 16 hex digits of the SHA-256 of the
public key. `larphook-cli trust list` prints it as the fingerprint, and a
player who trusts that key sees `trusted (0123456789abcdef)` in `ls`. Any other
key shows `unknown key`.

Publish the fingerprint with the package, and give the public key file a name
a player can type. Then one command fixes it:

```text
larphook-cli trust add you.my-mod.pub
```

`trust add` takes a public key file, or the key as 64 hex characters, or base64
of the same 32 bytes. It checks that the bytes are an ed25519 key before it
writes anything, and it refuses a key that is already trusted. Use one signing
key for all your packages: one entry then trusts every package you sign.

### When a player turns your mod off

A player can run `larphook-cli disable <mod id>` to stop one mod without
removing it. That command writes the id to `[mods] disabled` in the loader's
`config.toml`; your package folder is not touched, and no file in it changes.
The loader then skips your mod and writes one log line. `ls` shows it as
`off (disabled by you)`, and `larphook-cli enable <mod id>` turns it back on. A
mod the player turned off on purpose does not make `ls` exit with 2.

## Check your package before you ship

`larphook-cli ls` reads every package in a Larp folder and says what each one
asks for and whether it would load now, or says `off (disabled by you)`:

```text
larphook-cli ls C:\Larp
larphook-cli ls C:\Larp --json
```

For each package it prints the id, the name, the version, the loader API range
that the mod asks for, the state of its signature, the permissions and whether
it would load now. When it would not, one plain sentence says why: a signature
the policy refuses, a missing permission, a package that fails a check, or a
folder that is not a mod. A package that cannot be read at all is listed with
its folder name and the reason, and the rest still print.

`ls` is read only: it writes nothing and runs no mod script. The packages print
in name order, and the run ends with one line of counts. The exit code is 0
when every package would load and 2 when at least one would not, so a build
script can use it as a check. `--json` prints the same data with a fixed shape.

## Put it in and take it out

Two commands move a package in and out, without opening the folder:

```text
larphook-cli install path/to/my-mod-1.0.0.larpmod --root C:\Larp
larphook-cli uninstall my-mod --root C:\Larp
```

`install` checks the package first, with the same checks that `ls` shows: the
size caps, the path rules, `mod.toml`, the signature policy and the
permissions. A package that would not load is refused, and nothing is written.
When the package is not signed by a trusted key, it prints the mod, the
signature and the permissions, and asks one yes or no question; `--yes`
answers it for a script. It unpacks into a temporary folder and moves that
folder into place in one step, so a failed move leaves the old version as it
was. An older version is refused while a newer one is installed, unless you
add `--force`.

`uninstall` removes the package folder and that mod's storage folder, and says
what it removed. Your config, the log and the other mods stay.

`ls` shows the result straight after either command.

## What cannot be done yet

The game does not allow these, and no API pretends otherwise:

- Read the keyboard or mouse (`input.keyboard`).
- Draw an overlay or a menu (`ui.overlay`).
- Read the player position, the camera, vehicles or world entities.
- Draw a model or an image. `Larp.Assets` reads bytes; it does not render them.
- Play a sound. `Larp.Audio` records calls; the game has no audio hook.
- Use the network. There is no network call, and the permission is refused by
  default.
- Run code after the process is gone. A native plugin panic is caught, but an
  illegal instruction or a hard fault still kills the game.
