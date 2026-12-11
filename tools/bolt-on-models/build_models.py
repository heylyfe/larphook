"""Build Bolt-On attachment models with Blender, headless.

Run:
  "C:\\Program Files\\Blender Foundation\\Blender 5.3\\blender.exe" \
      --background --python tools/bolt-on-models/build_models.py

Outputs:
  out/glb/<id>.glb        one mesh per catalogue item
  out/renders/<slot>.png  contact sheet per slot
  out/renders/fit-<family>.png  proxy gun with parts fitted
  out/bolt-on.blend       library scene with every item in a grid
  out/manifest.json       what was built and what fitted

Conventions: 1 unit = 1 metre, +X forward, +Z up. Every part's origin is its
mounting datum, so a part can be placed with one transform. Rail parts use an
M1913 profile: 21.2 mm wide, 7 mm tall, 10 mm slot pitch.

No game asset is used. The proxy guns are primitives. The fit shown here is
geometric only: the repo has no real gun meshes, and the game was not launched.
"""

import json
import math
import os
import sys
import traceback

import bpy
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "out")
GLB_DIR = os.path.join(OUT, "glb")
RENDER_DIR = os.path.join(OUT, "renders")

RAIL_W = 0.0212
RAIL_H = 0.007
RAIL_PITCH = 0.010

FAMILIES = ["pistol", "smg", "rifle", "sniper", "lmg", "shotgun"]

FITS = {
    "muzzle": FAMILIES,
    "barrel": ["smg", "rifle", "sniper", "lmg"],
    "optic": FAMILIES,
    "underbarrel": ["smg", "rifle", "sniper", "lmg"],
    "magazine": ["pistol", "smg", "rifle", "sniper", "lmg"],
    "stock": ["smg", "rifle", "sniper", "lmg"],
    "ammo": FAMILIES,
    "charm": FAMILIES,
    "paint": FAMILIES,
}

# id, slot, key, name, price, effects that shape the model
ITEMS = [
    ("muzzle.none", "muzzle", "none", "Bare muzzle", 0, {}),
    ("muzzle.suppressor", "muzzle", "suppressor", "Suppressor", 1200,
     {"noise": -55, "range": -12}),
    ("muzzle.oilcan", "muzzle", "oilcan", "Oil-can suppressor", 250,
     {"noise": -45, "range": -18}),
    ("muzzle.compensator", "muzzle", "compensator", "Compensator", 700,
     {"recoil": -18, "spread": 6}),
    ("muzzle.brake", "muzzle", "brake", "Muzzle brake", 800,
     {"recoil": -24, "noise": 25}),
    ("muzzle.flashhider", "muzzle", "flashhider", "Flash hider", 300,
     {"spread": -6}),
    ("barrel.none", "barrel", "none", "Stock barrel", 0, {}),
    ("barrel.long", "barrel", "long", "Long barrel", 900,
     {"range": 18, "damage": 6}),
    ("barrel.short", "barrel", "short", "Short barrel", 600,
     {"range": -14, "spread": 8}),
    ("barrel.heavy", "barrel", "heavy", "Heavy barrel", 850,
     {"recoil": -14, "spread": -8}),
    ("barrel.light", "barrel", "light", "Light barrel", 700,
     {"move": 8}),
    ("optic.irons", "optic", "irons", "Iron sights", 0, {"zoom": 1.0}),
    ("optic.reddot", "optic", "reddot", "Red dot", 500, {"zoom": 1.2}),
    ("optic.holo", "optic", "holo", "Holographic sight", 750, {"zoom": 1.4}),
    ("optic.prism2x", "optic", "prism2x", "2x prism", 900, {"zoom": 2.0}),
    ("optic.scope4x", "optic", "scope4x", "4x scope", 1500, {"zoom": 4.0}),
    ("optic.scope8x", "optic", "scope8x", "8x scope", 2400, {"zoom": 8.0}),
    ("optic.thermal", "optic", "thermal", "Thermal scope", 6000, {"zoom": 3.0}),
    ("optic.nightvision", "optic", "nightvision", "Night vision", 3000,
     {"zoom": 1.6}),
    ("optic.canted", "optic", "canted", "Canted sight", 350, {}),
    ("underbarrel.none", "underbarrel", "none", "Nothing", 0, {}),
    ("underbarrel.angled", "underbarrel", "angled", "Angled grip", 400,
     {"recoil": -8}),
    ("underbarrel.vertical", "underbarrel", "vertical", "Vertical grip", 450,
     {"recoil": -14}),
    ("underbarrel.bipod", "underbarrel", "bipod", "Bipod", 800, {"ads": 10}),
    ("underbarrel.laser", "underbarrel", "laser", "Laser", 600, {"move": -1}),
    ("underbarrel.flashlight", "underbarrel", "flashlight", "Flashlight", 250,
     {"move": -2}),
    ("underbarrel.sling", "underbarrel", "sling", "Sling", 200, {"move": 2}),
    ("magazine.standard", "magazine", "standard", "Standard magazine", 0, {}),
    ("magazine.extended", "magazine", "extended", "Extended magazine", 500,
     {"capacity": 50}),
    ("magazine.drum", "magazine", "drum", "Drum magazine", 1400,
     {"capacity": 150}),
    ("magazine.quickdraw", "magazine", "quickdraw", "Quick-draw magazine", 650,
     {"reload": -25}),
    ("magazine.taped", "magazine", "taped", "Taped pair", 150,
     {"capacity": 100}),
    ("stock.standard", "stock", "standard", "Stock stock", 0, {}),
    ("stock.heavy", "stock", "heavy", "Heavy stock", 600, {"recoil": -20}),
    ("stock.light", "stock", "light", "Light stock", 550, {"move": 6}),
    ("stock.folding", "stock", "folding", "Folding stock", 400, {"ads": -8}),
    ("stock.riser", "stock", "riser", "Cheek riser", 350, {"spread": -8}),
    ("ammo.standard", "ammo", "standard", "Standard ammo", 0, {"pen": 1}),
    ("ammo.ap", "ammo", "ap", "Armour-piercing ammo", 400, {"pen": 2}),
    ("ammo.hollow", "ammo", "hollow", "Hollow-point ammo", 350, {"pen": 0}),
    ("ammo.tracer", "ammo", "tracer", "Tracer ammo", 150, {"pen": 1}),
    ("ammo.rubber", "ammo", "rubber", "Rubber ammo", 200, {"pen": 0}),
    ("ammo.subsonic", "ammo", "subsonic", "Subsonic ammo", 300, {"pen": 1}),
    ("charm.brass-olive", "charm", "brass-olive", "Brass olive", 150, {}),
    ("charm.spent-case", "charm", "spent-case", "Spent case", 60, {}),
    ("paint.olive", "paint", "olive", "Olive paint", 300, {}),
    ("paint.worn", "paint", "worn", "Worn paint", 450, {}),
]

