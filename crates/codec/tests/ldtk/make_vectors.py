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

"""LDtk test vectors for nadir-codec.

    python3 crates/codec/tests/ldtk/make_vectors.py crates/codec/tests/ldtk fuzz/corpus/ldtk

writes, into the first directory given:

  project.ldtk                       a project of LDtk 1.5.3 with one level
                                     of each layer type: entities with a
                                     field of each type, an IntGrid with
                                     tiles by rules, an auto-layer, tiles by
                                     hand, two of them in one cell
  external.ldtk                      a project that saves its two levels apart
  external/0000-Level_0.ldtkl        its levels
  external/0001-Level_1.ldtkl
  writer.ldtk                        a project for the LDtk writer
                                     (ADR-0111): no auto-layer rules, so
                                     its level can be resized; entities
                                     with fields of each type it writes,
                                     with defaults, and one out of bounds;
                                     a tile set with spacing and padding; a
                                     layer of cells of 8 offset by less
                                     than a cell; a GridVania world
  writer_apart.ldtk                  the same, saved apart, in a world laid
  writer_apart/0000-Cave.ldtkl       out in a line: its entities have no
                                     place in the world

and the same, flat, into the second, the `ldtk` fuzz target's seeds
(`external_level_0.ldtkl`, `external_level_1.ldtkl`), but for the level
file of `writer_apart.ldtk`, which the target does not read against its
project.

No LDtk editor wrote them: they follow LDtk 1.5.3's JSON schema
(https://ldtk.io/files/JSON_SCHEMA.json), with every member it requires and
the values an editor would give, tab-indented as LDtk saves (ADR-0038).
The writer's are laid out as LDtk lays out its saves, as
`assets/levels/field.ldtk` is: a value that holds no object on one line,
with no space in a list of numbers or strings.
Only Python's standard library is used.
"""
import json
import os
import sys

JSON_VERSION = "1.5.3"
APP_BUILD_ID = 473703

# The tile set: tiles.png, 8 x 4 tiles of 16 (the sandbox's), and LDtk's own
# icons.
TILES = 1
ICONS = 2
# The layers, top-most first, as LDtk lists them.
ENTITIES = 10
COLLISION = 11
SHADOWS = 12
GROUND = 13
# The entities and the enum.
TREE = 20
ROCK = 21
KIND = 30


def iid(n):
    """A fixed instance id, shaped as LDtk's UUIDs are."""
    return "8e1b2c30-%04x-11ef-%04x-%012x" % (n, n * 7 % 0x10000, n * 1031)


def header():
    return {
        "fileType": "LDtk Project JSON",
        "app": "LDtk",
        "doc": "https://ldtk.io/json",
        "schema": "https://ldtk.io/files/JSON_SCHEMA.json",
        "appAuthor": "Sebastien 'deepnight' Benard",
        "appVersion": JSON_VERSION,
        "url": "https://ldtk.io",
    }


def tileset_defs():
    tiles = {
        "__cWid": 8,
        "__cHei": 4,
        "identifier": "Tiles",
        "uid": TILES,
        "relPath": "../sprites/tiles.png",
        "embedAtlas": None,
        "pxWid": 128,
        "pxHei": 64,
        "tileGridSize": 16,
        "spacing": 0,
        "padding": 0,
        "tags": [],
        "tagsSourceEnumUid": None,
        "enumTags": [],
        "customData": [
            {"tileId": 4, "data": '{"tall": [1, 2]}'},
            {"tileId": 5, "data": '{"frames": 2, "ms": 600}'},
            {"tileId": 8, "data": '{"frames": 4, "ms": 250}'},
        ],
        "savedSelections": [],
        "cachedPixelData": None,
    }
    icons = dict(tiles)
    icons.update({
        "__cWid": 32,
        "__cHei": 32,
        "identifier": "Internal_Icons",
        "uid": ICONS,
        "relPath": None,
        "embedAtlas": "LdtkIcons",
        "pxWid": 512,
        "pxHei": 512,
        "customData": [],
    })
    return [tiles, icons]


