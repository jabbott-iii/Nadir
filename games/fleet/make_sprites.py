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

"""Fleet's sprites, and the hulls of its two ships, drawn from polygons.

    python3 games/fleet/make_sprites.py [ASSETS]

writes, into ASSETS (`games/fleet/assets/` if none is given), each sprite as
a PNG and its sidecar, which gives its pivot:

  sprites/ship.png     the player's ship, 32 x 26, nose to +X: a fuselage
                       and two swept wings, with a notch between each wing's
                       trailing edge and the tail
  sprites/raider.png   a raider, 30 x 26, nose to +X: a body and two
                       prongs reaching forward, a claw
  sprites/turret.png   a turret, 10 x 6: a round base and a barrel to +X,
                       its pivot the middle of the base
  sprites/shot.png     a bolt, 8 x 2, brightest at its front, drawn added
  sprites/glow.png     a soft round glow, 16 x 16, drawn added: engine
                       flames, trails, shields and the particles of hits
                       and explosions
  sprites/beam.png     a beam's texture, 16 x 6, drawn added and repeated
                       along the beam: a bright core with soft edges, which
                       brightens and dims along it, so that it is seen to
                       move as it scrolls; kept whole
  sprites/star.png     a star, 4 x 4, kept whole
  sprites/white.png    one white pixel, which the hull bars and the map's
                       marks are drawn of
  sprites/item_*.png   the eight items of the refit screen, 16 x 16 each:
                       three guns, two beams, and three goods

the frames of the game's UI, which its style, `data/ui/fleet.jsonc`, names:

  fonts/panel.png      a panel's frame, 12 x 12 with a border of 4: a dark
                       blue pane with a steel blue edge and cut corners
  fonts/button.png     a button's, 8 x 8 with a border of 3, light, as the
                       style's colors tint it

and the two hulls, as prefabs that the ships' own prefabs extend:

  data/prefabs/ship_hull.jsonc     the ship's sprite, and its hull: the
                                   three convex parts its pixels are drawn
                                   from, on the collision layer `Player`
  data/prefabs/raider_hull.jsonc   the raider's, on the layer `Raiders`

A hull's parts are its polygons, in pixels from the sprite's pivot, the
ship's middle, with +X forward and +Y down, as the engine's colliders take
them. A pixel is drawn where its center lies inside one of them, so a shot
that meets the hull's outline meets the ship's pixels. The ships' other
values, how they fly and how much they take, are in their own prefabs,
`ship.jsonc` and `raider.jsonc`, which are written by hand.

The sprites have no image editor's files: this script is how they were made,
run by hand to make them again, never by a build. It writes the same bytes
each time.

The UI's font and its white image, the other files of `fonts/`, are the
sandbox's, written here by its own script:

    python3 -B games/sandbox/make_font.py games/fleet/assets
"""
import json
import math
import os
import struct
import sys
import zlib

# The player's ship: a fuselage, then the wing above it and the one below.
SHIP = [
    [(15, 0), (8, -4), (-10, -4), (-13, -2), (-13, 2), (-10, 4), (8, 4)],
    [(4, -4), (-10, -12), (-13, -12), (-8, -4)],
    [(4, 4), (-10, 12), (-13, 12), (-8, 4)],
]

# A raider: a body, then the prong above it and the one below.
RAIDER = [
    [(10, 0), (2, -5), (-8, -5), (-10, 0), (-8, 5), (2, 5)],
    [(14, -9), (10, -12), (-6, -7), (-2, -4)],
    [(14, 9), (10, 12), (-6, 7), (-2, 4)],
]


# Writing

def png(width, height, pixels):
    """A PNG of `pixels`, rows of (r, g, b, a), RGBA8 with no filter."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + bytes(c for pixel in row for c in pixel) for row in pixels)
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9))
            + chunk(b"IEND", b""))


def sidecar(pivot, trim=True):
    """A sprite's sidecar: its pivot, and whether the cook trims it."""
    values = {"pivot": list(pivot)}
    if not trim:
        values["trim"] = False
    return "// Written by games/fleet/make_sprites.py.\n" + json.dumps(values) + "\n"


# Drawing

def clockwise(polygon):
    """`polygon`'s points clockwise on screen (+Y down), as the engine keeps
    them: the signed area of a clockwise outline is positive there."""
    area = sum(x0 * y1 - x1 * y0 for (x0, y0), (x1, y1) in zip(polygon, polygon[1:] + polygon[:1]))
    return polygon if area > 0 else polygon[::-1]