# ---------------------------------------------------------------- scene helpers

def wipe():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for block in (bpy.data.meshes, bpy.data.curves, bpy.data.materials):
        for unused in list(block):
            if unused.users == 0:
                block.remove(unused)


# Real surface materials. Values are for a Principled BSDF: base colour in
# linear space, roughness, metallic, plus optional transmission and IOR.
PALETTE = {
    "anodised": ((0.075, 0.078, 0.085), 0.30, 1.0, {}),
    "steel": ((0.46, 0.47, 0.49), 0.26, 1.0, {}),
    "blued": ((0.085, 0.090, 0.100), 0.20, 1.0, {}),
    "alu": ((0.66, 0.67, 0.69), 0.34, 1.0, {}),
    "polymer": ((0.055, 0.058, 0.062), 0.62, 0.0, {}),
    "polymer_tan": ((0.34, 0.29, 0.20), 0.66, 0.0, {}),
    "rubber": ((0.028, 0.028, 0.030), 0.92, 0.0, {}),
    "glass": ((0.80, 0.88, 0.92), 0.04, 0.0, {"transmission": 0.95, "ior": 1.52}),
    "brass": ((0.76, 0.58, 0.24), 0.28, 1.0, {}),
    "copper": ((0.74, 0.40, 0.24), 0.30, 1.0, {}),
    "olive": ((0.22, 0.24, 0.13), 0.55, 0.0, {}),
    "worn": ((0.28, 0.28, 0.26), 0.72, 0.55, {}),
}


def material(name, rgb=None, rough=0.55, metal=0.5, **extra):
    existing = bpy.data.materials.get(name)
    if existing:
        return existing
    if rgb is None:
        rgb, rough, metal, extra = PALETTE[name]
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    node = mat.node_tree.nodes.get("Principled BSDF")
    if node:
        node.inputs["Base Color"].default_value = (*rgb, 1.0)
        node.inputs["Metallic"].default_value = metal
        node.inputs["Roughness"].default_value = rough
        if extra.get("transmission"):
            node.inputs["Transmission Weight"].default_value = extra["transmission"]
        if extra.get("ior"):
            node.inputs["IOR"].default_value = extra["ior"]
    mat.diffuse_color = (*rgb, 1.0)
    mat.roughness = rough
    mat.metallic = metal
    return mat


def finish(obj, mat):
    obj.data.materials.append(mat)
    bpy.ops.object.select_all(action="DESELECT")
    obj.select_set(True)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    return obj


def box(name, size, loc, rot=(0, 0, 0), mat=None):
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=loc, rotation=rot)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = size
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    return finish(obj, mat)


def cyl(name, radius, depth, loc, axis="X", rot=(0, 0, 0), verts=24, mat=None):
    base = {"X": (0, math.pi / 2, 0), "Y": (math.pi / 2, 0, 0), "Z": (0, 0, 0)}[axis]
    bpy.ops.mesh.primitive_cylinder_add(
        vertices=verts, radius=radius, depth=depth, location=loc,
        rotation=(base[0] + rot[0], base[1] + rot[1], base[2] + rot[2]),
    )
    obj = bpy.context.active_object
    obj.name = name
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    return finish(obj, mat)


def cone(name, r1, r2, depth, loc, axis="X", rot=(0, 0, 0), verts=24, mat=None):
    base = {"X": (0, math.pi / 2, 0), "Y": (math.pi / 2, 0, 0), "Z": (0, 0, 0)}[axis]
    bpy.ops.mesh.primitive_cone_add(
        vertices=verts, radius1=r1, radius2=r2, depth=depth, location=loc,
        rotation=(base[0] + rot[0], base[1] + rot[1], base[2] + rot[2]),
    )
    obj = bpy.context.active_object
    obj.name = name
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    return finish(obj, mat)


