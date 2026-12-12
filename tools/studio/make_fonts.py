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

"""The studio's bitmap fonts, baked from Saira and JetBrains Mono.

    python3 -B tools/studio/make_fonts.py [ASSETS]

writes, into ASSETS (the studio's `tools/studio/assets/` if none is given):

  fonts/body.fnt     Saira Regular at 13 px, lines 20 apart: the UI's body
  fonts/label.fnt    Saira SemiBold at 12 px, 1 px between letters, lines
                     18 apart: the labels of buttons, chips and tabs
  fonts/eyebrow.fnt  Saira SemiBold at 11 px, 3 px between letters, lines
                     17 apart: eyebrows, the small labels over a group
  fonts/mono.fnt     JetBrains Mono Regular at 12 px, lines 18 apart: paths,
                     numbers and logs
  fonts/<name>_0.png each font's page: white glyphs in the alpha, clear
                     around them
  fonts/white.png    4 x 4 white pixels, which the UI's boxes are drawn of,
                     tinted
  fonts/OFL-Saira.txt, fonts/OFL-JetBrainsMono.txt
                     the fonts' license, the SIL Open Font License 1.1,
                     copied from tools/studio/fonts/

each font in BMFont's text format, Unicode: printable ASCII and the marks
the studio draws past it (… · – — › • ×). The sizes, weights and spacing
are those of Cargobay's theme, `cargobay-dark` (ADR-0097): CSS pixels, an em
of `size` pixels, lines 1.5 times the size apart, rounded, and the letter
spacing of a role (0.10em and 0.28em) rounded to whole pixels and added to
each glyph's advance, as BMFont's advances are whole pixels.

The glyphs are drawn by FreeType, the system's library, through ctypes:
grayscale, with its light hinting, which fits the glyphs to the pixel grid
vertically only. The fonts' kerning is in their GPOS tables, which
FreeType's kerning call does not read, so the fonts have no kerning pairs.

The TrueType files are in tools/studio/fonts/, taken from Cargobay's
assets/fonts/ on 2026-12-11 (Saira 1.101 from
https://github.com/Omnibus-Type/Saira, JetBrains Mono 2.304 from
https://github.com/JetBrains/JetBrainsMono), with their licenses. Neither
license reserves a font name, so the baked fonts keep theirs.

The cook packs the glyphs and the white image into the atlas of the group
`fonts`, `atlas/fonts.kbj`, and writes each font's file,
`atlas/fonts/<name>.font.kbj`, which the studio loads. The files are
committed: this script is how they were made, and it is run by hand to
remake them, never by a build. It writes the same bytes each time with the
same FreeType.
"""

import ctypes
import ctypes.util
import os
import shutil
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
SOURCES = os.path.join(HERE, "fonts")

# Each font: its name, its TrueType file, its size in pixels, the pixels
# added between letters, and its face as the .fnt names it.
FONTS = [
    ("body", "saira/Saira-Regular.ttf", 13, 0, "Saira"),
    ("label", "saira/Saira-SemiBold.ttf", 12, 1, "Saira SemiBold"),
    ("eyebrow", "saira/Saira-SemiBold.ttf", 11, 3, "Saira SemiBold"),
    ("mono", "jetbrains-mono/JetBrainsMono-Regular.ttf", 12, 0, "JetBrains Mono"),
]

LICENSES = [
    ("saira/OFL.txt", "OFL-Saira.txt"),
    ("jetbrains-mono/OFL.txt", "OFL-JetBrainsMono.txt"),
]

# Printable ASCII, then the marks past it, each kept only if the font has it.
CHARS = [chr(c) for c in range(0x20, 0x7F)] + list("…·–—›•×")

# The page's width; its height is the smallest power of two that fits.
PAGE_W = 256
# Clear pixels between two glyphs on the page.
GAP = 1

# FreeType's flags, from freetype.h.
FT_LOAD_RENDER = 1 << 2
FT_LOAD_TARGET_LIGHT = 1 << 16
FT_PIXEL_MODE_GRAY = 2

FT_Pos = ctypes.c_long
FT_Fixed = ctypes.c_long


class FT_Generic(ctypes.Structure):
    _fields_ = [("data", ctypes.c_void_p), ("finalizer", ctypes.c_void_p)]


class FT_BBox(ctypes.Structure):
    _fields_ = [("x_min", FT_Pos), ("y_min", FT_Pos), ("x_max", FT_Pos), ("y_max", FT_Pos)]


class FT_Vector(ctypes.Structure):
    _fields_ = [("x", FT_Pos), ("y", FT_Pos)]


class FT_Bitmap(ctypes.Structure):
    _fields_ = [
        ("rows", ctypes.c_uint),
        ("width", ctypes.c_uint),
        ("pitch", ctypes.c_int),
        ("buffer", ctypes.POINTER(ctypes.c_ubyte)),
        ("num_grays", ctypes.c_ushort),
        ("pixel_mode", ctypes.c_ubyte),
        ("palette_mode", ctypes.c_ubyte),
        ("palette", ctypes.c_void_p),
    ]


