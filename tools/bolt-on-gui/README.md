# Bolt-On loadout editor

A loadout editor for the Bolt-On mod. It runs in a browser from `file://`, with
no server, no build step and no network.

**It is not an in-game menu.** LarpHook gives a mod no render hook and no input
hook, so a mod cannot draw or click inside LarpCity. The game build is unknown
to `compatibility.toml`, and the `ui.overlay` capability is off. This editor is
the working substitute: it writes the same `config.toml` the mod reads.

## Use it

1. Open `bolt-on-editor.html` in a browser. It is one file with the CSS, the
   scripts and the catalogue inside, so it needs no server. `index.html` is the
   source page; run `node build.js` to rebuild the single file.
2. Pick a gun family, then one part per slot.
3. Read the sheet. Green is a gain, red is a loss, and the last line is the net
   change against the stock gun.
4. Press **Export config.toml** and put the file at
   `Larp\mods\LarpHook\packages\bolt-on\config.toml`.
5. Start the game. The mod logs the plan and the change lines.

The editor remembers your loadout in `localStorage`. **Reset** clears every
slot. **Copy summary** copies the same lines the mod logs.

## Files

| File | What it is |
|---|---|
| `bolt-on-editor.html` | The file to open. Built from the files below by `build.js`. |
| `build.js` | Inlines `style.css`, `logic.js`, `app.js` and `thumbs.json` into `bolt-on-editor.html`. |
| `thumbs.json` | One 200 px JPEG per item as a data URI, made by `make_thumbs.py`. |
| `make_thumbs.py` | Compresses `../bolt-on-models/out/thumbs/*.png` into `thumbs.json`. |
| `index.html` | The source page. It also carries a copy of the catalogue, because a browser cannot read a local JSON file from `file://`. |
| `catalogue.json` | The catalogue, copied from `examples/bolt-on/main.lua`. This is the file to edit. |
| `embed.js` | Copies `catalogue.json` into `index.html`. Run it after every catalogue change. |
| `logic.js` | The stat maths. Same rules as the mod: percent effects add to stock 100, zoom and pen are absolute, a stance adds the conditional effects. |
| `app.js` | Page wiring: pickers, sheet, storage, export. |
| `style.css` | Dark theme, readable at 360 px, visible focus rings. |
| `verify.js` | Checks the catalogue against `main.lua` and the page. |
| `test-logic.js` | Checks the maths against the mod's shipped example. |

## Checks

```bash
node embed.js      # after a catalogue change
py -3 make_thumbs.py  # after new model thumbnails
node build.js      # rebuild bolt-on-editor.html
cargo test -p larphook-runtime --test bolt_on the_gui_catalogue_matches_the_mod
node verify.js     # 47 items, prices, effects, tags, conflicts, no network
node test-logic.js # shipped rifle gives 93/60/92/91/117/112/28/150/79/1.20/1
```

`verify.js` reads `examples/bolt-on/main.lua` and compares every `add(...)` call
with `catalogue.json`. It also fails when `index.html` holds a stale copy of the
catalogue, when a slot has no family list, or when the page loads anything from
the network.

## Limits

- Fit is a rule check, not a model check. The editor says a part fits when the
  mod's family table says so. It has no gun meshes.
- The editor plans aim stance by default. The stance selector shows what the
  mod's planner would do for hip and braced; the mod's `config.toml` path always
  uses aim, so keep the selector on **Aim** for an exported file.
- No save file and no game memory is touched. The mod itself still returns
  `UNSUPPORTED` when it tries to apply a loadout.

## Export format

```toml
# Bolt-On loadout. Written by tools/bolt-on-gui.
family = "rifle"
rounds = 30

[items]
muzzle = "muzzle.suppressor"
barrel = "barrel.long"
```

Slots you leave on stock are left out, so the game keeps the stock part.