def inside(polygon, x, y):
    """Whether the point (x, y) lies inside the convex `polygon`, or on its
    edge, its points clockwise on screen."""
    for (x0, y0), (x1, y1) in zip(polygon, polygon[1:] + polygon[:1]):
        if (x1 - x0) * (y - y0) - (y1 - y0) * (x - x0) < 0:
            return False
    return True


def hull_image(parts, size, pivot, fill, outline, light):
    """The pixels of a hull of `parts`, `size` large with `pivot` the
    polygons' origin: each pixel whose center lies inside a part, in that
    part's `fill` color, or `outline` where it borders a clear pixel. A
    pixel whose center is within the ellipse `light` gives, (x, y, rx, ry,
    color), takes its color."""
    width, height = size
    parts = [clockwise(part) for part in parts]
    color = [[None] * width for _ in range(height)]
    for j in range(height):
        for i in range(width):
            x, y = i + 0.5 - pivot[0], j + 0.5 - pivot[1]
            for part, part_fill in zip(parts, fill):
                if inside(part, x, y):
                    color[j][i] = part_fill
                    break
    pixels = [[(0, 0, 0, 0)] * width for _ in range(height)]
    for j in range(height):
        for i in range(width):
            if color[j][i] is None:
                continue
            x, y = i + 0.5 - pivot[0], j + 0.5 - pivot[1]
            near = [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]
            edge = any(not (0 <= a < width and 0 <= b < height) or color[b][a] is None
                       for a, b in near)
            lx, ly, rx, ry, lit = light
            if edge:
                pixels[j][i] = outline + (255,)
            elif ((x - lx) / rx) ** 2 + ((y - ly) / ry) ** 2 <= 1:
                pixels[j][i] = lit + (255,)
            else:
                pixels[j][i] = color[j][i] + (255,)
    return pixels


def ship():
    """The player's ship: a pale steel fuselage, darker wings and a cyan
    canopy."""
    return hull_image(SHIP, (32, 26), (16, 13), [(190, 200, 215), (120, 135, 160), (120, 135, 160)],
                      (40, 48, 64), (6, 0, 2.6, 1.6, (120, 230, 255)))


def raider():
    """A raider: a dark red body, rust prongs and an amber eye."""
    return hull_image(RAIDER, (30, 26), (15, 13), [(150, 40, 40), (190, 80, 50), (190, 80, 50)],
                      (50, 15, 15), (3, 0, 1.6, 1.6, (255, 200, 80)))


def turret():
    """A turret, 10 x 6: a gray base of radius 2.6 round its pivot (3, 3),
    and a light barrel 2 px thick to +X. White enough to be tinted."""
    pixels = [[(0, 0, 0, 0)] * 10 for _ in range(6)]
    for j in range(6):
        for i in range(10):
            x, y = i + 0.5 - 3, j + 0.5 - 3
            if math.hypot(x, y) <= 2.6:
                pixels[j][i] = (150, 155, 165, 255) if math.hypot(x, y) <= 1.6 else (100, 105, 115, 255)
            elif 0 <= x <= 6.8 and abs(y) < 1:
                pixels[j][i] = (235, 240, 245, 255)
    return pixels


def shot():
    """A bolt, 8 x 2, white, clear at its tail and opaque at its front."""
    row = [(255, 255, 255, a) for a in (40, 70, 110, 150, 200, 240, 255, 255)]
    return [row, row]


def glow():
    """A glow, 16 x 16, white, its alpha falling with the square of the
    distance from its middle to 0 at 8 px."""
    pixels = []
    for j in range(16):
        row = []
        for i in range(16):
            r = math.hypot(i + 0.5 - 8, j + 0.5 - 8)
            row.append((255, 255, 255, round(255 * max(0.0, 1 - r / 8) ** 2)))
        pixels.append(row)
    return pixels


def beam():
    """A beam's texture, 16 x 6, white: across it, opaque in its middle two
    rows and fading to its edges; along it, its alpha rising and falling
    once, from three quarters to whole, so that it repeats seamlessly."""
    across = (0.25, 0.65, 1.0, 1.0, 0.65, 0.25)
    pixels = []
    for a in across:
        row = []
        for i in range(16):
            along = 0.875 + 0.125 * math.cos(2 * math.pi * (i + 0.5) / 16)
            row.append((255, 255, 255, round(255 * a * along)))
        pixels.append(row)
    return pixels


