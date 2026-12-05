#!/usr/bin/env python3
# Copyright 2026 Joseph Anthony Abbott III
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

"""The field's gem, gate and save point, drawn as rows of letters.

    python3 games/sandbox/make_sprites.py [ASSETS]

writes, into ASSETS (the workspace's `assets/` if none is given), each as a
sheet of frames side by side and its export in Aseprite's json-array format,
as Aseprite 1.3 writes `aseprite -b <name>.aseprite --sheet <name>.png
--data <name>.json --format json-array --list-tags`:

  sprites/gem.png, gem.json                 a gem floating over its shadow,
                                            12 × 14, bobbing and glinting:
                                            the tag `shine`, 4 frames of
                                            150 ms, a loop
  sprites/gate.png, gate.json               the gate in the south wall,
                                            32 × 32, its lintel over the
                                            cells above and its bars in the
                                            wall's: `closed`, then `opening`,
                                            the bars rising in 4 frames of
                                            100 ms, once, and `open`
  sprites/save_point.png, save_point.json   a ring of gold on the ground,
                                            16 × 16, glowing: `glow`, 4
                                            frames of 200 ms, a loop

The sprites have no `.aseprite` files (ADR-0035): this script is how they
were made, run by hand to make them again, never by a build. The exports'
`meta.version` is a placeholder, as `person.json`'s is. Each frame's pivot
is the cook's default, its bottom center: the gem's and the gate's feet, and
the bottom middle of the save point's tile. The colors are those of the
field's tiles and people.
"""
import json
import os
import struct
import sys
import zlib

# The colors, RGBA: each letter of a frame's rows is one, `.` clear.
COLORS = {
    # The gem: cyan, light to dark, and its outline.
    "H": (225, 255, 255, 255),
    "L": (130, 232, 240, 255),
    "M": (60, 190, 215, 255),
    "D": (30, 120, 165, 255),
    "O": (20, 62, 92, 255),
    # A glint, and a shadow on the grass.
    "*": (255, 255, 255, 255),
    "s": (0, 0, 0, 72),
    # Stone, light to dark, as the tiles' walls are.
    "1": (150, 150, 162, 255),
    "2": (120, 120, 132, 255),
    "3": (96, 96, 110, 255),
    "4": (70, 70, 82, 255),
    # Iron, and its sheen.
    "i": (44, 44, 68, 255),
    "j": (96, 96, 120, 255),
    # Gold, bright to dim, as the flowers' hearts are.
    "g": (250, 245, 170, 255),
    "G": (240, 220, 90, 255),
    "y": (230, 140, 40, 255),
    "b": (176, 146, 100, 255),
}


# Writing

