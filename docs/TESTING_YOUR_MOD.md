# Test your mod without the game

`larphook-cli run` starts a headless host. It uses the real loader and the
null backends, so your mod loads, runs its timers, gets events and unloads the
same way it does in the game. No game is needed and no game file is read.

## Run a mod folder

```text
larphook-cli run --root samples/event-loop
```

`--root` takes one of three folders:

- a mod folder that holds `mod.toml`;
- a folder that holds mod folders;
- a Larp folder with `mods/LarpHook/packages`.

Your mods are copied into a temporary folder, so `run` never writes to your
source. Options:

| Option | Effect |
|---|---|
| `--mod <id>` | Load only this mod id |
| `--seconds <n>` | How many seconds of mod time to run (default 10) |
| `--event <name> [--payload <json>]` | Fire this event after the mods load |
| `--reload <file>` | Write a file back mid-run, to prove hot reload |
| `--simulate-panic <id>` | Load this mod with a stand-in plugin that panics |

The clock is fast. One step is 100 ms of mod time and the steps run back to
back, so a 5 second timer fires many times in a moment. Mod time never comes
from the wall clock, and log timestamps are dropped, so the same command prints
the same lines in the same order. The first lines of the output say the clock
is fast.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Clean: every mod loaded, ran and unloaded |
| 1 | A mod was refused: a broken `mod.toml`, a permission, a missing entry, an unsigned package under a strict policy |
| 2 | A Lua error: a script stopped at load or a callback raised an error |
| 3 | A panic was caught: a native plugin panicked, or a panic reached the host |

The last line names the code and the reason.

## Fire an event

```text
larphook-cli run --root . --event test.ping --payload "{\"text\":\"hello\"}"
```

The payload arrives as the handler's first argument:

```lua
Larp.Events.on("test.ping", function(payload)
    Larp.Log.info("pong " .. tostring(payload.text))
end)
```

The run prints `event test.ping {"text":"hello"}` and then the handler's log
line. Events are queued, so the line appears on the next step.

## Try hot reload

```text
larphook-cli run --root . --seconds 2 --reload main.lua
```

`run` writes the file back with the same bytes, in your folder and in the copy
the runtime watches, so hot reload sees one change and your file is not changed.
The run waits up to 1.5 seconds for the 300 ms debounce and prints one
`file changed, reloaded` line. If no reload is seen, it says so. `--reload` turns hot reload
on for the run; the game still needs `hot_reload = true` in
`compatibility.toml`.

## Check the panic guard

```text
larphook-cli run --root . --simulate-panic your.native-mod
```

A native plugin cannot load without Windows and the game. This option loads a
stand-in plugin that panics in `LarpHook_PluginInit`, so you can see that the
guard catches it, that the other mods keep running, and that the exit code is 3.
It is a test stand-in, not your DLL.

## What only the game can show

This is not the game. `run` uses null backends: no window, no sound, no
drawing, no game state, no input. These stay untestable here:

- anything drawn on screen (`Larp.UI` prompts, the overlay);
- anything heard (`Larp.Audio`);
- player, camera, world and entity reads, which the null host refuses with
  `UNSUPPORTED`;
- the real frame timing, the real build hash, and how the loader behaves when
  LarpCity starts and stops;
- a signed package under `signature = "require"` combined with the game's own
  trust store, because `run` turns signature checks off.

Everything else — `mod.toml`, permissions, dependencies, Lua limits, storage,
timers, events, unload and hot reload — is the same code the game runs.
