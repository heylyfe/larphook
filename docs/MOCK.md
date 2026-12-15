# Test a mod without the game

`larphook-cli mock` runs mod folders against a stand-in game. A mod loads, runs
and unloads the same way it does in the game, but no game data is needed. The
stand-in runs a frame loop on a fake clock, feeds key and mouse input from a
script, and writes one log line for every call a mod makes. Give more than one
folder to run several mods together, the way a player does.

This is a developer tool. It is not a game and it is not a player feature.

## Quick start

From the repository root:

```powershell
larphook-cli mock examples/mock-demo --values examples/mock-demo/scene.toml --input examples/mock-demo/input.txt
```

With no flags the run lasts 3 seconds of fake time: 188 frames of 16 ms.

Several mods share one session:

```
larphook-cli mock mods/a mods/b mods/c --frames 60
```

The command prints the first frames, a summary and the exit code. Add `--log
mock.log` to write what you see, and `--frames-log every.log` to write every
recorded call.

## The frame loop

Each frame does three things, in this order:

1. every mod gets its input lines for that frame, in load order;
2. every timer that is due runs, in load order;
3. every mod's `Larp.OnFrame` callback runs once, in load order.

A timer that is due earlier runs first, so a timer due at 8 ms does not wait for
a mod whose frame is longer. Two timers due at the same moment run in load
order. The log puts the mod id in brackets on every line, so the order is easy
to check.

`Larp.Time.now()` reports the fake clock, so the value grows by the step on
each frame. A shape that moves, a countdown or a state machine is testable.

| Option | What it does |
| --- | --- |
| `--frames <n>` | How many frames to run. Overrides `--seconds`. |
| `--seconds <n>` | Seconds of fake time. Default 3. |
| `--step-ms <n>` | Fake time one frame adds. Default 16. Allowed 1 to 1000. |
| `--frames-log <file>` | Write every recorded call, not only the first frames. |

A run is capped at 100 000 frames, so a typo cannot start a job that never
ends. A frame hook that never returns is stopped by the Lua instruction
budget: the run prints `LIMIT_EXCEEDED`, unloads that mod and lets the others
finish.

## The input script

`--input` takes a text file, one line per event. The first word is the frame,
the second the event, then its arguments. Empty lines and lines that start with
`#` are skipped.

```
2 key.down p
3 key.up p
4 prompt.choose open
5 mouse.click left 640 360
8 mouse.move 320 200
```

When the run has more than one mod, put the mod id after the frame. Input then
reaches only that mod:

```
2 example.clock key.down p
2 example.hud mouse.move 320 200
```

A line with no mod id is refused when several mods run, because the mock cannot
guess which mod was meant. With one mod, the short form above still works.

| Event | Arguments | Meaning |
| --- | --- | --- |
| `key.down` | key | The key is held from this frame. |
| `key.up` | key | The key is released on this frame. |
| `mouse.move` | x y | The mouse position. |
| `mouse.click` | button x y | The button is down for this frame only, and the mouse moves. |
| `prompt.choose` | answer | Answer the oldest prompt that has no answer yet. |

A key holds until its `key.up` line, as a player expects. A click lasts one
frame. A name the mock does not know, or a `prompt.choose` with no prompt
waiting, stops the run with a clear message and a nonzero exit code.

## What the stand-in covers

| What the mod does | What the mock does |
| --- | --- |
| `Larp.OnFrame` | Calls it once per frame on the fake clock. |
| `Larp.Draw.text`, `Larp.Draw.rect`, `Larp.Draw.clear` | Records the text or the shape with its position and size. A draw outside a frame is refused. |
| `Larp.Input.isDown`, `Larp.Input.mouse` | Answers from the input script, and records the question. |
| `Larp.Time.now` | The fake clock, in milliseconds. |
| `Larp.Audio.play`, `stop`, `setMasterVolume` | Records the file name and the volume, then stops it when the mod unloads. |
| `Larp.UI.prompt`, `removePrompt` | Records the label and the distance, and answers the prompt from `--answers` or from the input script. |
| `Larp.Storage.set`, `get`, `remove` | Uses a real folder on disk, so the next run sees the values. |
| `Larp.Config` | A real `config.toml` from the mod folder. |
| `Larp.Events` and `Larp.Timer` | Framework events, and timers that run on the fake clock. |
| `Larp.Assets.read`, `size` | Reads the real files of the mod folder. |
| `Larp.World.player`, `Larp.World.get` | Values from the `--values` file. |
| `Larp.Log`, `print`, `Larp.Diagnostics` | The normal log, printed under `mod log:`. |

## The log

One line for each call, in order, with its frame, the mod that made the call,
and its arguments. Frame `f0000` is the load, before the first frame:

