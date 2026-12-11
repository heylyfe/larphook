"""Compress the model thumbnails and write `thumbs.json` as data URIs.

Usage:
  py -3 tools/bolt-on-gui/make_thumbs.py

Reads `tools/bolt-on-models/out/thumbs/<id>.png` (400x300), writes each at
200 px wide as a JPEG, and stores the base64 data URI in `thumbs.json`.
`build.js` inlines that file into the single-page editor.
"""

import base64
import io
import json
import os

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCE = os.path.join(HERE, "..", "bolt-on-models", "out", "thumbs")
TARGET = os.path.join(HERE, "thumbs.json")
WIDTH = 200
QUALITY = 72


def main():
    if not os.path.isdir(SOURCE):
        raise SystemExit(f"missing {SOURCE}; run tools/bolt-on-models/make_thumbs.py first")
    names = sorted(name for name in os.listdir(SOURCE) if name.endswith(".png"))
    thumbs = {}
    for name in names:
        with Image.open(os.path.join(SOURCE, name)) as image:
            image = image.convert("RGB")
            height = round(image.height * WIDTH / image.width)
            image = image.resize((WIDTH, height), Image.LANCZOS)
            buffer = io.BytesIO()
            image.save(buffer, "JPEG", quality=QUALITY, optimize=True, progressive=True)
        encoded = base64.b64encode(buffer.getvalue()).decode("ascii")
        thumbs[name[:-4]] = "data:image/jpeg;base64," + encoded
    with open(TARGET, "w", encoding="utf-8") as handle:
        json.dump(thumbs, handle, separators=(",", ":"), sort_keys=True)
    total = os.path.getsize(TARGET)
    print(f"{len(thumbs)} thumbs, {total} bytes ({total / 1024:.0f} KiB)")


if __name__ == "__main__":
    main()
