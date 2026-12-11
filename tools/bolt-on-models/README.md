# Bolt-On models

Blender models for every attachment in `examples/bolt-on`. One script builds
them from primitives, exports a GLB per item, and renders proof images.

## Run

```text
"C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" ^
  --background --python tools/bolt-on-models/build_models.py
```

The script is deterministic. It writes:

| Path | What |
|---|---|
| `out/glb/<id>.glb` | one mesh per catalogue item, 47 files |
| `out/renders/<slot>.png` | contact sheet per slot, 1024x768 |
| `out/renders/fit-<family>.png` | proxy gun with parts fitted, one per family |
| `out/renders/on-gun/<id>.png` | each mounted part on a rifle, 39 files |
| `out/bolt-on.blend` | library scene, one row per slot |
| `out/manifest.json` | item count, file sizes, fit table, failures |

54 renders in total: 9 slot sheets, 6 family fits, 39 on-gun shots. Ammo and
paint have no mount, so they appear only in their sheets.

## Conventions

- 1 unit = 1 metre.
- `+X` is forward, `+Z` is up.
- Every part's origin is its mounting datum. Place a part with one transform.
- Rail parts use an M1913 profile: 21.2 mm wide, 7 mm tall, 10 mm slot pitch.

| Slot | Datum | Part grows |
|---|---|---|
| muzzle | barrel tip, on the bore axis | `+X` |
| barrel | chamber face, on the bore axis | `+X` |
| optic | top of the rail | `+Z` |
| underbarrel | bottom of the rail | `-Z` |
| magazine | top of the magazine well | `-Z` |
| stock | rear of the receiver | `-X` |
| ammo | base of the cartridge, standing up | `+Z` |
| charm | top of the charm ring | `-Z` |
| paint | centre of the chip | flat |

## Fit

The script uses the mod's fit table:

- barrel, underbarrel, stock: smg, rifle, sniper, lmg
- magazine: all but shotgun
- muzzle, optic, ammo, charm, paint: all six

The six proxy guns are primitives: receiver, top rail with teeth, barrel,
grip, magazine well and an underside rail. They are sized per family, not
copied from the game.

## Materials

Every part uses shared Principled BSDF materials. Renders use EEVEE with a
key, fill and rim light, so metallic surfaces show highlights and roughness
reads on the surface.

| Material | Used on | Metallic | Roughness |
|---|---|---|---|
| Dark anodised | muzzle bodies, optic housings | 1.0 | 0.30 |
| Steel | rings, caps, rails, screws | 1.0 | 0.26 |
| Blued steel | barrels | 1.0 | 0.20 |
| Polymer | grips, magazines, stocks | 0.0 | 0.62 |
| Rubber | butt pads, bipod feet, slings | 0.0 | 0.92 |
| Glass | optic lenses | 0.0 | 0.04, transmission 0.95 |
| Brass | cases, charms, rim | 1.0 | 0.28 |
| Copper | bullet tips | 1.0 | 0.30 |

## Limits

- **No real gun meshes.** The repo has no game weapon models, and the game
  files are packed and encrypted. The fit shown here is geometric: a part sits
  on the proxy rail or barrel. It is not proof of fit on a real gun.
- **Not in game.** These are Blender files. The game was not launched, and
  nothing here is loaded by LarpHook.
- **Primitives only.** Shapes are boxes, cylinders and cones. They read as
  attachments at a glance, not as final art.
- **No image textures.** Surfaces use material values only: dark anodised
  aluminium, steel, blued steel, polymer, rubber, glass, brass and copper.

## Add an item

Add one row to `ITEMS` in `build_models.py` with the id, slot, key, name,
price and the effects that shape the model. Add a branch in that slot's
builder if the shape is new. Run the script again.