def layer_def(uid, identifier, kind, tileset, values=(), source=None):
    return {
        "__type": kind,
        "identifier": identifier,
        "type": kind,
        "uid": uid,
        "doc": None,
        "uiColor": None,
        "gridSize": 16,
        "guideGridWid": 0,
        "guideGridHei": 0,
        "displayOpacity": 1,
        "inactiveOpacity": 1,
        "hideInList": False,
        "hideFieldsWhenInactive": True,
        "canSelectWhenInactive": True,
        "renderInWorldView": True,
        "pxOffsetX": 0,
        "pxOffsetY": 0,
        "parallaxFactorX": 0,
        "parallaxFactorY": 0,
        "parallaxScaling": True,
        "requiredTags": [],
        "excludedTags": [],
        "autoTilesKilledByOtherLayerUid": None,
        "uiFilterTags": [],
        "useAsyncRender": False,
        "intGridValues": [
            {"value": value, "identifier": name, "color": color, "tile": None, "groupUid": 0}
            for value, name, color in values
        ],
        "intGridValuesGroups": [],
        "autoRuleGroups": [],
        "autoSourceLayerDefUid": source,
        "tilesetDefUid": tileset,
        "tilePivotX": 0,
        "tilePivotY": 0,
        "biomeFieldUid": None,
    }


def layer_defs():
    return [
        layer_def(ENTITIES, "Entities", "Entities", None),
        layer_def(COLLISION, "Collision", "IntGrid", TILES,
                  [(1, "solid", "#4C4C4C"), (2, "water", "#3D8EDB")]),
        layer_def(SHADOWS, "Shadows", "AutoLayer", TILES, source=COLLISION),
        layer_def(GROUND, "Ground", "Tiles", TILES),
    ]


def field_def(uid, identifier, kind, internal, array=False, null=True):
    return {
        "identifier": identifier,
        "doc": None,
        "__type": kind,
        "uid": uid,
        "type": internal,
        "isArray": array,
        "canBeNull": null,
        "arrayMinLength": None,
        "arrayMaxLength": None,
        "editorDisplayMode": "Hidden",
        "editorDisplayScale": 1,
        "editorDisplayPos": "Above",
        "editorLinkStyle": "StraightArrow",
        "editorDisplayColor": None,
        "editorAlwaysShow": False,
        "editorShowInWorld": True,
        "editorCutLongValues": True,
        "editorTextSuffix": None,
        "editorTextPrefix": None,
        "useForSmartColor": False,
        "exportToToc": False,
        "searchable": False,
        "min": None,
        "max": None,
        "regex": None,
        "acceptFileTypes": None,
        "defaultOverride": None,
        "textLanguageMode": None,
        "symmetricalRef": False,
        "autoChainRef": True,
        "allowOutOfLevelRef": True,
        "allowedRefs": "OnlySame",
        "allowedRefsEntityUid": None,
        "allowedRefTags": [],
        "tilesetUid": None,
    }


# The tree's fields: one of each type, as (uid, name, __type, internal type,
# is an array, its __value).
TREE_FIELDS = [
    (40, "Health__max", "Int", "F_Int", False, 12),
    (41, "Speed", "Float", "F_Float", False, 1.5),
    (42, "Solid", "Bool", "F_Bool", False, True),
    (43, "Name", "String", "F_String", False, "Oak by the path"),
    (44, "Note", "Multilines", "F_Text", False, "Two lines\nof text"),
    (45, "Tint", "Color", "F_Color", False, "#3D8E2B"),
    (46, "Target", "Point", "F_Point", False, {"cx": 2, "cy": 1}),
    (47, "Script", "FilePath", "F_Path", False, "scripts/tree.txt"),
    (48, "Kind", "LocalEnum.Kind", "F_Enum(%d)" % KIND, False, "Oak"),
    (49, "Drops", "Array<Int>", "F_Int", True, [1, 2, 3]),
    (50, "Friend", "EntityRef", "F_EntityRef", False, {
        "entityIid": iid(301), "layerIid": iid(201), "levelIid": iid(100), "worldIid": iid(1)}),
    (51, "Icon", "Tile", "F_Tile", False, {"tilesetUid": TILES, "x": 64, "y": 0, "w": 16, "h": 32}),
    (52, "Unset", "Int", "F_Int", False, None),
]
# The rock's one field.
ROCK_FIELDS = [(53, "Health__max", "Int", "F_Int", False, 3)]