```
f0000 [example.mock-demo] audio.play "assets/chime.wav" volume=0.5
f0000 [example.mock-demo] prompt.add id=1 label="Open the locker" distance=2.5
f0001 [example.mock-demo] input.isDown "p"
f0001 [example.mock-demo] draw.clear
f0001 [example.mock-demo] draw.text "countdown 2.98" x=20 y=40 size=16
f0001 [example.mock-demo] draw.rect x=24 y=60 width=20 height=20
f0002 [example.mock-demo] input.key.down key=p
f0002 [example.mock-demo] draw.rect x=28 y=60 width=20 height=20
```

Then the mods' own log lines, the refusals when a mod does not load, one
summary line for the run, and one line for each mod:

```
summary: 5 frame(s), 19 draws, 1 sound(s), 1 prompt(s) answered, 0 timer(s) fired, 4 input event(s), 0 error(s)
per mod:
  example.mock-demo: 5 frame(s), 19 call line(s), 0 error(s)
exit 0: clean
```

Each mod line says how many frames the mod ran, how many lines it has in the
log, and how many errors it caused.

The log has no wall-clock time, so two identical runs print the same lines.

## A readable screen, and every line in a file

A mod that draws each frame would flood a terminal. The screen shows the calls
of the first five frames in full, then one line that says how many frames and
draws the rest holds. The mod's log is cut at 20 lines. `--frames-log <file>`
writes every recorded call and the summary, so nothing is lost.

## Several mods at once

The loader runs more than one mod. Each one keeps its own data, so a mistake in
one mod cannot reach another:

| What is separate | What it means |
| --- | --- |
| Lua state | A global name in one mod is `nil` in another. |
| Storage | `data/<mod id>/` per mod. The same key holds one value per mod. |
| Config | Each mod reads its own `config.toml`. |
| Assets | Each mod reads files inside its own package folder. |
| Timers | A timer belongs to the mod that set it, and fires once. |

One mod cannot starve the others. When a mod breaks a rule, errors in its frame
hook or spends its instruction budget, the stand-in writes one `stopped: <mod
id>: frame <n>:` line, unloads that mod, and lets the other mods finish every
frame. The run still exits nonzero, so a script sees the failure.

The mock copies the folders it was given into `--state` and removes any other
package there, so a folder from an older run cannot join this one. The loader
sorts packages by mod id, so that is the order the mods run in. When the
command lists them in a different order, the run says so in one `note:` line.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Every mod loaded and ran without an error. |
| 1 | A mod was refused, nothing loaded, or an input line stopped the run. |
| 2 | A Lua error, a draw outside a frame, or a frame budget spent. The other mods still run, and the run exits 2 at the end. Read the `[ERROR]` lines and the `stopped:` lines. |
| 3 | A panic was caught. Send the output in a bug report. |

When one mod fails, the run exits with the worst code of the run: 2 for a Lua
error even when the other mods were clean, and 3 for a panic. A refusal at load
gives 1 only when no run-time error happened.

## Options

| Option | What it does |
| --- | --- |
| `--state <folder>` | Where storage, config and the copied mods live. Default `<first mod folder>/.larphook-mock`. Keep it to run again on the same data. |
| `--answers <file>` | One prompt answer per line, used in order when a prompt is added. |
| `--values <file>` | World values for `Larp.World`. `weather = "rain"` at the top, and a `[player]` table with `x`, `y`, `z` and `heading`. |
| `--event <name>` | Send one framework event after the mods load. |

## A second run sees the first run's storage

Storage lives under `--state`, which defaults to the first mod folder's
`.larphook-mock`. The first run writes `data/<mod id>/...` there. The second run
reads it, so a counter, a saved setting or a "first run" branch is testable
without a game. With several mods, each one keeps its own folder there.

The mock skips that folder when it copies the mod, so the state never becomes
part of the package.

## What it refuses

The mock has no game. These calls return `nil` and a reason, or stop the run:

- a draw before the first frame or after the last: `UNSUPPORTED: draw calls must come from Larp.OnFrame`, and exit 2;
- a world value that is not in `--values`: `UNSUPPORTED: the mock has no world value <name>`;
- a prompt with no answer left: it is recorded and not activated;
- a native `.dll` mod: it is refused, because a native plugin needs the game;
- a mod that asks for network access in `mod.toml`: it is refused at load.

`Larp.Draw`, `Larp.World`, `Larp.Input` and `Larp.OnFrame` exist in the real
loader too. Without a game hook they refuse every call with `UNSUPPORTED`, and
no frame ever runs, so `Larp.OnFrame` never calls back. The mock is the only
place where they do something, and it records instead of drawing.

## See also

- [TESTING_YOUR_MOD.md](TESTING_YOUR_MOD.md): the manual checks, with the game.
- [MOD_AUTHORS.md](MOD_AUTHORS.md): the manifest, permissions and signing.
- [API_REFERENCE.md](API_REFERENCE.md): every call, with its errors.