def star():
    """A star, 4 x 4: a white middle of 2 x 2, dimmer arms, clear corners."""
    rows = [".oo.", "o##o", "o##o", ".oo."]
    alpha = {".": 0, "o": 90, "#": 255}
    return [[(255, 255, 255, alpha[c]) for c in row] for row in rows]


# The items' colors.
STEEL = (150, 158, 172, 255)
LIGHT = (226, 232, 240, 255)
DARK = (70, 78, 94, 255)
BRASS = (232, 160, 84, 255)
BLUE = (110, 176, 240, 255)
CYAN = (150, 235, 255, 255)
VIOLET = (214, 140, 255, 255)
STONE = (150, 116, 88, 255)
SHADE = (104, 78, 60, 255)
GOLD = (240, 200, 90, 255)
WHITE = (240, 244, 248, 255)
GREEN = (70, 190, 110, 255)


def icon(boxes):
    """An item's icon, 16 x 16: `boxes`, each (x, y, width, height, color),
    painted in order, with a dark outline where they border a clear pixel."""
    pixels = [[(0, 0, 0, 0)] * 16 for _ in range(16)]
    for x, y, width, height, color in boxes:
        for j in range(y, y + height):
            for i in range(x, x + width):
                pixels[j][i] = color
    outlined = [row[:] for row in pixels]
    for j in range(16):
        for i in range(16):
            near = [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]
            if pixels[j][i][3] == 0 and any(
                    0 <= a < 16 and 0 <= b < 16 and pixels[b][a][3] > 0 for a, b in near):
                outlined[j][i] = (24, 28, 40, 255)
    return outlined


def items():
    """The items' icons, by the names of their sprites."""
    return {
        # Guns: a round base and a barrel to the right, one thick, or two
        # thin.
        "autocannon": icon([(2, 5, 6, 6, STEEL), (3, 4, 4, 8, STEEL), (4, 6, 2, 4, DARK),
                            (8, 7, 6, 2, LIGHT)]),
        "heavy_cannon": icon([(1, 4, 7, 8, BRASS), (2, 3, 5, 10, BRASS), (3, 6, 3, 4, DARK),
                              (8, 6, 6, 4, LIGHT), (13, 5, 2, 6, STEEL)]),
        "repeater": icon([(2, 5, 6, 6, BLUE), (3, 4, 4, 8, BLUE), (4, 6, 2, 4, DARK),
                          (8, 5, 6, 1, LIGHT), (8, 7, 6, 2, LIGHT), (8, 10, 6, 1, LIGHT)]),
        # Beams: a housing, and its light, long and thin, or short and
        # thick.
        "lance": icon([(1, 5, 5, 6, STEEL), (2, 6, 3, 4, DARK), (6, 6, 1, 4, LIGHT),
                       (7, 7, 8, 2, CYAN)]),
        "cutter": icon([(1, 4, 7, 8, STEEL), (2, 5, 5, 6, DARK), (8, 5, 1, 6, LIGHT),
                        (9, 6, 5, 4, VIOLET)]),
        # Goods: two rocks with a vein, a white case with a green cross, and
        # a cog.
        "ore": icon([(2, 8, 7, 6, STONE), (3, 7, 5, 1, STONE), (8, 5, 6, 9, STONE),
                     (9, 4, 4, 1, STONE), (2, 12, 12, 2, SHADE), (4, 9, 2, 2, GOLD),
                     (10, 6, 2, 3, GOLD)]),
        "medicine": icon([(2, 4, 12, 10, WHITE), (6, 2, 4, 1, STEEL), (5, 3, 6, 1, STEEL),
                          (7, 6, 2, 6, GREEN), (5, 8, 6, 2, GREEN)]),
        "parts": icon([(4, 4, 8, 8, STEEL), (7, 2, 2, 12, STEEL), (2, 7, 12, 2, STEEL),
                       (3, 3, 2, 2, STEEL), (11, 3, 2, 2, STEEL), (3, 11, 2, 2, STEEL),
                       (11, 11, 2, 2, STEEL), (6, 6, 4, 4, DARK)]),
    }


