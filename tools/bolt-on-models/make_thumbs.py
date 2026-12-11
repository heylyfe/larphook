"""Render one small picture per attachment from the built library scene.

Usage:
  blender --background --python tools/bolt-on-models/make_thumbs.py

Reads `out/bolt-on.blend`, renders every mesh object alone on a grey
background to `out/thumbs/<object name>.png` at 400x300, using Workbench.
The object names are the catalogue ids.
"""

import os
import sys

import bpy
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__))
BLEND = os.path.join(HERE, "out", "bolt-on.blend")
OUT = os.path.join(HERE, "out", "thumbs")
WIDTH, HEIGHT = 400, 300


def bounds(obj):
    corners = [obj.matrix_world @ Vector(corner) for corner in obj.bound_box]
    low = Vector((min(c.x for c in corners), min(c.y for c in corners), min(c.z for c in corners)))
    high = Vector((max(c.x for c in corners), max(c.y for c in corners), max(c.z for c in corners)))
    return low, high


def main():
    if not os.path.isfile(BLEND):
        raise SystemExit(f"missing {BLEND}; run build_models.py first")
    bpy.ops.wm.open_mainfile(filepath=BLEND)
    os.makedirs(OUT, exist_ok=True)

    scene = bpy.context.scene
    scene.render.engine = "BLENDER_WORKBENCH"
    scene.display.shading.light = "STUDIO"
    scene.display.shading.color_type = "MATERIAL"
    scene.display.shading.show_cavity = True
    scene.render.resolution_x = WIDTH
    scene.render.resolution_y = HEIGHT
    scene.render.resolution_percentage = 100
    scene.render.film_transparent = False
    scene.world.color = (0.09, 0.11, 0.13)
    scene.display.shading.background_type = "VIEWPORT"
    scene.display.shading.background_color = (0.09, 0.11, 0.13)

    camera_data = bpy.data.cameras.new("thumb-camera")
    camera = bpy.data.objects.new("thumb-camera", camera_data)
    scene.collection.objects.link(camera)
    scene.camera = camera
    camera_data.type = "ORTHO"

    meshes = [obj for obj in scene.objects if obj.type == "MESH"]
    print(f"objects: {len(meshes)}")

    for obj in meshes:
        low, high = bounds(obj)
        center = (low + high) / 2
        size = high - low
        span = max(size.x, size.y, size.z, 0.02)

        # Look from the front-left, slightly above, so the part reads in 3D.
        direction = Vector((-0.55, -1.0, 0.45)).normalized()
        camera.location = center + direction * (span * 3.0)
        camera.rotation_euler = (center - camera.location).to_track_quat("-Z", "Y").to_euler()
        camera_data.ortho_scale = span * 1.45

        for other in meshes:
            other.hide_render = other is not obj

        scene.render.filepath = os.path.join(OUT, f"{obj.name}.png")
        bpy.ops.render.render(write_still=True)
        print(f"wrote {obj.name}.png")

    for other in meshes:
        other.hide_render = False


if __name__ == "__main__":
    main()
