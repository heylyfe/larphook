# Test a mod without the game

`larphook-cli mock` runs one mod folder against a stand-in game. The mod loads,
runs and unloads the same way it does in the game, but no game data is needed.
Every call the mod makes is written to a log, so you can see what it did.

This is a developer tool. It is not a game and it is not a player feature.

## Quick start

From the repository root:

```
larphook-cli mock examples/mock-demo \
  --values examples/mock-demo/scene.toml \
  --answers examples/mock-demo/answers.txt
```

The command prints the log, then a summary, then the exit code. Add `--log
mock.log` to write the same lines to a file.

## What the stand-in covers

| What the mod does | What the mock does |
| --- | --- |
| `Larp.Draw.text`, `Larp.Draw.rect`, `Larp.Draw.clear` | Records the text or the shape with its position and size. |
| `Larp.Audio.play`, `stop`, `setMasterVolume` | Records the file name and the volume, then stops it when the mod unloads. |
| `Larp.UI.prompt`, `removePrompt` | Records the label and the distance, and answers the prompt from `--answers`. |
| `Larp.Storage.set`, `get`, `remove` | Uses a real folder on disk, so the next run sees the values. |
| `Larp.Config` | A real `config.toml` from the mod folder. |
| `Larp.Events` and `Larp.Timer` | A fake clock. One jump of `--seconds` fires every timer that falls inside it, once. |
| `Larp.Assets.read`, `size` | Reads the real files of the mod folder. |
| `Larp.World.player`, `Larp.World.get` | Values from the `--values` file. |
| `Larp.Log`, `print`, `Larp.Diagnostics` | The normal log, printed under `mod log:`. |

## The log

One line for each call, in the order the mod made it, with the arguments:

```
01 draw.text "LarpHook mock demo" x=20 y=40 size=16
02 draw.rect x=20 y=60 width=200 height=8
03 audio.play "assets/chime.wav" volume=0.5
04 prompt.add id=1 label="Open the locker" distance=2.5
05 prompt.answer id=1 with="open"
06 world.player
07 world.get "weather"
```

Then the mod's own log lines, the refusals when a mod does not load, and one
summary line:

```
summary: 2 draws, 1 sound(s), 1 prompt(s) answered, 1 timer(s) fired, 0 error(s)
```

The log has no wall-clock time, so two identical runs print the same lines.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Every mod loaded and ran without an error. |
| 1 | A mod was refused, or nothing loaded. Read the `refused:` lines. |
| 2 | A Lua error. Read the `[ERROR]` lines. |
| 3 | A panic was caught. Send the output in a bug report. |

## Options

| Option | What it does |
| --- | --- |
| `--seconds <n>` | How much mod time to run, in one jump. Default 10. A timer due at 10 s fires when you pass 10. |
| `--state <folder>` | Where storage, config and the copied mod live. Default `<mod>/.larphook-mock`. Keep it to run again on the same data. |
| `--answers <file>` | One prompt answer per line, used in order. A line that starts with `#` is a comment. |
| `--values <file>` | World values for `Larp.World`. `weather = "rain"` at the top, and a `[player]` table with `x`, `y`, `z` and `heading`. |
| `--log <file>` | Write the printed log to this file as well. |
| `--event <name>` | Send one framework event after the mods load. |

## A second run sees the first run's storage

Storage lives under `--state`, which defaults to `<mod>/.larphook-mock`. The
first run writes `data/<mod id>/...` there. The second run reads it, so a
counter, a saved setting or a "first run" branch is testable without a game.

The mock skips that folder when it copies the mod, so the state never becomes
part of the package.

## What it refuses

The mock has no game. These calls return `nil` and a reason, or an error line:

- a world value that is not in `--values`: `UNSUPPORTED: the mock has no world value <name>`;
- a prompt with no answer left: it is recorded and not activated;
- a native `.dll` mod: it is refused, because a native plugin needs the game;
- a mod that asks for network access in `mod.toml`: it is refused at load.

`Larp.Draw` and `Larp.World` are new in 0.5.0. In the real loader they answer
with `UNSUPPORTED`, because there is no render hook and no game read hook yet.
The mock is the only place where they do something, and it records instead of
drawing.

## See also

- [TESTING_YOUR_MOD.md](TESTING_YOUR_MOD.md): the manual checks, with the game.
- [MOD_AUTHORS.md](MOD_AUTHORS.md): the manifest, permissions and signing.
- [api.html](api.html): every call, with its errors.