def frame(size, edge, inner, fill):
    """A nine-slice frame, `size` square: an edge a pixel wide, a line
    inside it, and a fill, its corners cut by a pixel."""
    pixels = []
    for j in range(size):
        row = []
        for i in range(size):
            depth = min(i, j, size - 1 - i, size - 1 - j)
            corner = min(i, size - 1 - i) + min(j, size - 1 - j)
            if corner == 0:
                row.append((0, 0, 0, 0))
            elif depth == 0 or corner == 2 and depth == 1:
                row.append(edge)
            elif depth == 1:
                row.append(inner)
            else:
                row.append(fill)
        pixels.append(row)
    return pixels


def prefab(name, sprite, parts, layer, note):
    """A hull's prefab: its sprite in layer 2, and its parts, solid on
    `layer`, colliding with nothing, as a hull's parts stop no one; each
    part's points on a line of their own."""
    lines = [f"// {line}" for line in note]
    lines += [
        "{",
        f'  "name": "{name}",',
        '  "components": {',
        f'    "Sprite": {{ "atlas": "atlas/sprites.kbj", "sprite": "{sprite}", "frame": 0, '
        '"layer": 2 },',
        '    "Hull": {',
        '      "parts": [',
    ]
    for index, part in enumerate(parts):
        points = ", ".join(f"[{x}, {y}]" for x, y in clockwise(part))
        comma = "," if index + 1 < len(parts) else ""
        lines += [
            "        {",
            f'          "shape": {{ "Polygon": {{ "points": [{points}] }} }},',
            f'          "layer": ["{layer}"],',
            '          "mask": []',
            "        }" + comma,
        ]
    lines += ["      ]", "    }", "  }", "}"]
    return "\n".join(lines) + "\n"


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "assets")
    sprites = os.path.join(root, "sprites")
    fonts = os.path.join(root, "fonts")
    prefabs = os.path.join(root, "data", "prefabs")
    os.makedirs(sprites, exist_ok=True)
    os.makedirs(fonts, exist_ok=True)
    os.makedirs(prefabs, exist_ok=True)
    images = [
        ("ship", ship(), (16, 13), True),
        ("raider", raider(), (15, 13), True),
        ("turret", turret(), (3, 3), True),
        ("shot", shot(), (4, 1), True),
        ("glow", glow(), (8, 8), True),
        ("beam", beam(), (0, 3), False),
        ("star", star(), (2, 2), False),
        ("white", [[(255, 255, 255, 255)]], None, True),
    ]
    images += [(f"item_{name}", pixels, (8, 8), False) for name, pixels in items().items()]
    for name, pixels, pivot, trim in images:
        with open(os.path.join(sprites, f"{name}.png"), "wb") as out:
            out.write(png(len(pixels[0]), len(pixels), pixels))
        if pivot is not None:
            with open(os.path.join(sprites, f"{name}.sprite.jsonc"), "w", encoding="utf-8") as out:
                out.write(sidecar(pivot, trim))
    # The frames' corners are clear, and a frame is cut whole.
    frames = [
        ("panel", frame(12, (92, 132, 184, 255), (34, 52, 84, 255), (12, 18, 34, 255))),
        ("button", frame(8, (255, 255, 255, 255), (190, 196, 208, 255), (214, 220, 230, 255))),
    ]
    for name, pixels in frames:
        with open(os.path.join(fonts, f"{name}.png"), "wb") as out:
            out.write(png(len(pixels[0]), len(pixels), pixels))
        with open(os.path.join(fonts, f"{name}.sprite.jsonc"), "w", encoding="utf-8") as out:
            out.write(sidecar((0, 0), False))
    hulls = [
        ("ship_hull", "sprites/ship", SHIP, "Player",
         ["The player's ship's sprite and hull, written by games/fleet/make_sprites.py",
          "from the polygons its pixels are drawn from: a fuselage, then the wing",
          "above it and the one below, in pixels from the ship's middle, nose to +X.",
          "`ship.jsonc` extends it."]),
        ("raider_hull", "sprites/raider", RAIDER, "Raiders",
         ["A raider's sprite and hull, written by games/fleet/make_sprites.py from",
          "the polygons its pixels are drawn from: a body, then the prong above it",
          "and the one below, in pixels from the raider's middle, nose to +X.",
          "`raider.jsonc` extends it."]),
    ]
    for name, sprite, parts, layer, note in hulls:
        with open(os.path.join(prefabs, f"{name}.jsonc"), "w", encoding="utf-8") as out:
            out.write(prefab(name, sprite, parts, layer, note))


if __name__ == "__main__":
    main()