def join(objs, name):
    bpy.ops.object.select_all(action="DESELECT")
    for obj in objs:
        obj.select_set(True)
    bpy.context.view_layer.objects.active = objs[0]
    bpy.ops.object.join()
    obj = bpy.context.active_object
    obj.name = name
    return obj


def label(body, size, loc):
    bpy.ops.object.text_add(location=loc, rotation=(math.pi / 2, 0, 0))
    obj = bpy.context.active_object
    obj.data.body = body
    obj.data.size = size
    obj.data.align_x = "CENTER"
    obj.data.align_y = "CENTER"
    obj.data.materials.append(material("label", (0.05, 0.05, 0.06), 0.8, 0.0))
    return obj


# Which real material each slot uses for its body, trim and hard parts.
SLOT_MATERIALS = {
    "muzzle": ("anodised", "steel", "steel"),
    "barrel": ("blued", "steel", "steel"),
    "optic": ("anodised", "polymer", "steel"),
    "underbarrel": ("polymer", "polymer", "steel"),
    "magazine": ("polymer", "polymer", "steel"),
    "stock": ("polymer", "polymer", "steel"),
    "ammo": ("copper", "brass", "brass"),
    "charm": ("brass", "brass", "brass"),
    "paint": ("olive", "worn", "steel"),
}


def item_materials(item):
    body, trim, steel = (material(name) for name in SLOT_MATERIALS[item[1]])
    return body, trim, steel, material("rubber"), material("glass")


# ---------------------------------------------------------------- part builders