class FT_Glyph_Metrics(ctypes.Structure):
    _fields_ = [
        (name, FT_Pos)
        for name in (
            "width",
            "height",
            "hori_bearing_x",
            "hori_bearing_y",
            "hori_advance",
            "vert_bearing_x",
            "vert_bearing_y",
            "vert_advance",
        )
    ]


class FT_GlyphSlotRec(ctypes.Structure):
    # The fields up to the bitmap's place; FreeType owns the rest.
    _fields_ = [
        ("library", ctypes.c_void_p),
        ("face", ctypes.c_void_p),
        ("next", ctypes.c_void_p),
        ("glyph_index", ctypes.c_uint),
        ("generic", FT_Generic),
        ("metrics", FT_Glyph_Metrics),
        ("linear_hori_advance", FT_Fixed),
        ("linear_vert_advance", FT_Fixed),
        ("advance", FT_Vector),
        ("format", ctypes.c_uint),
        ("bitmap", FT_Bitmap),
        ("bitmap_left", ctypes.c_int),
        ("bitmap_top", ctypes.c_int),
    ]


class FT_Size_Metrics(ctypes.Structure):
    _fields_ = [
        ("x_ppem", ctypes.c_ushort),
        ("y_ppem", ctypes.c_ushort),
        ("x_scale", FT_Fixed),
        ("y_scale", FT_Fixed),
        ("ascender", FT_Pos),
        ("descender", FT_Pos),
        ("height", FT_Pos),
        ("max_advance", FT_Pos),
    ]


class FT_SizeRec(ctypes.Structure):
    _fields_ = [
        ("face", ctypes.c_void_p),
        ("generic", FT_Generic),
        ("metrics", FT_Size_Metrics),
    ]


class FT_FaceRec(ctypes.Structure):
    # The fields up to the size; FreeType owns the rest.
    _fields_ = [
        ("num_faces", ctypes.c_long),
        ("face_index", ctypes.c_long),
        ("face_flags", ctypes.c_long),
        ("style_flags", ctypes.c_long),
        ("num_glyphs", ctypes.c_long),
        ("family_name", ctypes.c_char_p),
        ("style_name", ctypes.c_char_p),
        ("num_fixed_sizes", ctypes.c_int),
        ("available_sizes", ctypes.c_void_p),
        ("num_charmaps", ctypes.c_int),
        ("charmaps", ctypes.c_void_p),
        ("generic", FT_Generic),
        ("bbox", FT_BBox),
        ("units_per_em", ctypes.c_ushort),
        ("ascender", ctypes.c_short),
        ("descender", ctypes.c_short),
        ("height", ctypes.c_short),
        ("max_advance_width", ctypes.c_short),
        ("max_advance_height", ctypes.c_short),
        ("underline_position", ctypes.c_short),
        ("underline_thickness", ctypes.c_short),
        ("glyph", ctypes.POINTER(FT_GlyphSlotRec)),
        ("size", ctypes.POINTER(FT_SizeRec)),
    ]


def freetype():
    """The system's FreeType, its calls typed."""
    name = ctypes.util.find_library("freetype")
    if name is None:
        sys.exit("make_fonts.py: FreeType was not found; install libfreetype6")
    ft = ctypes.CDLL(name)
    ft.FT_Init_FreeType.argtypes = [ctypes.POINTER(ctypes.c_void_p)]
    ft.FT_New_Face.argtypes = [
        ctypes.c_void_p,
        ctypes.c_char_p,
        ctypes.c_long,
        ctypes.POINTER(ctypes.POINTER(FT_FaceRec)),
    ]
    ft.FT_Set_Pixel_Sizes.argtypes = [ctypes.POINTER(FT_FaceRec), ctypes.c_uint, ctypes.c_uint]
    ft.FT_Get_Char_Index.argtypes = [ctypes.POINTER(FT_FaceRec), ctypes.c_ulong]
    ft.FT_Get_Char_Index.restype = ctypes.c_uint
    ft.FT_Load_Char.argtypes = [ctypes.POINTER(FT_FaceRec), ctypes.c_ulong, ctypes.c_int32]
    ft.FT_Done_Face.argtypes = [ctypes.POINTER(FT_FaceRec)]
    ft.FT_Done_FreeType.argtypes = [ctypes.c_void_p]
    return ft


def check(error, what):
    if error != 0:
        sys.exit(f"make_fonts.py: FreeType failed to {what}: error {error}")


def round_26_6(value):
    """A FreeType 26.6 fixed-point value, rounded to whole pixels."""
    return (value + 32) >> 6


