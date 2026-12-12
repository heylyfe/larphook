# Mock Demo

One small mod that uses every part of the loader a stand-in game can serve:
drawing, audio, prompts, storage, config, events, timers, assets and world
reads. It needs no game and no game data.

## Run it

From the repository root:

```
larphook-cli mock examples/mock-demo \
  --values examples/mock-demo/scene.toml \
  --answers examples/mock-demo/answers.txt
```

The first lines are the calls the stand-in game recorded, in order:

```
01 draw.text "LarpHook mock demo" x=20 y=40 size=16
02 draw.rect x=20 y=60 width=200 height=8
03 audio.play "assets/chime.wav" volume=0.5
04 prompt.add id=1 label="Open the locker" distance=2.5
05 prompt.answer id=1 with="open"
06 world.player
07 world.get "weather"
08 prompt.remove id=1
09 audio.stop handle=1
```

Lines 08 and 09 come from the unload: the prompt and the sound are removed
when the mod stops. Then the mod's own log lines, a summary and the exit code.

## What to look at

- `scene.toml` sets the player position and the weather. Change a value and run
  again; the log line changes but nothing else does.
- `answers.txt` holds one prompt answer, `open`. Remove it and the prompt is
  recorded but not answered.
- `assets/chime.wav` is a stand-in file. The mock records the name and plays
  nothing, so its content does not matter.
- A second run reads the storage of the first. `Larp.Storage` counts the runs in
  `examples/mock-demo/.larphook-mock/`. Delete that folder to start again.

## Permissions

`mod.toml` asks for `storage`, `assets`, `audio` and `ui.prompts`. Take one away
and the call fails with `PERMISSION_DENIED` in the mod log. Add `network = true`
and the mod is refused at load, because the stand-in game has no network.

See [docs/MOCK.md](../../docs/MOCK.md) for every option.