def entity_def(uid, identifier, width, height, fields):
    return {
        "identifier": identifier,
        "uid": uid,
        "tags": [],
        "exportToToc": False,
        "allowOutOfBounds": False,
        "doc": None,
        "width": width,
        "height": height,
        "resizableX": False,
        "resizableY": False,
        "minWidth": None,
        "maxWidth": None,
        "minHeight": None,
        "maxHeight": None,
        "keepAspectRatio": False,
        "tileOpacity": 1,
        "fillOpacity": 0.08,
        "lineOpacity": 0,
        "hollow": False,
        "color": "#94D9B3",
        "renderMode": "Rectangle",
        "showName": True,
        "tilesetId": None,
        "tileRenderMode": "FitInside",
        "tileRect": None,
        "uiTileRect": None,
        "nineSliceBorders": [],
        "maxCount": 0,
        "limitScope": "PerLevel",
        "limitBehavior": "MoveLastOne",
        "pivotX": 0.5,
        "pivotY": 1,
        "fieldDefs": [field_def(*field[:4], array=field[4]) for field in fields],
    }


def defs():
    return {
        "layers": layer_defs(),
        "entities": [
            entity_def(TREE, "Tree", 16, 32, TREE_FIELDS),
            entity_def(ROCK, "Rock", 16, 16, ROCK_FIELDS),
        ],
        "tilesets": tileset_defs(),
        "enums": [{
            "identifier": "Kind",
            "uid": KIND,
            "values": [
                {"id": "Oak", "tileRect": None, "color": 0},
                {"id": "Pine", "tileRect": None, "color": 0},
            ],
            "iconTilesetUid": None,
            "externalRelPath": None,
            "externalFileChecksum": None,
            "tags": [],
        }],
        "externalEnums": [],
        "levelFields": [],
    }


def tile(px, src, t, f=0, a=1, d=None):
    # A tile placed by hand keeps its cell's index (cx + cy x 4), a tile of
    # a rule the rule and the cell.
    cell = px[1] // 16 * 4 + px[0] // 16
    return {"px": px, "src": src, "f": f, "t": t, "d": d if d is not None else [cell], "a": a}


def field(spec):
    uid, name, kind, internal, array, value = spec
    return {
        "__identifier": name,
        "__type": kind,
        "__value": value,
        "__tile": None,
        "defUid": uid,
        "realEditorValues": [],
    }