def rasterize(ft, library, path, size):
    """The font's ascender and descender in pixels, and each character it
    has: (char, width, height, left, top, advance, coverage rows)."""
    face = ctypes.POINTER(FT_FaceRec)()
    check(ft.FT_New_Face(library, path.encode(), 0, ctypes.byref(face)), f"open {path}")
    check(ft.FT_Set_Pixel_Sizes(face, 0, size), f"size {path} at {size} px")
    metrics = face.contents.size.contents.metrics
    ascender = round_26_6(metrics.ascender)
    descender = round_26_6(metrics.descender)
    glyphs = []
    for char in CHARS:
        if ft.FT_Get_Char_Index(face, ord(char)) == 0:
            continue
        check(
            ft.FT_Load_Char(face, ord(char), FT_LOAD_RENDER | FT_LOAD_TARGET_LIGHT),
            f"draw {char!r} of {path}",
        )
        slot = face.contents.glyph.contents
        bitmap = slot.bitmap
        if bitmap.width and bitmap.pixel_mode != FT_PIXEL_MODE_GRAY:
            sys.exit(f"make_fonts.py: {char!r} of {path} is not drawn in gray")
        rows = []
        for y in range(bitmap.rows):
            start = y * bitmap.pitch
            rows.append(bytes(bitmap.buffer[start + x] for x in range(bitmap.width)))
        glyphs.append(
            (
                char,
                bitmap.width,
                bitmap.rows,
                slot.bitmap_left,
                slot.bitmap_top,
                round_26_6(slot.advance.x),
                rows,
            )
        )
    ft.FT_Done_Face(face)
    return ascender, descender, glyphs


def pack(glyphs):
    """Each glyph's place on the page, in rows left to right, and the
    page's height."""
    places = []
    x = y = row = 0
    for glyph in glyphs:
        width, height = glyph[1], glyph[2]
        if x + width > PAGE_W:
            x, y, row = 0, y + row + GAP, 0
        places.append((x, y))
        x += width + GAP
        row = max(row, height)
    used = y + row
    height = 16
    while height < used:
        height *= 2
    return places, height


def png(width, height, rgba):
    """A PNG of straight RGBA at 8 bits, from rows of `width` pixels."""
    raw = b"".join(
        b"\0" + bytes(rgba[y * width * 4 : (y + 1) * width * 4]) for y in range(height)
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def bake(ft, library, name, source, size, tracking, face):
    """The font's .fnt text and its page's PNG."""
    ascender, descender, glyphs = rasterize(ft, library, os.path.join(SOURCES, source), size)
    line_height = int(size * 1.5 + 0.5)
    # CSS's half-leading: the line's spare height split above and below the
    # glyphs' ascender and descender.
    base = (line_height - (ascender - descender)) // 2 + ascender
    places, page_h = pack(glyphs)
    page = bytearray(PAGE_W * page_h * 4)
    lines = [
        f'info face="{face}" size=-{size} bold=0 italic=0 charset="" unicode=1 '
        "stretchH=100 smooth=1 aa=1 padding=0,0,0,0 spacing=1,1 outline=0",
        f"common lineHeight={line_height} base={base} scaleW={PAGE_W} scaleH={page_h} "
        "pages=1 packed=0 alphaChnl=0 redChnl=4 greenChnl=4 blueChnl=4",
        f'page id=0 file="{name}_0.png"',
        f"chars count={len(glyphs)}",
    ]
    for (char, width, height, left, top, advance, rows), (x, y) in zip(glyphs, places):
        for row, coverage in enumerate(rows):
            for column, alpha in enumerate(coverage):
                at = ((y + row) * PAGE_W + x + column) * 4
                page[at : at + 4] = bytes((255, 255, 255, alpha))
        lines.append(
            f"char id={ord(char)} x={x} y={y} width={width} height={height} "
            f"xoffset={left} yoffset={base - top} xadvance={advance + tracking} "
            "page=0 chnl=15"
        )
    return "\n".join(lines) + "\n", png(PAGE_W, page_h, page), len(glyphs)


def main():
    assets = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "assets")
    folder = os.path.join(assets, "fonts")
    os.makedirs(folder, exist_ok=True)
    ft = freetype()
    library = ctypes.c_void_p()
    check(ft.FT_Init_FreeType(ctypes.byref(library)), "start")
    for name, source, size, tracking, face in FONTS:
        text, page, count = bake(ft, library, name, source, size, tracking, face)
        with open(os.path.join(folder, f"{name}.fnt"), "w", encoding="utf-8", newline="\n") as out:
            out.write(text)
        with open(os.path.join(folder, f"{name}_0.png"), "wb") as out:
            out.write(page)
        print(f"{folder}: {name}.fnt, {face} at {size} px, {count} glyphs")
    ft.FT_Done_FreeType(library)
    with open(os.path.join(folder, "white.png"), "wb") as out:
        out.write(png(4, 4, b"\xff" * 64))
    for source, copy in LICENSES:
        shutil.copyfile(os.path.join(SOURCES, source), os.path.join(folder, copy))
    print(f"{folder}: white.png, {', '.join(copy for _, copy in LICENSES)}")


if __name__ == "__main__":
    main()
