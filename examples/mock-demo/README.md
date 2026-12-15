# Mock Demo

One small mod that uses every part of the loader a stand-in game can serve:
a frame loop, drawing, input, audio, prompts, storage, config, events, timers,
assets and world reads. It needs no game and no game data.

## Run it

From the repository root:

```powershell
larphook-cli mock examples/mock-demo --values examples/mock-demo/scene.toml --input examples/mock-demo/input.txt
```

The first lines are the calls the stand-in game recorded, each with its frame:

```
f0000 audio.play "assets/chime.wav" volume=0.5
f0000 prompt.add id=1 label="Open the locker" distance=2.5
f0001 input.isDown "p"
f0001 draw.clear
f0001 draw.text "countdown 2.98" x=20 y=40 size=16
f0001 draw.rect x=24 y=60 width=20 height=20
f0002 input.key.down key=p
f0002 draw.rect x=28 y=60 width=20 height=20
f0002 draw.text "paused" x=20 y=90 size=16
f0003 input.key.up key=p
f0003 draw.rect x=32 y=60 width=20 height=20
f0004 input.prompt.choose id=1 with="open"
f0005 input.mouse.click button=left x=640 y=360
```

The shape moves 4 points to the right on each frame, the countdown text falls,
and the `p` key toggles the `paused` line. The prompt is answered at frame 4 and
the mouse is clicked at frame 5. Then the mod's own log lines, a summary and the
exit code.

## Flags worth trying

- `--frames 5` keeps the run short; `--frames-log every.log` writes every line.
- `--step-ms 100` gives the mod a slower clock, so the countdown falls faster.
- `--input` takes any script. Try `2 key.down p` alone: the key stays down and
  the mod never toggles back.

## What to look at

- `scene.toml` sets the player position and the weather. Change a value and run
  again; the log line changes but nothing else does.
- `answers.txt` holds one prompt answer, `open`, for the other way to answer a
  prompt. Pass one of `--answers` or `--input`, not both.
- `assets/chime.wav` is a stand-in file. The mock records the name and plays
  nothing, so its content does not matter.
- A second run reads the storage of the first. `Larp.Storage` counts the runs in
  `examples/mock-demo/.larphook-mock/`. Delete that folder to start again.

## Permissions

`mod.toml` asks for `storage`, `assets`, `audio`, `input` and `ui.prompts`. Take
one away and the call fails with `PERMISSION_DENIED` in the mod log. Add
`network = true` and the mod is refused at load, because the stand-in game has
no network.

See [docs/MOCK.md](../../docs/MOCK.md) for every option.