def build_muzzle(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = [cyl("collar", 0.0125, 0.028, (0.014, 0, 0), mat=steel)]
    if key == "none":
        objs.append(cyl("thread", 0.0095, 0.022, (0.033, 0, 0), mat=trim))
        return join(objs, "muzzle.none")
    if key == "suppressor":
        length = 0.20
        objs.append(cyl("body", 0.019, length, (0.028 + length / 2, 0, 0), mat=body))
        objs.append(cyl("cap", 0.0195, 0.007, (0.028 + length - 0.003, 0, 0), mat=trim))
        for i in range(3):
            objs.append(cyl("band", 0.0194, 0.004, (0.06 + i * 0.055, 0, 0), mat=trim))
    elif key == "oilcan":
        length = 0.13
        objs.append(cyl("body", 0.026, length, (0.028 + length / 2, 0, 0), mat=body, verts=16))
        objs.append(cyl("cap", 0.027, 0.006, (0.028 + length - 0.003, 0, 0), mat=trim))
    elif key == "compensator":
        length = 0.075
        objs.append(box("body", (length, 0.030, 0.030), (0.028 + length / 2, 0, 0), mat=body))
        for i in range(3):
            objs.append(box("vent", (0.008, 0.034, 0.006),
                            (0.040 + i * 0.016, 0, 0.010), mat=trim))
        objs.append(box("port", (0.006, 0.032, 0.012),
                        (0.028 + length - 0.006, 0, 0), mat=trim))
    elif key == "brake":
        length = 0.055
        objs.append(box("body", (length, 0.032, 0.028), (0.028 + length / 2, 0, 0), mat=body))
        for side in (-1, 1):
            objs.append(box("plate", (length * 0.8, 0.004, 0.036),
                            (0.028 + length / 2, side * 0.018, 0), mat=trim))
    elif key == "flashhider":
        length = 0.06
        objs.append(cyl("ring", 0.014, 0.012, (0.034, 0, 0), mat=steel))
        for i in range(3):
            angle = i * 2 * math.pi / 3
            objs.append(box("prong", (length, 0.005, 0.006),
                            (0.036 + length / 2, 0.010 * math.cos(angle),
                             0.010 * math.sin(angle)), mat=trim))
    return join(objs, item[0])


def build_barrel(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = [cyl("chamber", 0.017, 0.05, (0.025, 0, 0), mat=steel)]
    length = {"none": 0.30, "long": 0.46, "short": 0.18, "heavy": 0.36, "light": 0.36}[key]
    radius = {"none": 0.0100, "long": 0.0095, "short": 0.0095,
              "heavy": 0.0135, "light": 0.0078}[key]
    objs.append(cyl("tube", radius, length, (0.05 + length / 2, 0, 0), mat=body))
    if key == "heavy":
        for i in range(4):
            objs.append(cyl("fin", radius + 0.0025, 0.012,
                            (0.09 + i * 0.06, 0, 0), mat=trim))
    if key == "light":
        for i in range(3):
            objs.append(box("cut", (0.045, 0.004, 0.004),
                            (0.11 + i * 0.09, 0, radius), mat=trim))
    if key == "long":
        objs.append(cyl("crown", radius + 0.0015, 0.008,
                        (0.05 + length - 0.004, 0, 0), mat=trim))
    return join(objs, item[0])


def rail_clamp(mat, z):
    objs = [
        box("clamp", (0.050, RAIL_W + 0.012, 0.010), (0, 0, z), mat=mat),
        box("jaw", (0.040, RAIL_W + 0.020, 0.006), (0, 0, z - 0.005), mat=mat),
        cyl("screw", 0.0035, 0.030, (0, 0, z - 0.006), axis="Y", mat=mat),
    ]
    return objs


def build_optic(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    zoom = eff.get("zoom", 1.0)
    objs = rail_clamp(steel, 0.003)
    if key == "irons":
        objs.append(box("rear", (0.008, 0.024, 0.016), (-0.012, 0, 0.020), mat=trim))
        objs.append(box("front", (0.006, 0.020, 0.012), (0.014, 0, 0.018), mat=trim))
        objs.append(box("notch", (0.004, 0.006, 0.004), (-0.012, 0, 0.030), mat=steel))
    elif key in ("reddot", "holo"):
        height = 0.034 if key == "reddot" else 0.040
        objs.append(box("housing", (0.055, 0.030, height), (0, 0, 0.008 + height / 2), mat=body))
        objs.append(cyl("window", 0.012, 0.006, (0.029, 0, 0.008 + height / 2), mat=glass, verts=20))
        objs.append(box("hood", (0.050, 0.034, 0.006),
                        (-0.002, 0, 0.008 + height), mat=trim))
    elif key == "canted":
        objs.append(box("mount", (0.036, 0.022, 0.020), (0, 0.020, 0.010),
                        rot=(0, 0, math.radians(35)), mat=body))
        objs.append(cyl("tube", 0.009, 0.030, (0.010, 0.030, 0.018),
                        rot=(0, 0, math.radians(35)), mat=steel))
        objs.append(cyl("lens", 0.0075, 0.003, (0.026, 0.030, 0.018),
                        rot=(0, 0, math.radians(35)), mat=glass, verts=20))
    else:
        length = 0.09 + 0.035 * zoom
        radius = 0.015 + 0.0016 * zoom
        z = 0.008 + radius + 0.001
        objs.append(cyl("tube", radius, length, (0, 0, z), mat=body, verts=20))
        objs.append(cyl("bell", radius + 0.006, 0.022,
                        (length / 2 - 0.006, 0, z), mat=trim))
        objs.append(cyl("eyepiece", radius + 0.003, 0.020,
                        (-length / 2 + 0.010, 0, z), mat=trim))
        objs.append(cyl("turret", 0.007, 0.014, (0, 0, z + radius + 0.004), mat=steel))
        for offset in (-0.030, 0.025):
            objs.append(cyl("ring", radius + 0.004, 0.012, (offset, 0, z), mat=trim))
        objs.append(cyl("lens", radius - 0.001, 0.004,
                        (length / 2 - 0.017, 0, z), mat=glass, verts=24))
        if key == "thermal":
            objs.append(box("battery", (0.032, 0.020, 0.018),
                            (-0.050, 0, 0.010), mat=trim))
        if key == "nightvision":
            objs.append(cyl("lens", 0.010, 0.006,
                            (length / 2 + 0.005, 0, z), mat=glass))
    return join(objs, item[0])


def build_underbarrel(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = rail_clamp(steel, -0.003)
    if key == "none":
        pass
    elif key == "angled":
        objs.append(box("grip", (0.032, 0.026, 0.075), (0.008, 0, -0.045),
                        rot=(0, math.radians(20), 0), mat=body))
        objs.append(box("foot", (0.040, 0.030, 0.008), (0.020, 0, -0.082), mat=trim))
    elif key == "vertical":
        objs.append(box("grip", (0.030, 0.028, 0.080), (0, 0, -0.050), mat=body))
        for i in range(3):
            objs.append(box("ridge", (0.032, 0.030, 0.004),
                            (0, 0, -0.030 - i * 0.018), mat=trim))
    elif key == "bipod":
        objs.append(box("hinge", (0.030, 0.030, 0.016), (0, 0, -0.018), mat=steel))
        for side in (-1, 1):
            objs.append(cyl("leg", 0.0055, 0.110, (side * 0.030, 0, -0.075),
                            axis="Z", rot=(0, side * math.radians(28), 0), mat=body))
            objs.append(box("foot", (0.030, 0.012, 0.008),
                            (side * 0.028, 0, -0.128), mat=rubber))
    elif key == "laser":
        objs.append(box("body", (0.050, 0.024, 0.020), (0.004, 0, -0.020), mat=body))
        objs.append(cyl("lens", 0.006, 0.004, (0.031, 0, -0.020), mat=glass))
        objs.append(box("switch", (0.012, 0.006, 0.008), (-0.020, 0.014, -0.018), mat=trim))
    elif key == "flashlight":
        objs.append(cyl("body", 0.014, 0.070, (0.008, 0, -0.022), mat=body))
        objs.append(cyl("bezel", 0.016, 0.010, (0.048, 0, -0.022), mat=steel))
        objs.append(cyl("lens", 0.013, 0.003, (0.054, 0, -0.022), mat=glass))
    elif key == "sling":
        objs.append(box("loop", (0.010, 0.030, 0.020), (0, 0, -0.016), mat=steel))
        for side in (-1, 1):
            objs.append(cyl("strap", 0.004, 0.095, (side * 0.026, 0, -0.062),
                            axis="Z", rot=(0, side * math.radians(24), 0), mat=rubber))
        objs.append(cyl("straplow", 0.004, 0.065, (0, 0, -0.108),
                        axis="X", mat=rubber))
        objs.append(box("looplow", (0.010, 0.020, 0.010), (0.030, 0, -0.108), mat=steel))
    return join(objs, item[0])


def build_magazine(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = []
    if key == "drum":
        objs.append(cyl("drum", 0.052, 0.030, (0, 0, -0.075), axis="Y", mat=body, verts=28))
        objs.append(cyl("hub", 0.014, 0.034, (0, 0, -0.075), axis="Y", mat=trim))
        objs.append(box("neck", (0.024, 0.026, 0.030), (0, 0, -0.018), mat=trim))
    elif key == "taped":
        for side in (-1, 1):
            objs.append(box("mag", (0.028, 0.020, 0.090), (0, side * 0.012, -0.055),
                            mat=body))
            objs.append(box("base", (0.034, 0.024, 0.008), (0, side * 0.012, -0.100),
                            mat=trim))
        for i in range(2):
            objs.append(box("tape", (0.030, 0.048, 0.008), (0, 0, -0.040 - i * 0.030),
                            mat=steel))
    else:
        length = {"standard": 0.075, "extended": 0.115, "quickdraw": 0.058}[key]
        objs.append(box("body", (0.030, 0.024, length), (0, 0, -length / 2 - 0.004),
                        mat=body))
        objs.append(box("catch", (0.012, 0.028, 0.008), (0.012, 0, -0.006), mat=steel))
        objs.append(box("floor", (0.034, 0.028, 0.007), (0, 0, -length - 0.006),
                        mat=trim))
        if key == "quickdraw":
            objs.append(box("tab", (0.008, 0.030, 0.020), (-0.018, 0, -0.070), mat=steel))
        if key == "extended":
            for i in range(3):
                objs.append(box("rib", (0.032, 0.026, 0.004),
                                (0, 0, -0.030 - i * 0.028), mat=trim))
    return join(objs, item[0])


def build_stock(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = [box("latch", (0.030, 0.026, 0.026), (-0.015, 0, 0), mat=steel)]
    if key == "folding":
        objs.append(box("hinge", (0.014, 0.032, 0.020), (-0.032, 0, 0), mat=trim))
        objs.append(box("arm", (0.130, 0.016, 0.020), (-0.055, 0, -0.045),
                        rot=(0, math.radians(70), 0), mat=body))
        objs.append(box("butt", (0.024, 0.034, 0.060), (-0.075, 0, -0.105), mat=trim))
    else:
        length = {"standard": 0.170, "heavy": 0.185, "light": 0.160, "riser": 0.175}[key]
        objs.append(box("tube", (length, 0.026, 0.030), (-0.030 - length / 2, 0, 0),
                        mat=body))
        objs.append(box("butt", (0.024, 0.040, 0.080), (-0.030 - length, 0, -0.004),
                        mat=rubber))
        if key == "heavy":
            objs.append(box("weight", (0.060, 0.032, 0.048),
                            (-0.070 - length / 2, 0, -0.010), mat=steel))
        elif key == "light":
            for side in (-1, 1):
                objs.append(box("frame", (length * 0.9, 0.006, 0.006),
                                (-0.030 - length / 2, side * 0.014, 0.010), mat=trim))
        elif key == "riser":
            objs.append(box("cheek", (0.080, 0.030, 0.018),
                            (-0.070 - length / 2, 0, 0.020), mat=trim))
        else:
            objs.append(box("pad", (0.008, 0.038, 0.076),
                            (-0.030 - length - 0.012, 0, -0.004), mat=rubber))
    return join(objs, item[0])


def build_ammo(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    length, radius = {
        "standard": (0.060, 0.0070),
        "ap": (0.064, 0.0068),
        "hollow": (0.058, 0.0072),
        "tracer": (0.060, 0.0070),
        "rubber": (0.050, 0.0076),
        "subsonic": (0.062, 0.0080),
    }[key]
    case = max(0.008, length - 0.018)
    objs = [cyl("case", radius, case, (0, 0, case / 2), axis="Z", mat=trim, verts=20)]
    objs.append(cyl("rim", radius + 0.0018, 0.004, (0, 0, 0.002), axis="Z", mat=steel))
    tip_base = case
    if key in ("standard", "ap", "tracer", "subsonic"):
        objs.append(cone("bullet", radius, radius * 0.25, 0.016,
                         (0, 0, tip_base + 0.008), axis="Z", mat=body, verts=20))
    elif key == "hollow":
        objs.append(cyl("flat", radius, 0.014, (0, 0, tip_base + 0.007),
                        axis="Z", mat=body))
        objs.append(cyl("hole", radius * 0.45, 0.004, (0, 0, tip_base + 0.014),
                        axis="Z", mat=steel, verts=16))
    else:
        objs.append(cyl("rnd", radius, 0.012, (0, 0, tip_base + 0.006),
                        axis="Z", mat=body, verts=16))
    if key == "tracer":
        objs.append(cyl("band", radius + 0.0008, 0.008, (0, 0, case * 0.75),
                        axis="Z", mat=body, verts=20))
    return join(objs, item[0])


def build_charm(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    objs = []
    if key == "brass-olive":
        bpy.ops.mesh.primitive_uv_sphere_add(radius=0.016, location=(0, 0, 0.028),
                                             segments=20, ring_count=12)
        fruit = bpy.context.active_object
        fruit.name = "olive"
        fruit.scale = (1.0, 1.0, 1.35)
        finish(fruit, body)
        objs.append(fruit)
        objs.append(cyl("stem", 0.0022, 0.010, (0, 0, 0.048), axis="Z", mat=trim))
    else:
        objs.append(cyl("case", 0.0075, 0.030, (0, 0, 0.022), axis="Z", mat=body, verts=20))
        objs.append(cyl("neck", 0.0055, 0.012, (0, 0, 0.043), axis="Z", mat=trim, verts=20))
        objs.append(cyl("rim", 0.0085, 0.004, (0, 0, 0.006), axis="Z", mat=steel))
    bpy.ops.mesh.primitive_torus_add(major_radius=0.008, minor_radius=0.0016,
                                     location=(0, 0, 0.058), rotation=(math.pi / 2, 0, 0))
    ring = bpy.context.active_object
    ring.name = "ring"
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    objs.append(finish(ring, steel))
    return join(objs, item[0])


def build_paint(item):
    _, _, key, _, price, eff = item
    body, trim, steel, rubber, glass = item_materials(item)
    chip = box("chip", (0.070, 0.006, 0.045), (0, 0, 0.014), mat=body)
    chips = [chip]
    chips.append(box("back", (0.076, 0.004, 0.051), (-0.002, 0.005, 0.014), mat=steel))
    if key == "worn":
        for i in range(5):
            chips.append(box("wear", (0.010, 0.002, 0.004),
                             (-0.020 + i * 0.010, -0.004, 0.008 + (i % 2) * 0.014),
                             mat=trim))
    else:
        chips.append(box("stripe", (0.070, 0.002, 0.006), (0, -0.004, 0.030), mat=trim))
    return join(chips, item[0])


BUILDERS = {
    "muzzle": build_muzzle,
    "barrel": build_barrel,
    "optic": build_optic,
    "underbarrel": build_underbarrel,
    "magazine": build_magazine,
    "stock": build_stock,
    "ammo": build_ammo,
    "charm": build_charm,
    "paint": build_paint,
}


def build_item(item):
    return BUILDERS[item[1]](item)


# ---------------------------------------------------------------- proxy guns

RECEIVER = {
    # length, height, width, barrel length, barrel radius, grip
    "pistol": (0.190, 0.055, 0.030, 0.110, 0.012, 0.075),
    "smg": (0.250, 0.060, 0.036, 0.200, 0.011, 0.085),
    "rifle": (0.330, 0.062, 0.038, 0.420, 0.010, 0.100),
    "sniper": (0.360, 0.062, 0.038, 0.600, 0.012, 0.105),
    "lmg": (0.400, 0.070, 0.044, 0.550, 0.014, 0.100),
    "shotgun": (0.300, 0.062, 0.038, 0.500, 0.016, 0.095),
}


def build_proxy(family, with_barrel=True):
    length, height, width, barrel_len, barrel_r, grip = RECEIVER[family]
    body = material("gun-body", (0.085, 0.090, 0.098), 0.58, 0.35)
    dark = material("gun-dark", (0.045, 0.047, 0.052), 0.66, 0.25)
    steel = material("steel")

    objs = [box("receiver", (length, width, height), (0, 0, 0), mat=body)]
    objs.append(box("railbase", (length * 0.8, RAIL_W, 0.004),
                    (0, 0, height / 2 + 0.002), mat=dark))
    teeth = int(length * 0.8 / RAIL_PITCH)
    for i in range(teeth):
        x = -length * 0.4 + 0.005 + i * RAIL_PITCH
        objs.append(box("tooth", (0.006, RAIL_W - 0.002, RAIL_H - 0.002),
                        (x, 0, height / 2 + 0.003 + RAIL_H / 2), mat=dark))
    barrel_z = 0.008
    if with_barrel:
        objs.append(cyl("barrel", barrel_r, barrel_len,
                        (length / 2 + barrel_len / 2, 0, barrel_z), mat=steel))
        objs.append(cyl("muzzlering", barrel_r + 0.002, 0.014,
                        (length / 2 + barrel_len - 0.007, 0, barrel_z), mat=dark))
    objs.append(box("grip", (0.040, 0.026, grip),
                    (-length * 0.18, 0, -height / 2 - grip / 2 + 0.01),
                    rot=(0, math.radians(-14), 0), mat=dark))
    objs.append(box("guard", (0.060, 0.020, 0.006),
                    (-length * 0.02, 0, -height / 2 - 0.006), mat=dark))
    objs.append(box("magwell", (0.050, width * 0.8, 0.020),
                    (-length * 0.22, 0, -height / 2 - 0.006), mat=dark))
    objs.append(box("underrail", (length * 0.45, RAIL_W, 0.004),
                    (length * 0.22, 0, -height / 2 - 0.002), mat=dark))
    for i in range(int(length * 0.45 / RAIL_PITCH)):
        x = length * 0.22 - length * 0.225 + 0.004 + i * RAIL_PITCH
        objs.append(box("uteeth", (0.005, RAIL_W - 0.003, RAIL_H - 0.003),
                        (x, 0, -height / 2 - 0.002 - RAIL_H / 2), mat=dark))
    return join(objs, f"proxy.{family}")


def mounts(family):
    length, height, width, barrel_len, barrel_r, grip = RECEIVER[family]
    return {
        "optic": (length * 0.02, 0, height / 2 + 0.003 + RAIL_H),
        "underbarrel": (length * 0.22, 0, -height / 2 - 0.002 - RAIL_H),
        "muzzle": (length / 2 + barrel_len, 0, 0.008),
        "barrel": (length / 2, 0, 0.008),
        "magazine": (-length * 0.22, 0, -height / 2 - 0.014),
        "stock": (-length / 2, 0, 0),
        "charm": (-length * 0.35, 0.02, -height / 2 - 0.02),
    }


# ---------------------------------------------------------------- render setup

def setup_render():
    """EEVEE with a small studio: soft key, fill and rim, grey backdrop."""
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 1024
    scene.render.resolution_y = 768
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    if hasattr(scene, "eevee"):
        scene.eevee.taa_render_samples = 48
        if hasattr(scene.eevee, "use_raytracing"):
            scene.eevee.use_raytracing = True
    try:
        scene.view_settings.view_transform = "AgX"
        scene.view_settings.look = "AgX - Medium High Contrast"
    except TypeError:
        pass

    world = bpy.data.worlds.get("studio") or bpy.data.worlds.new("studio")
    scene.world = world
    world.use_nodes = True
    background = world.node_tree.nodes["Background"]
    background.inputs[0].default_value = (0.30, 0.32, 0.35, 1.0)
    background.inputs[1].default_value = 0.5

    for name, location, energy, size in (
        ("key", (0.75, -1.10, 1.30), 90.0, 1.1),
        ("fill", (-1.15, -0.90, 0.45), 28.0, 1.5),
        ("rim", (0.20, 1.20, 1.00), 45.0, 0.9),
    ):
        data = bpy.data.lights.new(name, "AREA")
        data.energy = energy
        data.size = size
        light = bpy.data.objects.new(name, data)
        light.location = location
        light.rotation_euler = (
            Vector((0, 0, 0)) - Vector(location)
        ).to_track_quat("-Z", "Y").to_euler()
        scene.collection.objects.link(light)

    bpy.ops.object.camera_add(location=(0, -5, 0), rotation=(math.pi / 2, 0, 0))
    camera = bpy.context.active_object
    camera.name = "camera"
    camera.data.type = "ORTHO"
    scene.camera = camera

    bpy.ops.mesh.primitive_plane_add(size=8, location=(0, 1.5, 0),
                                     rotation=(math.pi / 2, 0, 0))
    backdrop = bpy.context.active_object
    backdrop.name = "backdrop"
    backdrop.data.materials.append(material("backdrop", (0.26, 0.27, 0.29), 0.90, 0.0))
    return camera


def frame(camera, width, height, centre_x=0.0, centre_z=0.0):
    scene = bpy.context.scene
    aspect = scene.render.resolution_x / scene.render.resolution_y
    scale = max(width * 1.05, height * aspect * 1.05)
    camera.data.ortho_scale = scale
    camera.location = (centre_x, -5, centre_z)
    camera.rotation_euler = (math.pi / 2, 0, 0)


def render_to(path):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    bpy.context.scene.render.filepath = path
    bpy.ops.render.render(write_still=True)


def scene_bounds():
    return object_bounds(
        [o for o in bpy.context.scene.objects
         if o.type == "MESH" and o.name != "backdrop"]
    )


def object_bounds(objs):
    lo = Vector((1e9, 1e9, 1e9))
    hi = Vector((-1e9, -1e9, -1e9))
    for obj in objs:
        for corner in obj.bound_box:
            world = obj.matrix_world @ Vector(corner)
            lo.x, lo.y, lo.z = min(lo.x, world.x), min(lo.y, world.y), min(lo.z, world.z)
            hi.x, hi.y, hi.z = max(hi.x, world.x), max(hi.y, world.y), max(hi.z, world.z)
    return lo, hi


# ---------------------------------------------------------------- build passes

def export_items(manifest):
    os.makedirs(GLB_DIR, exist_ok=True)
    failures = []
    for item in ITEMS:
        wipe()
        try:
            obj = build_item(item)
            bpy.ops.object.select_all(action="DESELECT")
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            path = os.path.join(GLB_DIR, item[0] + ".glb")
            bpy.ops.export_scene.gltf(
                filepath=path, export_format="GLB", use_selection=True
            )
            manifest["glb"][item[0]] = os.path.getsize(path)
        except Exception:
            failures.append((item[0], traceback.format_exc()))
    manifest["failures"] = failures


def render_sheet(slot, items, camera, manifest):
    wipe()
    camera = setup_render()
    bpy.context.scene.render.resolution_x = 1200
    bpy.context.scene.render.resolution_y = 640
    objs = []
    per_row = 3 if slot in ("ammo", "charm", "paint") else 4
    rows = [items[index:index + per_row] for index in range(0, len(items), per_row)]
    z_cursor = 0.0
    for row in reversed(rows):
        x_cursor = 0.0
        row_height = 0.0
        for item in row:
            part = build_item(item)
            lo, hi = object_bounds([part])
            width = max(0.02, hi.x - lo.x)
            label_width = min(0.26, 0.0105 * len(item[3]) + 0.01)
            cell = max(width, label_width)
            part.location.x += x_cursor + (cell - width) / 2 - lo.x
            part.location.z = z_cursor - lo.z
            objs.append(part)
            label(item[3], 0.017, (x_cursor + cell / 2, 0.02, z_cursor - 0.030))
            row_height = max(row_height, hi.z - lo.z)
            x_cursor += cell + 0.045
        z_cursor += row_height + 0.105
    lo, hi = object_bounds(objs)
    width = max(hi.x - lo.x, 0.30)
    height = max(hi.z - lo.z, 0.10) + 0.07
    label(slot, 0.028, ((lo.x + hi.x) / 2, 0.02, hi.z + 0.042))
    frame(camera, width + 0.20, height + 0.03, (lo.x + hi.x) / 2, (lo.z + hi.z) / 2)
    path = os.path.join(RENDER_DIR, slot + ".png")
    render_to(path)
    manifest["renders"][slot + ".png"] = os.path.getsize(path)


def render_fit(family, camera, manifest):
    wipe()
    camera = setup_render()
    gun = build_proxy(family)
    where = mounts(family)
    chosen = {
        "optic": "optic.reddot",
        "underbarrel": "underbarrel.vertical",
        "muzzle": "muzzle.suppressor",
        "magazine": "magazine.extended" if family != "shotgun" else None,
        "stock": "stock.heavy",
    }
    for slot, item_id in chosen.items():
        if not item_id or family not in FITS[slot]:
            continue
        item = next(entry for entry in ITEMS if entry[0] == item_id)
        part = build_item(item)
        part.location = where[slot]
    if family in FITS["charm"]:
        charm = build_item(next(entry for entry in ITEMS if entry[0] == "charm.brass-olive"))
        charm.location = where["charm"]
    label(family, 0.05, (0, 0.02, 0.16))
    lo, hi = scene_bounds()
    frame(camera, hi.x - lo.x + 0.10, hi.z - lo.z + 0.12,
          (lo.x + hi.x) / 2, (lo.z + hi.z) / 2)
    path = os.path.join(RENDER_DIR, "fit-" + family + ".png")
    render_to(path)
    manifest["renders"]["fit-" + family + ".png"] = os.path.getsize(path)


def render_on_gun(item, camera, manifest):
    slot = item[1]
    if slot in ("paint", "ammo"):
        return
    wipe()
    camera = setup_render()
    build_proxy("rifle", with_barrel=(slot != "barrel"))
    part = build_item(item)
    part.location = mounts("rifle")[slot]
    label(item[3], 0.028, (0, 0.02, 0.16))
    lo, hi = scene_bounds()
    frame(camera, hi.x - lo.x + 0.10, hi.z - lo.z + 0.12,
          (lo.x + hi.x) / 2, (lo.z + hi.z) / 2)
    path = os.path.join(RENDER_DIR, "on-gun", item[0] + ".png")
    render_to(path)
    manifest["renders"]["on-gun/" + item[0] + ".png"] = os.path.getsize(path)


def render_charm_paint(camera, manifest):
    for slot, ids in (("charm", ["charm.brass-olive", "charm.spent-case"]),
                      ("paint", ["paint.olive", "paint.worn"])):
        wipe()
        camera = setup_render()
        x = 0.0
        for item_id in ids:
            item = next(entry for entry in ITEMS if entry[0] == item_id)
            part = build_item(item)
            part.location = (x, 0, 0)
            label(item[3], 0.016, (x, 0.012, -0.034))
            x += 0.16
        lo, hi = scene_bounds()
        frame(camera, max(0.40, hi.x - lo.x + 0.14), max(0.22, hi.z - lo.z + 0.10),
              (lo.x + hi.x) / 2, (lo.z + hi.z) / 2 - 0.01)
        path = os.path.join(RENDER_DIR, slot + ".png")
        render_to(path)
        manifest["renders"][slot + ".png"] = os.path.getsize(path)


def build_library():
    wipe()
    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    by_slot = {}
    for item in ITEMS:
        by_slot.setdefault(item[1], []).append(item)
    y = 0.0
    for slot in ["muzzle", "barrel", "optic", "underbarrel", "magazine",
                 "stock", "ammo", "charm", "paint"]:
        x = 0.0
        row = 0.0
        for item in by_slot.get(slot, []):
            part = build_item(item)
            lo, hi = object_bounds([part])
            part.location = (x, y, -lo.z)
            row = max(row, hi.z - lo.z)
            x += (hi.x - lo.x) + 0.06
        y += row + 0.12


# ---------------------------------------------------------------- main

def main():
    os.makedirs(OUT, exist_ok=True)
    os.makedirs(RENDER_DIR, exist_ok=True)
    manifest = {"items": len(ITEMS), "glb": {}, "renders": {}, "failures": []}

    export_items(manifest)
    print(f"exported {len(manifest['glb'])} glb files, {len(manifest['failures'])} failures")

    wipe()
    camera = setup_render()
    by_slot = {}
    for item in ITEMS:
        by_slot.setdefault(item[1], []).append(item)
    for slot in ["muzzle", "barrel", "optic", "underbarrel", "magazine", "stock"]:
        render_sheet(slot, by_slot[slot], camera, manifest)
        print("sheet", slot)
    render_sheet("ammo", by_slot["ammo"], camera, manifest)
    render_charm_paint(camera, manifest)
    for family in FAMILIES:
        render_fit(family, camera, manifest)
        print("fit", family)
    for item in ITEMS:
        render_on_gun(item, camera, manifest)
    print("on-gun renders done")

    build_library()
    blend = os.path.join(OUT, "bolt-on.blend")
    bpy.ops.wm.save_as_mainfile(filepath=blend)
    manifest["blend"] = os.path.getsize(blend)
    manifest["fits"] = FITS
    with open(os.path.join(OUT, "manifest.json"), "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2, sort_keys=True)

    print("glb", len(manifest["glb"]))
    print("renders", len(manifest["renders"]))
    print("failures", len(manifest["failures"]))
    for item_id, error in manifest["failures"]:
        print("FAILED", item_id, error.splitlines()[-1])
    print("done")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        traceback.print_exc()
        sys.exit(1)