def entity(n, uid, identifier, cell, size, fields):
    width, height = size
    # Its pivot, at the bottom middle, in the level's pixels.
    px = [cell[0] * 16 + width // 2, (cell[1] + 1) * 16]
    return {
        "__identifier": identifier,
        "__grid": list(cell),
        "__pivot": [0.5, 1],
        "__tags": [],
        "__tile": None,
        "__smartColor": "#94D9B3",
        "iid": iid(n),
        "width": width,
        "height": height,
        "defUid": uid,
        "px": px,
        "fieldInstances": [field(spec) for spec in fields],
        "__worldX": px[0],
        "__worldY": px[1],
    }


def layer(n, level_uid, identifier, kind, uid, tileset, csv=(), grid=(), auto=(), entities=()):
    return {
        "__identifier": identifier,
        "__type": kind,
        "__cWid": 4,
        "__cHei": 3,
        "__gridSize": 16,
        "__opacity": 1,
        "__pxTotalOffsetX": 0,
        "__pxTotalOffsetY": 0,
        "__tilesetDefUid": tileset,
        "__tilesetRelPath": "../sprites/tiles.png" if tileset is not None else None,
        "iid": iid(n),
        "levelId": level_uid,
        "layerDefUid": uid,
        "pxOffsetX": 0,
        "pxOffsetY": 0,
        "visible": True,
        "optionalRules": [],
        "intGridCsv": list(csv),
        "autoLayerTiles": list(auto),
        "seed": 1234567 + n,
        "overrideTilesetUid": None,
        "gridTiles": list(grid),
        "entityInstances": list(entities),
    }


def field_layers(level_uid, base):
    """The layers of a level of 4 x 3 cells, top-most first."""
    walls = [1, 1, 1, 1, 1, 2, 0, 1, 1, 1, 1, 1]
    return [
        layer(base + 1, level_uid, "Entities", "Entities", ENTITIES, None, entities=[
            entity(301, TREE, "Tree", (1, 0), (16, 32), TREE_FIELDS),
            entity(302, ROCK, "Rock", (2, 1), (16, 16), ROCK_FIELDS),
        ]),
        layer(base + 2, level_uid, "Collision", "IntGrid", COLLISION, TILES, csv=walls, auto=[
            # Stones where the walls are, by a rule (d: [rule, cell]).
            tile([16 * (i % 4), 16 * (i // 4)], [48, 0], 3, d=[700, i])
            for i, value in enumerate(walls) if value == 1
        ]),
        layer(base + 3, level_uid, "Shadows", "AutoLayer", SHADOWS, TILES, auto=[
            tile([32, 16], [48, 16], 11, a=0.5, d=[701, 6]),
        ]),
        layer(base + 4, level_uid, "Ground", "Tiles", GROUND, TILES, grid=[
            tile([0, 0], [0, 0], 0),
            # Tufts over the grass in the same cell: stacked.
            tile([0, 0], [16, 0], 1),
            tile([16, 16], [0, 16], 8),
            tile([32, 16], [0, 0], 0, f=3),
            tile([48, 16], [64, 0], 4),
            tile([32, 32], [80, 0], 5, f=1),
        ]),
    ]


def level(n, uid, identifier, layers, external=None):
    return {
        "identifier": identifier,
        "iid": iid(n),
        "uid": uid,
        "worldX": 64 * uid,
        "worldY": 0,
        "worldDepth": 0,
        "pxWid": 64,
        "pxHei": 48,
        "__bgColor": "#40465B",
        "bgColor": None,
        "useAutoIdentifier": True,
        "bgRelPath": None,
        "bgPos": None,
        "bgPivotX": 0.5,
        "bgPivotY": 0.5,
        "__smartColor": "#ADADB5",
        "__bgPos": None,
        "externalRelPath": external,
        "fieldInstances": [],
        "layerInstances": layers,
        "__neighbours": [],
    }


def project(levels, external_levels):
    return {
        "__header__": header(),
        "iid": iid(1),
        "jsonVersion": JSON_VERSION,
        "appBuildId": APP_BUILD_ID,
        "nextUid": 60,
        "identifierStyle": "Capitalize",
        "toc": [],
        "worldLayout": "Free",
        "worldGridWidth": 256,
        "worldGridHeight": 256,
        "defaultLevelWidth": 64,
        "defaultLevelHeight": 48,
        "defaultPivotX": 0,
        "defaultPivotY": 0,
        "defaultGridSize": 16,
        "defaultEntityWidth": 16,
        "defaultEntityHeight": 16,
        "bgColor": "#40465B",
        "defaultLevelBgColor": "#696A79",
        "minifyJson": False,
        "externalLevels": external_levels,
        "exportTiled": False,
        "simplifiedExport": False,
        "imageExportMode": "None",
        "exportLevelBg": True,
        "pngFilePattern": None,
        "backupOnSave": False,
        "backupLimit": 10,
        "backupRelPath": None,
        "levelNamePattern": "Level_%idx",
        "tutorialDesc": None,
        "customCommands": [],
        "flags": ["UseMultilinesType"],
        "defs": defs(),
        "levels": levels,
        "worlds": [],
        "dummyWorldIid": iid(2),
    }


def text(value):
    return json.dumps(value, indent="\t", ensure_ascii=False) + "\n"


def write(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as out:
        out.write(text(value))


# The writer's vectors (ADR-0111): uids of their own definitions.
PADDED = 1
W_ENTITIES = 10
W_WALLS = 11
W_GROUND = 12
W_DECOR = 13
HERO = 20
MARKER = 21
DOOR = 22
W_KIND = 30
MOOD = 31


def wrapped(kind, value):
    """A value as LDtk keeps one it was given: its constructor, and it."""
    return {"id": kind, "params": [value]}


def writer_defs():
    tiles = tileset_defs()[0]
    tiles.update({
        # floor((128 - 2 x 2 + 1) / (16 + 1)) x floor((64 - 2 x 2 + 1) / 17)
        "__cWid": 7,
        "__cHei": 3,
        "uid": PADDED,
        "identifier": "Padded",
        "relPath": "../sprites/padded.png",
        "spacing": 1,
        "padding": 2,
        "customData": [],
    })
    walls = layer_def(W_WALLS, "Walls", "IntGrid", None,
                      [(1, "solid", "#4C4C4C"), (2, "water", "#3D8EDB")])
    decor = layer_def(W_DECOR, "Decor", "Tiles", PADDED)
    decor["gridSize"] = 8

    def fields(*specs):
        made = []
        for uid, name, kind, internal, null, default in specs:
            made.append(field_def(uid, name, kind, internal, array=kind.startswith("Array"),
                                  null=null))
            made[-1]["defaultOverride"] = default
        return made

    hero = entity_def(HERO, "Hero", 16, 16, [])
    hero.update({
        "tags": ["player"],
        "color": "#E04040",
        "tilesetId": PADDED,
        "tileRect": {"tilesetUid": PADDED, "x": 2, "y": 2, "w": 16, "h": 16},
        "fieldDefs": fields(
            (40, "Health", "Int", "F_Int", False, wrapped("V_Int", 3)),
            (41, "Speed", "Float", "F_Float", False, None),
            (42, "Brave", "Bool", "F_Bool", False, wrapped("V_Bool", True)),
            (43, "Name", "String", "F_String", True, None),
            (44, "Motto", "Multilines", "F_Text", False, None),
            (45, "Script", "FilePath", "F_Path", True, None),
            (46, "Kind", "LocalEnum.Kind", "F_Enum(%d)" % W_KIND, False,
             wrapped("V_String", "Oak")),
            (47, "Mood", "ExternEnum.Mood", "F_Enum(%d)" % MOOD, True, None),
        ),
    })
    marker = entity_def(MARKER, "Marker", 8, 8, [])
    marker.update({"allowOutOfBounds": True, "color": "#FFCC00", "pivotX": 0, "pivotY": 0})
    door = entity_def(DOOR, "Door", 16, 32, [])
    door.update({
        "color": "#806040",
        "pivotX": 1,
        "pivotY": 1,
        "fieldDefs": fields(
            (48, "Locked", "Bool", "F_Bool", True, None),
            (49, "Keys", "Array<String>", "F_String", True, None),
        ),
    })

    def enum(uid, name, values, external=None):
        return {
            "identifier": name,
            "uid": uid,
            "values": [{"id": value, "tileRect": None, "color": 0} for value in values],
            "iconTilesetUid": None,
            "externalRelPath": external,
            "externalFileChecksum": None if external is None else "0d2f7c6b",
            "tags": [],
        }

    return {
        "layers": [
            layer_def(W_ENTITIES, "Entities", "Entities", None),
            walls,
            layer_def(W_GROUND, "Ground", "Tiles", PADDED),
            decor,
        ],
        "entities": [hero, marker, door],
        "tilesets": [tiles],
        "enums": [enum(W_KIND, "Kind", ["Oak", "Pine"])],
        "externalEnums": [enum(MOOD, "Mood", ["Calm", "Angry"], "../data/moods.txt")],
        "levelFields": [],
    }


def padded(t):
    """Tile t's corner in padded.png: 2 + its column, or row, x 17."""
    return [2 + t % 7 * 17, 2 + t // 7 * 17]


def placed(px, t, columns, grid=16, f=0):
    """A tile placed by hand, in the cell d = cx + cy x columns."""
    d = px[1] // grid * columns + px[0] // grid
    return {"px": px, "src": padded(t), "f": f, "t": t, "d": [d], "a": 1}


def given(uid, name, kind, value, editor):
    """A field instance: its value, and the values LDtk was given."""
    return {
        "__identifier": name,
        "__type": kind,
        "__value": value,
        "__tile": None,
        "defUid": uid,
        "realEditorValues": editor,
    }


def placed_entity(n, identifier, uid, px, size, pivot, color, fields, world, tags=(), tile=None):
    """An entity, with its pivot at px: in the cell LDtk gives it, its place
    less one where its pivot is 1, over 16, rounded toward zero."""
    grid = [int((px[axis] - (1 if pivot[axis] == 1 else 0)) / 16) for axis in (0, 1)]
    made = {
        "__identifier": identifier,
        "__grid": grid,
        "__pivot": list(pivot),
        "__tags": list(tags),
        "__tile": tile,
        "__smartColor": color,
        "iid": iid(n),
        "width": size[0],
        "height": size[1],
        "defUid": uid,
        "px": px,
        "fieldInstances": fields,
    }
    if world is not None:
        made["__worldX"] = px[0] + world[0]
        made["__worldY"] = px[1] + world[1]
    return made


def writer_layers(world):
    """The layers of the cave, 64 x 48 pixels, top-most first."""
    hero = placed_entity(401, "Hero", HERO, [24, 32], (16, 16), (0.5, 1), "#E04040", [
        given(40, "Health", "Int", 5, [wrapped("V_Int", 5)]),
        given(41, "Speed", "Float", 1.5, [wrapped("V_Float", 1.5)]),
        # Not set: its default.
        given(42, "Brave", "Bool", True, []),
        given(43, "Name", "String", "Ada", [wrapped("V_String", "Ada")]),
        given(44, "Motto", "Multilines", "", []),
        given(45, "Script", "FilePath", None, []),
        given(46, "Kind", "LocalEnum.Kind", "Pine", [wrapped("V_String", "Pine")]),
        given(47, "Mood", "ExternEnum.Mood", None, []),
    ], world, tags=["player"], tile={"tilesetUid": PADDED, "x": 2, "y": 2, "w": 16, "h": 16})
    door = placed_entity(403, "Door", DOOR, [48, 48], (16, 32), (1, 1), "#806040", [
        given(48, "Locked", "Bool", True, [wrapped("V_Bool", True)]),
        given(49, "Keys", "Array<String>", ["Gold"], [wrapped("V_String", "Gold")]),
    ], world)
    entities = [
        hero,
        # Out of the level, as its definition allows.
        placed_entity(402, "Marker", MARKER, [-8, 8], (8, 8), (0, 0), "#FFCC00", [], world),
        door,
        placed_entity(404, "Marker", MARKER, [56, 40], (8, 8), (0, 0), "#FFCC00", [], world),
    ]
    walls = layer(411, 0, "Walls", "IntGrid", W_WALLS, None,
                  csv=[1, 1, 1, 1, 1, 0, 2, 1, 1, 0, 0, 1])
    ground = layer(412, 0, "Ground", "Tiles", W_GROUND, PADDED, grid=[
        placed([0, 0], 0, 4),
        # A tuft over the floor, in the same cell.
        placed([0, 0], 8, 4),
        placed([16, 16], 3, 4, f=1),
        placed([48, 32], 20, 4),
    ])
    # Cells of 8, the layer moved 4 right and 4 up: ceil((64 - 4) / 8) x
    # ceil((48 + 4) / 8) of them.
    decor = layer(413, 0, "Decor", "Tiles", W_DECOR, PADDED, grid=[
        placed([8, 0], 1, 8, grid=8),
        placed([56, 48], 2, 8, grid=8),
    ])
    decor.update({
        "__cWid": 8,
        "__cHei": 7,
        "__gridSize": 8,
        "__pxTotalOffsetX": 4,
        "__pxTotalOffsetY": -4,
        "pxOffsetX": 4,
        "pxOffsetY": -4,
    })
    layers = [
        layer(410, 0, "Entities", "Entities", W_ENTITIES, None, entities=entities),
        walls,
        ground,
        decor,
    ]
    for made in layers:
        if made["__tilesetDefUid"] is not None:
            made["__tilesetRelPath"] = "../sprites/padded.png"
    return layers


def writer_files():
    files = {}
    for name, layout, world, apart in [
        ("writer", "GridVania", [256, 128], False),
        # A world in a line has no places for its levels: -1.
        ("writer_apart", "LinearHorizontal", [-1, -1], True),
    ]:
        cave = level(400, 0, "Cave", writer_layers(None if apart else world))
        cave.update({"worldX": world[0], "worldY": world[1], "__bgColor": "#2E2A33"})
        made = project([cave], False)
        made.update({"worldLayout": layout, "nextUid": 60, "defs": writer_defs()})
        made["iid"] = iid(3)
        if apart:
            path = "writer_apart/0000-Cave.ldtkl"
            files[path] = dict({"__header__": header()}, **cave)
            made["externalLevels"] = True
            made["levels"] = [dict(cave, layerInstances=None, externalRelPath=path)]
        files[name + ".ldtk"] = made
    return files


def scalar(value):
    return not isinstance(value, (dict, list))


def inline(value):
    """Whether LDtk writes a value inside one on one line: a number, a
    string, or a list of them."""
    if isinstance(value, dict):
        return not value
    if isinstance(value, list):
        return all(scalar(item) for item in value)
    return True


def laid_out(value, depth=0):
    """A value as LDtk lays it out: an object of values that are inline on
    one line, `{ "a": 1, "b": [1,2] }`; the rest a member or item a line,
    tab-indented."""
    tabs = "\t" * (depth + 1)
    if isinstance(value, dict):
        if not value:
            return "{}"
        if all(inline(item) for item in value.values()):
            return "{ %s }" % ", ".join(
                "%s: %s" % (json.dumps(key), laid_out(item, depth))
                for key, item in value.items())
        return "{\n%s\n%s}" % (",\n".join(
            "%s%s: %s" % (tabs, json.dumps(key), laid_out(item, depth + 1))
            for key, item in value.items()), "\t" * depth)
    if isinstance(value, list):
        if all(scalar(item) for item in value):
            return "[%s]" % ",".join(laid_out(item, depth) for item in value)
        return "[\n%s\n%s]" % (",\n".join(
            tabs + laid_out(item, depth + 1) for item in value), "\t" * depth)
    return json.dumps(value, ensure_ascii=False)


def write_laid_out(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as out:
        out.write(laid_out(value) + "\n")


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    vectors, corpus = sys.argv[1], sys.argv[2]

    field = level(100, 0, "Field", field_layers(0, 200))
    files = {"project.ldtk": project([field], False)}

    external = []
    for index in range(2):
        name = "Level_%d" % index
        path = "external/%04d-%s.ldtkl" % (index, name)
        whole = level(110 + index, index, name, field_layers(index, 220 + 10 * index))
        # A level file has the level, with its layers, and a header.
        files[path] = dict({"__header__": header()}, **whole)
        external.append(level(110 + index, index, name, None, external=path))
    files["external.ldtk"] = project(external, True)

    for path, value in files.items():
        write(os.path.join(vectors, path), value)
        flat = path.replace("external/0000-Level_0", "external_level_0").replace(
            "external/0001-Level_1", "external_level_1")
        write(os.path.join(corpus, flat), value)

    for path, value in writer_files().items():
        write_laid_out(os.path.join(vectors, path), value)
        if not path.endswith(".ldtkl"):
            write_laid_out(os.path.join(corpus, path), value)


if __name__ == "__main__":
    main()