def png(width, height, pixels):
    """A PNG of `pixels`, rows of (r, g, b, a), RGBA8 with no filter."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + bytes(c for pixel in row for c in pixel) for row in pixels)
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def export(name, size, durations, tags):
    """An export of the sheet `name`.png in Aseprite's json-array format,
    its frames of `size` side by side, each lasting its `durations` in ms,
    and `tags`, each (name, from, to, repeat or None)."""
    width, height = size
    frames = [
        {
            "filename": f"{name} {index}.aseprite",
            "frame": {"x": index * width, "y": 0, "w": width, "h": height},
            "rotated": False,
            "trimmed": False,
            "spriteSourceSize": {"x": 0, "y": 0, "w": width, "h": height},
            "sourceSize": {"w": width, "h": height},
            "duration": duration,
        }
        for index, duration in enumerate(durations)
    ]
    frame_tags = []
    for tag, start, end, repeat in tags:
        entry = {"name": tag, "from": start, "to": end, "direction": "forward"}
        if repeat is not None:
            entry["repeat"] = str(repeat)
        entry["color"] = "#000000ff"
        frame_tags.append(entry)
    meta = {
        "app": "https://www.aseprite.org/",
        "version": "1.3.x",
        "image": f"{name}.png",
        "format": "RGBA8888",
        "size": {"w": width * len(durations), "h": height},
        "scale": "1",
        "frameTags": frame_tags,
    }
    return json.dumps({"frames": frames, "meta": meta}, indent=1) + "\n"


def sheet(frames):
    """The frames, each rows of letters of one size, side by side, as rows of
    pixels."""
    height = len(frames[0])
    for frame in frames:
        assert len(frame) == height, "a frame is another height"
        assert len({len(row) for row in frame}) == 1, "a frame's rows differ"
    return [
        [COLORS[letter] if letter != "." else (0, 0, 0, 0) for frame in frames for letter in frame[y]]
        for y in range(height)
    ]


# The gem

GEM = [
    "..OOOO..",
    ".OHLLMO.",
    "OHLLMMMO",
    "OLMMMMDO",
    ".OMMMDO.",
    "..OMDO..",
    "...OO...",
]


def gem_frame(rise, glint):
    """A frame of the gem, 12 × 14: its shadow on the bottom row, and the gem
    `rise` pixels above its rest, with a glint at `glint`, (x, y) in the gem,
    or none."""
    rows = [["."] * 12 for _ in range(14)]
    for x in range(3, 9):
        rows[13][x] = "s"
    top = 4 - rise
    for y, line in enumerate(GEM):
        for x, letter in enumerate(line):
            if letter != ".":
                rows[top + y][2 + x] = letter
    if glint is not None:
        gx, gy = glint
        for dx, dy in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)]:
            x, y = 2 + gx + dx, top + gy + dy
            if 0 <= x < 12 and 0 <= y < 14:
                rows[y][x] = "*"
    return ["".join(row) for row in rows]


def gem():
    """The gem bobs a pixel up and back, glinting at its top-left facet as it
    rises and at its right as it falls."""
    frames = [gem_frame(0, None), gem_frame(1, (1, 1)), gem_frame(1, None), gem_frame(0, (6, 3))]
    return frames, (12, 14), [150] * 4, [("shine", 0, 3, None)]


# The gate

LINTEL = [
    "44444444444444444444444444444444",
    "41111111111111111111111111111114",
    "41222222222222222222222222222214",
    "42333333333333333333333333333324",
    "44444444444444444444444444444444",
]


def gate_frame(raised):
    """A frame of the gate, 32 × 32: its stone lintel across the top, posts
    down each side, and its bars of iron, raised `raised` pixels into the
    lintel, which hides them."""
    rows = [["."] * 32 for _ in range(32)]
    for y, line in enumerate(LINTEL):
        for x, letter in enumerate(line):
            if letter != ".":
                rows[y][x] = letter
    # The posts, a stone's width each side, down to the ground.
    for y in range(5, 32):
        rows[y][0], rows[y][1] = "4", "2"
        rows[y][30], rows[y][31] = "3", "4"
    # The bars: every fourth column, each with a sheen on its left, and two
    # crossbars.
    bottom = 31 - raised
    for y in range(5, bottom + 1):
        for x in range(4, 29, 4):
            rows[y][x] = "j"
            rows[y][x + 1] = "i"
        if y in (bottom - 18, bottom - 8):
            for x in range(3, 29):
                rows[y][x] = "i"
    return ["".join(row) for row in rows]


def gate():
    """Closed; rising, a third of the way at a time; and open, its bars out
    of sight in the lintel."""
    frames = [gate_frame(0), gate_frame(9), gate_frame(18), gate_frame(27)]
    tags = [("closed", 0, 0, None), ("opening", 0, 3, 1), ("open", 3, 3, None)]
    return frames, (32, 32), [100] * 4, tags


# The save point

RING = [
    "................",
    "................",
    ".....bbbbbb.....",
    "...bbGGGGGGbb...",
    "..bGGy....yGGb..",
    "..bGy......yGb..",
    ".bGy...gg...yGb.",
    ".bGy..gGGg..yGb.",
    ".bGy..gGGg..yGb.",
    ".bGy...gg...yGb.",
    "..bGy......yGb..",
    "..bGGy....yGGb..",
    "...bbGGGGGGbb...",
    ".....bbbbbb.....",
    "................",
    "................",
]


def save_point_frame(step):
    """A frame of the save point's glow: its ring brightens from the bottom
    round to the top and back, as `step` goes 0 to 3."""
    rows = [list(row) for row in RING]
    # The ring's letters brighten by a step on the rows the glow is on.
    lit = {0: range(10, 14), 1: range(6, 10), 2: range(2, 6), 3: range(6, 10)}[step]
    brighter = {"b": "y", "y": "G", "G": "g"}
    for y in lit:
        rows[y] = [brighter.get(letter, letter) for letter in rows[y]]
    return ["".join(row) for row in rows]


def save_point():
    frames = [save_point_frame(step) for step in range(4)]
    return frames, (16, 16), [200] * 4, [("glow", 0, 3, None)]


SPRITES = [("gem", gem), ("gate", gate), ("save_point", save_point)]


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "..", "..", "assets")
    folder = os.path.join(root, "sprites")
    os.makedirs(folder, exist_ok=True)
    for name, make in SPRITES:
        frames, size, durations, tags = make()
        assert all(len(frame) == size[1] and len(frame[0]) == size[0] for frame in frames), name
        pixels = sheet(frames)
        image = png(size[0] * len(frames), size[1], pixels)
        with open(os.path.join(folder, f"{name}.png"), "wb") as out:
            out.write(image)
        with open(os.path.join(folder, f"{name}.json"), "w", encoding="utf-8") as out:
            out.write(export(name, size, durations, tags))
        print(f"sprites/{name}.png: {len(frames)} frames of {size[0]} × {size[1]}, {len(image)} bytes; "
              f"tags {', '.join(tag for tag, *_ in tags)}")


if __name__ == "__main__":
    main()
