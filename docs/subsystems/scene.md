# Subsystem: `nadir-scene`

Reflection, prefabs, levels, data files, saves, game states and a game's own
modes. This is where our "serde + reflection" replacement lives (ADR-0007).

## Reflection via `macro_rules!`

Rust has no runtime reflection. Saves, prefabs, the inspector and settings
all need to walk fields by name. Rather than proc macros (which would
realistically need `syn`/`quote`), a declarative macro defines the struct
**and** its reflection impl together:

```rust
nadir_scene::reflect_struct! {
    /// Hit points of a damageable entity.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Health {
        pub current: i32,
        pub max: i32,
    }
}

nadir_scene::reflect_enum! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Facing { #[default] Down, Up, Left, Right }
}
```

(Since M4.6, `Facing` is the engine's own component, as here, which
`nadir::animate` mirrors sprites by: ADR-0024.)

Generated (built in M4.2; ADR-0020 records where this differs from the
first sketch):

```rust
pub trait Reflect: 'static {
    fn type_name(&self) -> &'static str;                   // "Health"
    fn kind(&self) -> ReflectKind;                         // Struct | Enum | Primitive | List | Option | Handle
    fn fields(&self) -> &'static [FieldInfo];              // name, type as written, doc comment as written
    fn variants(&self) -> &'static [&'static str] { &[] }  // an enum's, by name (M7.10, ADR-0062)
    fn field(&self, index: usize) -> Option<&dyn Reflect>; // struct fields; list and option elements
    fn field_mut(&mut self, index: usize) -> Option<&mut dyn Reflect>;
    fn to_value(&self, cx: &mut ReflectContext<'_>) -> Value;  // nadir_codec::json::Value
    fn apply_value(&mut self, v: &Value, cx: &mut ReflectContext<'_>) -> Result<(), ReflectError>;
}                                                          // missing fields keep their value
pub trait FromValue: Reflect + Sized {
    const TYPE_NAME: &'static str;
    fn from_value(v: &Value, cx: &mut ReflectContext<'_>) -> Result<Self, ReflectError>;
}
```

- **The context** (`ReflectContext::new(source)`) carries the source's
  name, the path to the field at hand (`cx.field(name, …)`,
  `cx.key(name, …)` for a name the data gives, `cx.index(i, …)`) and the
  warnings. Errors and warnings name the source and the path, as in:
  data/prefabs/slime.kbj: at `components.Health.max`: expected an integer,
  found a string. As built in M5.8 (ADR-0038), it may also hold:
  - the asset server, shared to write handles (`with_assets`), or exclusive
    with a `Scope` to read them, each loaded in that scope (`loading`); a
    context for a hash (`hashing`, `is_hashing`) never loads;
  - resources a type needs, found by their type (`with_resource`,
    `resource`): the facade's `Clips` and `CollisionLayers`;
  - another source for a part of the value (`with_source`), as each of a
    prefab's layers has its own file.

  `ReflectErrorKind` is `#[non_exhaustive]` since M5.8, which added
  `MissingField`, `NoContext`, `BadAssetPath` and `UnknownName`.
- **`FromValue`** is implemented per type. The macros make a struct from its
  `Default` with the data applied, so a struct needs `Default`; one with a
  `Color` field needs a hand-written one, since `Color` has none.
- **Built-in impls:** `bool`, the integers up to 64 bits (`i8` to `i64`,
  `isize`, `u8` to `u64`, `usize`), `f32`, `f64`, `String`, `Vec2`,
  `IVec2`, `Color`, `Rect`, `Option<T>`, `Vec<T>`, and an asset's
  `Handle<T>` (M5.8) as its asset's path, a string: written through the
  context's server, `null` with a warning for a handle the server does not
  know; read by checking the path is an asset path of one of `T`'s
  extensions and loading it in the context's scope, which needs a loading
  context. An `Entity` (M9.4, ADR-0068) as its entity's `SaveId`, through
  the context's `SaveIdMap` (`ReflectContext::with_save_ids`, which saves
  give it): `null`, with a warning, for one without an id; for a hash,
  `[index, generation]`; read back through the map, an id it lacks
  `ReflectErrorKind::UnknownEntity`.
- **Encodings** (ADR-0020):
  - integers are JSON integers; a `u64` or `usize` too large for an `i64` is
    a string of digits;
  - floats are numbers, and integers are read as floats too; non-finite
    floats become `null` in text, so they do not survive it;
  - `Vec2` and `IVec2`: `[x, y]`;
  - `Color`: `"#rrggbb"`, or `"#rrggbbaa"` when not opaque;
  - `Rect`: `{"min": [x, y], "max": [x, y]}`; applying one sets only the
    corners it names;
  - `Option<T>`: `null` or the value, so `Some(None)` reads back as `None`;
  - `Vec<T>`: an array, which replaces the list once every element is read.
- **Unknown fields** in data produce a warning naming the file, the type and
  the field. They are never silently ignored: the first 32
  (`MAX_WARNINGS`) are logged and kept in the context; past them, one
  line is logged and the rest are only counted
  (`ReflectContext::warnings_left_out`), so that a hostile file cannot fill
  the log (M11.8).
- **Quotes:** an error or warning quotes at most 64 characters of a text
  from data, then `…`, since such a text may be 1 MiB long. The fields of
  `ReflectErrorKind`, `PrefabError` and `SaveError` keep the whole text;
  `ReflectError::path` and `ReflectWarning::field` hold the cut one.
- **Supported shapes:**
  - named-field structs, and unit structs (written as `{}`: tags)
  - unit-only enums, written as the variant's name
  - newtype structs (`reflect_newtype!`), written as the value they wrap
- **Not supported:** generics, enums with data, and raw identifiers
  (`r#type`) as field names. Write those `Reflect` impls by hand when
  needed; the switch trigger is in the dependency policy, row 9.
- **`TypeRegistry`:** components register with
  `app.register_component::<Health>()` (the facade's, M4.4; the registry's
  own is `register_component::<T: Component + FromValue>()`; the registry is
  a world resource), which records:
  - the name (`T::TYPE_NAME`; two types with one name panic)
  - constructors from `Value` (`Registration::from_value`)
  - an insert-into-world function (`insert`, through `Commands`;
    `TypeRegistry::register_components` registers the types with a world)
  - inspector hooks (`inspect` and `inspect_mut`, which hold the type's
    borrow while their callback runs), and `remove`, which takes an
    entity's component away through commands (M7.10, ADR-0062)
  - a walk of the type's components in storage order (`each`, M4.7), under
    `TypeRegistry::hash_world(world, cx)`: a 64-bit FNV-1a of every
    registered type's components, by entity, through `to_value`. Zeros of
    either sign hash as one, and so do all NaNs. Determinism tests compare
    it tick after tick (ADR-0025).

  A hash leaves out what the engine rewrites each frame: the context is
  for a hash (`ReflectContext::hashing`), and the facade's `Sprite` leaves
  out its texture, uv, size, pivot and `flip.x`, which `nadir::animate`
  writes (ADR-0038; M9.4's `saved` flag is per type, so a per-field marker
  is still to come).

  `xtask` cannot find unregistered components. Each prefab is checked
  against the registry when it loads (`PrefabLibrary::load` takes the
  registry, and `PrefabLibrary::check` checks one at will), and a spawn
  checks a level's overrides too; the debug-build check of every prefab
  file at startup is deferred (ADR-0038).
- **The engine's components** (the facade's, M4.4, ADR-0022):
  - reflected: `Transform` as `{"position": [x, y], "rotation": r}` (the
    rotation from M13.1, 0 when left out, ADR-0106), `Velocity` as
    `[x, y]` in pixels a second, `Player` as `{}`, `SaveId` (nadir-scene's
    since M9.4, which the facade re-exports) as an integer, `Facing`
    (M4.6) as its variant's name, and `TimeScale` (M18.1, ADR-0139) as a
    number;
  - reflected by hand (M5.8, ADR-0038, `crates/engine/src/reflected.rs`):
    - `Sprite` as its fields, `{"texture": "atlas/sprites_0.qoi", "uv":
      {...}, "size": [w, h], "pivot": [x, y], "rotation": 0.0, "color":
      "#ffffff", "layer": 0, "sort": "YSort", "flip": {"x": false, "y":
      false}, "blend": "Alpha"}`, `sort` also `{"Fixed": n}`, `blend`
      also `"Additive"` or `"Multiply"` (M13.5, ADR-0118: blend modes per
      sprite); read, it may name a frame of a
      cooked atlas instead, `{"atlas": "atlas/sprites.kbj", "sprite":
      "sprites/hero", "frame": 0}`, which gives its texture, uv, size and
      pivot (`Sprite::from_atlas`), the fields beside it applying over
      them; it needs a `texture` or an `atlas`, and a `sprite` or `frame`
      without its `atlas` is an error, since a sprite keeps no atlas: a
      layer that changes the frame names the atlas and sprite again;
    - `Collider` as `{"shape": {"Circle": {"radius": 6}}, "offset": [x,
      y], "layer": ["World"], "mask": "all", "kind": "Solid"}`, the shape
      also `{"Aabb": {"half": [x, y]}}`, a mask `"all"` or a list of the
      names `App::collision_layers` gives the bits, and bit numbers for
      the rest; read, it needs its `shape`, the rest defaulting as
      `Collider::solid` has them;
    - `Animator` as `{"clip": "enemies/slime/idle"}`, its clip's name in
      the facade's `Clips` (`Clips::find`); its time and finished flag are
      transient, and a read one starts its clip (ADR-0024). A clip with no
      name is written as `null`, with a warning, and for a hash as its
      handle's index and generation;
  - `Parent`, by hand, as `{"entity": <save id>, "offset": [x, y],
    "rotation": r}` (M9.7, ADR-0078; the rotation from M13.1, 0 when left
    out, ADR-0106): its entity is read and written only through a
    context's save ids, so only a save can give one, never a prefab or a
    level;
  - never in data: `PrevTransform`, which the engine gives every drawn
    entity.

## Prefabs

```jsonc
// assets/data/prefabs/slime.jsonc
{
  "name": "slime",                     // its file's stem
  "extends": "enemy_base",            // single inheritance, resolved at load, cycle-checked
  "components": {
    "Sprite":   { "atlas": "atlas/enemies.kbj", "sprite": "enemies/slime", "frame": 0 },
    "Animator": { "clip": "enemies/slime/idle" },   // a clip of Clips: the tag `idle` of `enemies/slime.json`
    "Health":   { "current": 12, "max": 12 },
    "Collider": { "shape": { "Circle": { "radius": 6 } }, "layer": ["Enemy"], "mask": ["World", "Player"] }
  }
}
```

As built in M5.8 (ADR-0038):

- Cooked to KBJ, `data/prefabs/slime.kbj` (M5.6, ADR-0035), and read with
  `nadir_codec::prefab` (M5.7): `name`, `extends` and `components`, no
  `null` component, so a derived prefab cannot remove its base's.
- `PrefabLibrary`, a world resource of every `App`, loads a prefab and the
  prefabs it extends (`load`, through the asset server, before it
  returns), and checks their components against the registry, at most 16
  of them (`MAX_EXTENDS`): an unknown component, a cycle
  (`slime -> enemy_base -> slime`), a longer chain, a missing base and a
  file whose prefab is named otherwise are errors (`PrefabError`).
  Following a chain compares the prefabs' names where they are and copies
  them only into an error, so spawning an entity of the longest chain
  copies none of its names (M11.8). It keeps each prefab it read; `remove` takes one out, so that the next
  `load` reads its file again (M5.17).
- `PrefabLibrary::spawn(name, overrides, registry, commands, cx)` makes
  each component's value from its layers: the furthest base's, then each
  derived prefab's applied onto it, then the override's
  (`Registration::insert_layers`), so a field none names keeps its
  default and a component one alone has comes from it; an override may add
  a component the prefab lacks. Every component is made before the entity
  is spawned, so a spawn that fails leaves no entity: an unknown
  component (`PrevTransform` among them) names the file that gave it, the
  prefab and the component, and a value that does not fit names its file
  and its place: `components.<Type>.<field>` of a prefab's file, or
  `entities[<i>].overrides.<Type>.<field>` of a level's.
- **The work budget** (M11.10, ADR-0102): a prefab's values are made
  again for each entity of it, so a level of many entities of one large
  prefab could take minutes and gigabytes to spawn from a small file. One
  `spawn`, `spawn_level` or `restore` may make at most
  `PrefabLibrary::work_budget()` bytes of values through prefabs: 64 MiB
  (`DEFAULT_WORK_BUDGET`) unless `set_work_budget` changes it.
  - The bytes are counted as nadir-codec counts a tree against
    `max_decoded_bytes` (ADR-0100): 56 for each component and each member
    of an object, 32 for each item of an array, and the bytes of each name
    and string. `{"Health": {"max": 12}}` takes 121.
  - Each prefab's count, `Prefab::work`, is taken once, when the library
    adds it. An entity costs its prefab's count and its bases', plus its
    own overrides' (a save's entity's components), and the entities of one
    call share the budget.
  - The entity that would pass the budget is refused with
    `PrefabError::OverBudget`, which names the file and the entity
    (`entities[3]`), before any of its values is made; as with any error,
    a level or save that fails spawns none. An entity of a save with no
    prefab does not count: its components are the save's own, which the
    payload's limit bounds.
  - The sandbox's prefabs are 1.0–1.4 KB each, so the budget holds about
    48,000 entities of them. At the budget, 20 entities of a prefab of
    100,000 integers, 64,002,460 bytes, spawned in 126–144 ms in the test
    profile and 32–44 ms in release, on an i7-11800H under Linux
    (2026-12-09).
- The context gives what the values need: the facade's `loading_context`
  holds the asset server, with the scope handles load in, the `Clips` and
  the `CollisionLayers`. `spawn` takes the library, the registry and the
  commands as arguments, so the ECS needs no access to resources from
  `Commands`.

## Levels

- `.klvl` (cooked from LDtk) contains:
  - tile layers, each of a tile set, a sprite of an atlas: a tile or none
    in each cell, with its flips, row by row; chunking is the renderer's
    (ADR-0038)
  - the collision grid
  - tall-tile sprites
  - entity instances (prefab name, position, field overrides)
  - level metadata (music, ambience, camera bounds)
- As built in M5.8, `Level` is the level file as an asset (`.klvl`,
  `nadir_codec::level`, M5.7), and `PrefabLibrary::spawn_level` spawns its
  entities through their prefabs, with their overrides, after
  `PrefabLibrary::load_level` loads them, and returns each with its
  position; the context loads their handles in `Scope::Level`. Every
  entity is made before any is spawned, so a level that fails spawns none.
- `load_level(name)` is the facade's, as nadir-scene cannot depend on
  nadir-render. As built in M5.10 (ADR-0038), `App::load_level`, or
  `nadir::load_level` on a world:
  1. Removes the previous level (`nadir::unload_level`): it despawns the
     entities it spawned, takes its tile layers out of `TileLayers` and
     the clips it added out of `Clips`, empties the grid, puts back the
     clear color it replaced, and unloads `Scope::Level`.
  2. Reads `levels/<name>.klvl` and its prefabs before it returns, the
     prefabs checked against the registry, in `Scope::Level`.
  3. Reads its tile sets' atlases, and adds their clips to `Clips`, but
     those of an atlas the game added already: `Clips` knows an atlas by
     its pages.
  4. Spawns its tall tiles, each a `Sprite` of its block
     (`TileSet::block_uv`) with its feet at its place, then its entities
     through their prefabs, each with its `Transform` at its place.
  5. Adds each tile layer to the facade's `TileLayers`, which the engine's
     `nadir::extract_level` draws each frame, in frame `Extract`, before the
     game's, its background the clear color, with no allocation once the
     frame's list has room (M4.5, ADR-0023). It sets the grid with
     `Collisions::set_grid`, on the collision layer it names, which the
     game must have named (`App::collision_layers`); a level with none
     leaves an empty grid.
  It logs how long it took. `CurrentLevel`, a resource, says what it made.
  A `LevelError` says why a level did not load: the previous one is gone
  then, and nothing of the new one is in the world but the prefabs it
  read, which the `PrefabLibrary` keeps. Its textures stream
  in as any do, a frame or more later; the game state `Loading` (M9.1,
  below) loads a level behind a loading screen and waits for them. The clips of an atlas
  only a prefab names, not a tile set, are not added: the cook lists only
  tile sets' atlases among a level's assets. It does not play the level's
  `music` or `ambience`, nor use its camera bounds, yet: the cook writes
  none of them (the roadmap's backlog, ADR-0051). A game's music comes
  from the facade's `MusicArea`s (`docs/subsystems/audio.md`).
- **Into a group** (M18.4, ADR-0144; `ecs.md`, "Groups"): a level can load beside
  the main one, as a battle's arena does while the map sleeps.
  `load_level(name)` loads the main group's, and
  `load_level_into(name, group)` another group's, in place of that group's last
  one alone. It goes through the same steps, but:
  - Each entity that it spawns gets the component `Group`, unless its prefab or
    the level gives it one.
  - Its assets load in `Scope::Group(n)`, and its grid is its group's
    (`Collisions::set_group_grid`).
  - Its tile layers are drawn while its group is, after those of the
    lower-numbered groups. The background of the first level drawn is the clear
    color.
  - A level can be in one group at a time, since its entities have the same
    `SaveId`s each time it loads: `LevelError::InUse`.
  - `CurrentLevel::in_group(group)` gives the `LoadedLevel` of a group. The
    resource's older methods tell of the main group's.
- **`unload_group(group)`** removes a group: its level, as `unload_level` removes
  the main one, then every other entity in the group, its particles, and its
  scope. What a level spawned goes with it, even what the game has moved to
  another group since. A system asks for either through `Groups`
  (`load_level_into`, `unload`), and the engine does it between ticks ("Game
  states", below).
- **Reloaded, under `dev`** (M5.17, ADR-0043): the facade's hot reload
  makes the current level again once its file, an atlas, or a prefab was
  reloaded, from its files as they are then. Since M18.4 it does so for the level
  of each group: for the one whose file changed, or for all of them after an
  atlas or a prefab. Unlike a load, it keeps the
  handles a game may hold: it unloads no scope, its tile layers keep
  their handles in `TileLayers` (a layer more is added, one fewer
  removed), and its atlases' clips keep theirs, each atlas held again
  before the last hold goes. Its entities are spawned anew, with new ids,
  and what happened to them since the load is undone. A level that cannot
  be made again stays as it was. A prefab reloaded replaces the one of its
  name in the `PrefabLibrary`, so a level made again, and the game's next
  spawn, read it; the entities spawned of it outside the level stay as
  they were. Under `dev`, before a level's prefabs are read, those whose
  files the asset server no longer holds, as after the last load
  unloaded `Scope::Level`, are removed from the library
  (`PrefabLibrary::remove`), so that the level reads them, and the hot
  reload watches them, again; without `dev` the library keeps them.

## Data files

Built in M17.6 as described here (`crates/scene/src/data_file.rs`,
ADR-0138). A game's own data, such as its weapons, is a table or any other
JSONC file below `assets/data/`. The cook writes it as KBJ, a table after
checking it by its schema (`assets-and-codecs.md`, "Data `data/<path>.kbj`"
and "Table schemas"). `DataFile` is that file as an asset, and `read` makes
the game's own structs of it:

```rust
nadir_scene::reflect_struct! {
    /// A row of `assets/data/guns.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct GunRow {
        pub id: String,
        pub damage: f32,
        pub sound: Option<String>,
    }
}

let guns = server.load_now::<DataFile>("data/guns.kbj", &mut ctx)?;
let guns = server.get(guns).ok_or("the guns did not load")?;
let rows: Vec<GunRow> = guns.read()?;
```

- **A table is a list of its rows**, so it reads as a `Vec` of a struct with
  the table's fields. A row leaves out a field with no value, whose schema
  says `"required": false`, and the struct keeps its default there: make
  such a field an `Option`.
- **An error** names the file, the row, counted from 0, and the field:
  ``data/guns.kbj: at `[1].damage`: expected a number, found a string``.
- **A column that has no field** is left out, with a warning in the log. A
  field that has no column keeps its default, with no warning, as in any
  reflected value. So a game should have a test that compares the two, as
  the fleet does (`games/fleet/src/tables.rs`).
- **What the rows mean is the game's to check.** The cook has checked their
  types, their ranges, their ids and their references. A reference is the
  other row's id, a string, and the game finds the row.
- **Reloaded, under `dev`:** the asset server reads a changed file again, as
  any asset's. What the game made of it stays as it was until the game reads
  it again, and `AssetServer::drain_swapped::<DataFile>()` gives the handles
  of the files that changed. The fleet makes its tables again then, and when
  its atlas changed too, as they hold their sprites' places, outlines and
  points.

## Saves

- Format `.ksav`:
  - header: magic `KSAV`, format version `u16`, game version string, UTC
    timestamp, payload CRC32
  - payload: KBJ, written through reflection

  ```
  { "globals": {resource name: value}, "entities": [ { "id": SaveId, "prefab": name?, "components": {..} } ] }
  ```
- **What gets saved:** only entities with a `SaveId`, and only components
  registered as `saved`. Transient components (velocity, animation time) are
  rebuilt on load.
- **Atomic write:**
  1. Write `slot1.ksav.tmp` and flush (`File::sync_all`).
  2. Rename the current `slot1.ksav` to `slot1.ksav.bak`.
  3. Rename the temp file to `slot1.ksav`.

  On load, if the main file fails its CRC or parse, fall back to `.bak` and
  tell the player.
- **Migrations:** `fn migrate_v1_to_v2(&mut Value)` functions, applied in
  order, with fixture tests for every version ever shipped.

As built in M9.4 (ADR-0068; `crates/scene/src/save.rs`, the bytes in
`nadir_codec::ksav`, `docs/subsystems/assets-and-codecs.md`):

- **The file**, version 1: a 24-byte header, `"KSAV" | version u16 |
  game_version_len u16 | crc32 u32 | saved_at i64 | payload_size u32`,
  the game's version, then the payload's KBJ. The time is in seconds since
  1970 UTC, and the CRC-32 covers every byte after it. The payload, a
  `SaveData`, has `next_id` beside the sketch's members: the counter, so
  that no id is given out twice.
- **The types:** `SaveId(u64)` (moved from the facade, which re-exports it
  as `nadir::SaveId`); `SaveIds`, the world's counter, a resource
  (`assign`, `next_id`); `SaveIdMap`, which entity has which id
  (`of_world`, `insert`, `id`, `entity`), its ids in a B-tree, since they
  come from files and the engine's hasher has no seed, so ids made to
  collide in a hash map would make a load quadratic (M11.8); and `SpawnedFrom(String)`, which
  `PrefabLibrary::spawn` and `spawn_level` give every entity they spawn.
  It is not in the registry, so prefabs, levels, the inspector and the
  world hash do not see it. `TypeRegistry::register_components` registers
  `SaveId` and `SpawnedFrom` with the world.
- **What is saved:** components registered with
  `TypeRegistry::register_saved_component` (`Registration::is_saved`),
  and resources registered with `register_saved_resource`, as `globals`;
  `register_component` stays unsaved. A `SaveId` is the entity's `id`,
  never one of its components.
- **`capture(world, registry, cx)`** gives the payload: each entity with a
  `SaveId`, by id, its `SpawnedFrom` as its `prefab`, its saved components
  in the registry's order; the saved resources the world has; the
  world's `SaveIds`, or, without one, the largest id below 2^62 (where a
  level's ids start, `level::MIN_ID`) plus one, or 1. The same world gives the
  same bytes. Two entities of one id are `SaveError::DuplicateId`.
- **`restore(data, world, registry, library, cx)`** spawns each saved
  entity anew, through commands, and returns them in the save's order:
  - each is alive at once, so that the context's `SaveIdMap` holds the
    new entities while the values are read;
  - one of a prefab is made as `PrefabLibrary::spawn` makes one, its saved
    components applied over the prefab's, and keeps its `SpawnedFrom`, so
    a component the prefab gives comes back, even one of a saved type the
    entity had lost; one of none, of its saved components alone. Load the
    prefabs first (`PrefabLibrary::load_save`);
  - every value is made before anything changes, so a load that fails
    changes nothing but the entities it reserved, despawned with the
    commands; an unknown component or resource is an error, as in
    prefabs, and a game fixes up an old save's `SaveData` before it;
  - then the entities that had a `SaveId` are despawned and the new ones
    get their components and ids, when the commands are applied, and
    the saved resources replace the world's, at once (the world must have
    them); the world's `SaveIds`, if any, goes on from the save's. A load
    gives the saved entities new `Entity`s, and entities without a
    `SaveId`, such as a level's scenery, stay.
- **The check** (M18.3, ADR-0143): `check_restore`, which takes what `restore`
  does, says beforehand whether the save fits. It makes every value, with the
  save's entities in a world of their own, then drops them, so it changes
  nothing. The facade asks it before it ends the play that a save replaces.
- **The atomic write** is `write_file(path, data, game_version)`: it reads
  its bytes back, as `read_file` would, and refuses a `next_id` as
  `read_file` does, before it writes any, so that a save that would not
  read is never written; then the three steps above (`temp_path`,
  `backup_path`). `read_file(path, limits)` reads a file only if it is a
  regular file, not a folder or a FIFO, which would make the game wait,
  and no larger than a save can be: its header, 65,535 bytes of game
  version and `max_decoded_bytes` together, checked before it reads, and
  read no further than that. It falls back to the backup on any failure
  of the file (damaged, cut short, missing, not a regular file, too large,
  a version it cannot migrate, or a `next_id` that is not below 2^62 or
  not above each of its entities' ids below 2^62, which would give out an
  id again: `SaveError::BadNextId`), with a warning, and `LoadedSave::from_backup`
  says why; if neither reads, `SaveError::Unreadable`, and
  `SaveError::is_missing` is an empty slot.
- **Migrations:** `Migration` is `fn(&mut Value)`; `MIGRATIONS` has none
  yet (index `i` turns version `i + 1` into `i + 2`, checked against
  `ksav::VERSION` when it compiles); `migrate(payload, version, list)`
  runs those from the file's version on. A migration leaves each object's
  members in the order `SaveData::to_value` writes them, which
  `ksav::read` checks once the last has run (ADR-0112). Version 1's fixture,
  `crates/scene/tests/saves/v1.ksav`, is written by `make_fixture.py`
  beside it and never again.

As built in M9.7 (ADR-0078), the facade saves a game with these:

- **Ids:** every `App` has a `SaveIds`, which gives out ids from 1 up. A
  level's entities have the ids the cook made of their LDtk instance ids,
  from 2^62 to 2^63 − 1 (the level file's version 2,
  `docs/subsystems/assets-and-codecs.md`), which `load_level` gives as
  their `SaveId`s: the same from one run, and one cook, to the next, and
  never one the counter gives out.
- **What is saved:** of the engine's components, `Transform`, `Player`,
  `Facing`, `Parent`, `TimeScale` (since M18.1) and `Group` (since M18.4);
  `Velocity`, `Sprite`, `Collider` and `Animator` are rebuilt by the game or
  given by the prefab.
  A game marks its own with `App::register_saved_component` and
  `App::register_saved_resource`.
- **Slots:** the resource `Saves` keeps each slot, named by 1 to 64
  lowercase ASCII letters, digits, `_` and `-`, but not a name Windows
  keeps for a device (`con`, `prn`, `aux`, `nul`, `com1`–`com9`,
  `lpt1`–`lpt9`), which `AssetPath` refuses too, as `<slot>.ksav` in its
  folder, which `App::run` makes `saves` in the game's data folder (on
  Linux `~/.local/share/<game>/saves`) unless the game set one.
  `Saves::save(slot)` and `Saves::load(slot)` ask; the engine makes the
  last asked for after the tick, or the frame stages, that asked, before
  the transition they queued, and neither while a level is loading. One that
  an enter or exit system asks for is made once its change is, before the
  next tick ("Game states", below).
- **A save** checks that each saved entity's `Parent` has a `SaveId`,
  names the level the world holds in the saved resource `SavedLevel`,
  then `capture`s the world, and has it `write_file`d, with
  `Config::version` as the game's version.
- **The write** is a thread's while `App::run` runs (built on December 28,
  2026, for ADR-0141: a thread writes the saves and the settings file, so
  that no frame waits for a disk). `write_file` returns once the disk has the
  file, which took up to 24.4 s while another program kept the disk busy.
  - The thread, `nadir-disk` (`crates/engine/src/disk.rs`), makes one write
    at a time, from a line. At most one waits there for each file: a later save
    of a slot takes the place of one that has not begun.
  - Once `write_file` has renamed the file into place, the thread flushes the
    folder, so that a power cut can't undo the rename. On Windows, `File::open`
    opens no folder, so there a power cut in the moments after can still bring
    back the save before.
  - The runs of a game take turns to write, because a player can start the game
    again while a closed run still writes. The thread holds the lock of
    `saves.lock`, an empty file in the game's data folder, from its first write
    until none waits. A run that can't have the lock warns once, and writes
    without turns.
  - A save is kept in memory until it is written, so at most 16 slots may
    have one that is not. A save of one slot more fails.
  - Until then, the slot has its new save all the same: `Saves::exists` says
    so, and a load restores it from memory.
  - `App::run` waits for the thread once the window has closed, for as long
    as it takes. A game started again meanwhile finds the save before until the
    new one is written. A game that ends any other way, killed or by
    `std::process::exit`, loses the saves that are not written. Their slots
    keep the save before, as `write_file` puts the new file in place last.
  - The time in the file's header is when it was written, which can be seconds
    after the game saved.
  - Without `App::run`, in `App::update` and `App::offscreen`, a save is
    written before the frame ends, so that tests and recordings go the same
    each time.
- **A load** `read_file`s the slot, then goes to `Loading` of its level.
  A level name whose file's path is not an asset path (over 1,012 bytes)
  is refused at once, and an error quotes what is not a level's name by
  its first 64 characters (M11.8).
  The level loads as any does, the game enters `InGame`, and its enter
  systems run (`Saves::loading` tells them a load is coming). Then the
  save is restored over the world: each saved entity of one of the
  level's ids is made of its prefab, then the level's overrides of it,
  then its saved components, so that a level's override of an unsaved
  component survives; a level's entity the save lacks stays gone. The
  restored entities of the level's ids replace the old ones in
  `CurrentLevel`, so the next level's load despawns them. A save of no
  level is restored at once, between ticks.
- **Timers:** once a game adds a timer key type (`App::add_timers`,
  M14.1, ADR-0121), the facade's `Timers` is a saved resource too: the
  timers' clock and each timer, its entity by its `SaveId`, which a load
  puts back with the rest (`docs/subsystems/ecs.md`, "Saved timers").
- **Stats:** once a game gives its stats (`App::add_stats`, M17.5,
  ADR-0137), the facade's `Stats` is a saved component, and the timers of
  its modifiers are saved with it (`docs/subsystems/stats.md`, "What a save
  holds").
- **The mode** (M18.3, ADR-0143): once a game adds its modes (`App::add_mode`),
  the mode and the change queued are a saved resource too, under the enum's
  name ("Modes", below).
- **Groups of entities** (M18.4, ADR-0144; `ecs.md`, "Groups"): the saved resource
  `SavedGroups`, which the facade sets before it saves, keeps the groups that are
  stopped or hidden, and the level of each but the main one, whose level is
  `SavedLevel`'s. So a game saved in a battle loads into it, with its map asleep:

  ```jsonc
  {"stopped": [0], "hidden": [0], "levels": [{"group": 1, "level": "arena"}]}
  ```

  - **With a main level,** the levels of the world's other groups go before it
    loads, as it may be one of them. Those of the save's other groups load right
    after it, so that their textures come in behind the loading screen too. The
    entities are restored over them as over the main one: each of an id that a
    level has gets that level's overrides, and goes with that level. If the game
    leaves the loading for its main menu before then, the levels of the save's
    other groups are taken out again.
  - **With none,** the main group's level stays, and the play goes on until the
    save is sure to fit. Then the play ends, the levels of the other groups are
    replaced, and the save is restored, all between the same two ticks.
  - **What is stopped or hidden** is set once the entities are there. What
    systems had asked of `Groups` is forgotten, as it was for the game that the
    save replaces. So is what the loading screen asks for once the save's levels
    are there, as the save has its own.
  - **A save that doesn't fit** is refused. What the game has then depends on
    what is wrong:
    - Nothing changes if its `levels` has one for the main group, two for one
      group, or a name that is no level's. Nor does anything if it has no main
      level, and one of its levels is the main group's now, or a value in it
      doesn't fit.
    - With a main level, a value that doesn't fit, or another level that is
      missing or damaged, is found once the main one has loaded. The game goes on
      in that level as a new game has it, with no other level, and every group run
      and drawn.
    - With none, a level that is missing or damaged is found once the play has
      ended. A new play starts, with no level but the main group's, and every
      group run and drawn.
  - **A save without it**, from before the game had groups, runs and draws them
    all. The format's version stays 1: it is one more value among the save's
    resources.
  - The save's assets load in the main level's scope, or in `Scope::Global`
    without one. So those that only a battle's restored entities use outlast the
    battle.
- **Background jobs** (`Jobs`, M16.3) are not saved, and a load leaves those
  under way as they are (`docs/subsystems/ecs.md`, "Background jobs").
- **A fast-forward** (`FastForward`, M18.2, ADR-0142) is not saved either, and
  a load ends the one under way or waiting, as it was for the game that is
  replaced. The load also ends the sounds that a pause held, but for those that
  loop (`audio.md`, "Pausing with the game").
- **The outcome** is a `SaveEvent` (`Saved`, `Loaded` with `from_backup`,
  `SaveFailed`, `LoadFailed` with `missing`), which the engine's
  `nadir::saves` sends to a tick's readers and the frame's. A load's comes in
  the next tick. A save's comes in the first tick after its file is on the
  disk, or its write failed: often the next one, but seconds later on a busy
  disk, in whatever state the game is in then. Which tick that is differs
  from run to run, so nothing that a replay must repeat may depend on it. A
  save of a slot takes the place of one that the game has not heard of yet,
  written or not, and only the later one's event comes. One that the engine
  refuses at once, as while a level loads, takes no place, so both events come.
  A slot's events come in the order in which its saves and loads ended.

### Content that changes

Not built: M19.5 will build it, and M21.6 will add mods (ADR-0104,
ADR-0105; `docs/space-fleet-games.md`, G20). Today a load is all or
nothing: a component or resource the game doesn't know is an error, so a
patch that removes an item type, or a player who removes a mod, breaks old
saves.

- A policy for components and resources the game no longer knows (M19.5):
  `Error`, today's and the default; `KeepAside`, which keeps their raw
  values beside the entity and writes them back at the next save, so that
  removing content and adding it back loses nothing; or `Drop`, which logs
  each type once.
- A reflected `CustomData` component that maps string keys to values, for
  state that a game, its scripts or a mod keep per entity (M19.5). The
  script state that M20.3 designs is to share its shape.
- A save will record its mods and their versions (M21.6), and a save loaded
  without one of its mods warns and keeps that mod's data aside.
- Rebuilding what isn't saved stays where M9.7 put it: systems that run on
  entering `InGame`, which `Saves::loading` tells that a load is coming.

## Game states

```rust
pub enum GameState { Boot, Loading(LevelId), MainMenu, InGame, Paused }
```

- A `StateMachine` resource holds the state and any queued transition.
- Systems can be registered `on_enter(state)`, `on_exit(state)`, or "only
  while in state X". This is implemented as a run condition the schedule
  checks before calling the system.
- Transitions happen between ticks, never mid-tick.

As built in M9.1 (ADR-0067):

- **The types** (`crates/scene/src/state.rs`): `LevelId` is a level's
  name, as `load_level` takes it. `GameState` is `Clone` and `Eq`, not
  `Copy`, for its `LevelId`; `Boot` is its default, and it displays as its
  variant's name, `Loading(field)` with the level. `StateKind` is its
  variant without the level: run conditions and enter and exit systems are
  by kind, so `Loading` of any level is one kind. `StateKind::in_play()`
  (M18.3) says whether it is `InGame` or `Paused`.
- **`StateMachine`**: `new(first)` (default `Boot`), `state()`,
  `is(kind)`, `queued()` and `set(next)`, which queues: a later `set`
  replaces the queued one, at debug level. It never changes by itself.
- **Run conditions**: `StateKind::condition()` is a `RunCondition`, the
  schedule's `fn(&World) -> bool`, one function per kind; it asks the state
  the machine is in, not the queued one.
- **Enter and exit systems** are `fn(&World, &Transition)`, `Transition {
  from: Option<GameState>, to: GameState }`, held by `StateSystems`
  (`on_enter`, `on_exit`, `describe`). `StateSystems::apply(&mut World)`
  makes at most one transition:
  - its first call runs the enter systems of the state the machine started
    in, from `None`, and leaves a transition queued before it for the next
    call;
  - after that it takes the queued transition, and drops one to the state
    the machine is in;
  - the exit systems of the kind left run, in the order added, while the
    machine is still in it, then their commands apply; the machine goes to
    the new state; its kind's enter systems run, then their commands
    apply; the transition is logged;
  - a transition these systems queue waits for the next call, which the
    facade makes before the next tick;
  - each runs through `nadir_ecs::run_system`, named in borrow panics and
    timed for the profiler.

  `StateSystems::apply_with(&mut World, before)` (M18.3) does the same, and
  calls `before` with the transition once it is sure to be made, before its
  exit systems run. The facade ends the play of the game's own mode there.
- **In the facade** (`crates/engine/src/states.rs`): every `App` has a
  `StateMachine` in `Boot`, and `App::add_fixed_system_in`,
  `App::add_frame_system_in`, `App::on_enter` and `App::on_exit`.
  `App::update` makes a transition as the frame starts (the first frame's
  start enters the first state), after each tick, and after the frame
  stages:
  - `Loading(level)`: no tick runs and the clock is not told the time, so
    the tick after the loading is the one after the last before it; the
    frame stages run, with the frame's real `dt`, and the engine's
    `nadir::extract_sprites` and `nadir::extract_level` do not, so the
    game's frame systems of `StateKind::Loading` draw a loading screen on
    the clear color. Once a frame's stages have run in the state, the
    next frame's start loads the level (`load_level`, which unloads the
    last level and its `Scope::Level`, and leaves the levels of the other
    groups, and what `Groups` says, as they are); the frames after wait until the
    asset server has no load pending, where the frames are drawn and so
    finish loads (`App::run` with a device, `App::offscreen`), and not at
    all where they are not; then the engine queues `InGame` and makes it.
    A `LevelError`, or without `dev` a failed texture of the level's tile
    sets, atlases or entities' sprites, is logged, the game stays in the
    state, and `App::run` ends with `Error::Level` (its dialog says why,
    a pack's opening error included), as does `Offscreen::frame`. Since M18.4, a
    failed texture of a group's level ends it too, and the error names that
    level.
  - `Paused`: the ticks come, latched and recorded as any, but
    `nadir::movement`, `nadir::parent_offsets` and `nadir::triggers` do
    not run (nor, since M9.5, `nadir::navigation`), and `RenderFrame::time` leaves out the time spent paused, so
    animators and animated tiles stand still and go on without a jump.
    `nadir::snapshot` runs, so that nothing is drawn between two places.
    The sound of the effects and the ambience is held, or of the buses the
    game chooses, so a menu plays its sounds on `Bus::Ui` (M18.2, ADR-0142;
    `audio.md`, "Pausing with the game").
  - The others are the game's to give a meaning to. A system added
    without a state runs in every state.
- **What enter and exit systems ask for**, be it a state, a mode, a save or a
  load, comes before the next tick (M18.3, the user's choice on January 1,
  2027, ADR-0143). At each of the three places above, `States::settle` makes
  one change at a time:
  - the levels that `Groups` was asked to load into groups, and the groups that
    it was asked to unload, all of them in the order asked (M18.4, ADR-0144); or
    else the save or the load asked for, on the world as it is then; or else the
    transition queued; or else the change of the game's own mode ("Modes",
    below);
  - then the same again, for what the systems of that change asked for, until
    nothing is left;
  - 32 changes at most. Then it logs a warning and leaves the rest for the next
    place, since two systems that ask for each other's state would never end.

  So a state that its own enter system leaves, as the sandbox's `Boot` does
  for the main menu, gets no tick. A save that an enter system asks for is of
  the world as the change left it, with the arena that the system asked for
  along with it. One asked for as the game leaves for a level
  is refused, as the level is loading by then. A level that can't be loaded into
  its group is logged, the rest of what was asked is made, and `App::run` ends
  with `Error::Level`, as for the level of `Loading`.

  A play enters its mode right after the transition or the load that begins it,
  before any other change, so that a save asked for meanwhile has what the
  mode's systems spawn. A save or a load asked for between two frames, by a
  test or another program that calls `App::update` itself, waits for the next
  frame's first tick, or for its stages if it has none.
- **Determinism:** a transition queued in a tick is made right after it, and so
  is one that the systems of a transition queue. The simulation decides that
  tick, and the loading takes none, so a replay meets the same states at the
  same ticks with or without a window. One queued by a frame system is made at a
  frame boundary, which the simulation does not decide.

### Modes

`GameState` is a fixed enum that a game can't extend, as each of its states
means something to the engine. A game with a campaign map and battles, or a
world map and interiors, needs states of its own. Its **modes** are a second
state machine, over the game's own enum, which runs inside `InGame`. So the
engine's states keep their meaning: the map and the battle are both `InGame` to
it. Built in M18.3 (ADR-0143), from `docs/space-fleet-games.md`, G4:

```rust
nadir::scene::reflect_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Scene { Map, Battle }
}
impl Mode for Scene {}

App::new(config)
    .add_mode(Scene::Map)               // the mode that each play starts in
    .add_fixed_system_in_mode(Scene::Battle, FixedStage::Gameplay, "aim", aim)
    .add_frame_system_in_mode(Scene::Map, FrameStage::Ui, "draw_map", draw_map)
    .on_enter_mode(Scene::Battle, "spawn_ships", spawn_ships)
    .on_exit_mode(Scene::Battle, "clear_wrecks", clear_wrecks)
```

- **The types** (`crates/scene/src/mode.rs`):
  - `Mode` is the trait of the enum. It needs `ReflectEnum`, which
    `reflect_enum!` implements and whose `ALL` has every variant, and `Copy`,
    `Eq`, `Debug`, `Send` and `Sync`.
  - `Modes<M>` is the resource that holds the mode and the change queued:
    `new(first)`, `mode()`, `is(mode)`, `queued()`, `in_play()`,
    `is_restored()`, `set(next)` and `mark_restored()`.
  - `ModeSystems<M>` holds the enter and exit systems: `new(first)`,
    `on_enter`, `on_exit`, `apply`, `apply_with`, `end` and `describe`. Each
    system is a `fn(&World, &ModeChange<M>)`, with
    `ModeChange { from, to, restored }`.
- **A play** is the time that the game spends in `InGame` and `Paused`
  (`StateKind::in_play`), from when it comes there until it leaves for a menu or
  a loading. The game is in a mode only while a play is on.
  - A pause is a part of the play: no mode is left or entered for it.
  - A play starts in the first mode, the one that `App::add_mode` was given,
    unless the game asks for another. While no play is on, `Modes::set` chooses
    the next one's at once. In a tick that asks for a level, it chooses the mode
    of that level's play.
  - A mode asked for along with a level is for that level's play alone. It is
    forgotten if the game leaves the loading, for another level or for its main
    menu. So is a change that is still queued as the game goes to its main menu
    or loads a save.
  - Where an enter system of the state asks to leave it at once, no play starts,
    and no tick runs there. A mode that the game had chosen for the play goes
    with it to the level that it leaves for.
- **A change**, `Modes::set` in a play, is queued, and a later one takes its
  place. `ModeSystems::apply(&mut World)`, called between ticks after
  `StateSystems::apply`, takes at most one step, and none while a transition is
  queued that leaves the play, so that a level and its mode stay together
  wherever a system asks for both:
  - if no play is on and the state has one, a play starts: the enter systems of
    its mode run, `from` being `None`, then their commands apply;
  - else it makes the change queued, and drops one to the mode that the game is
    in. The exit systems of the mode left run, in the order added, while the
    game is still in it, then their commands apply. The game goes to the new
    mode, whose enter systems run, then their commands apply. The change is
    logged.
  - `ModeSystems::end` ends a play: the exit systems of its mode run, `to` being
    `None`. Its caller runs it before the exit systems of the state. It gives
    back the mode that the game asked for and has not come to, in which the
    facade has the next play start where the game leaves for a level.
- **Run conditions** ask for the mode that the game is in, not the one queued.
  `Modes::tick_condition(mode)` holds in `InGame` alone, so a pause stops the
  mode's tick systems. `Modes::frame_condition(mode)` holds in `Paused` too, so
  that what the mode draws stays behind a pause menu. A condition is a plain
  function, `fn(&World) -> bool`, which can't hold a mode. So there is one for
  each place in the enum, and an enum has at most `MAX_MODES`, 32.
- **In the facade** (`crates/engine/src/modes.rs`), a game has one enum of
  modes. `App::update` changes the mode wherever it makes a transition, after
  it:
  - As a play starts, the enter systems of the state run first, then a load that
    waited for its level is restored, then the enter systems of the mode run. As
    it ends, the mode's exit systems run first, then the state's.
  - It makes every change that is due there, so that no tick runs between two:
    also one that another mode's enter systems ask for, and the one that a save
    kept.
  - Before the systems of a change run, the fast-forward that runs ends, and the
    sound that it held goes on. A fast-forward that waits to begin goes on
    waiting, so a tick can ask for a mode and for a fast-forward that runs in it.
  - `App::add_fixed_system_in_mode_with` and `App::add_frame_system_in_mode_with`
    take a system's `Access`, and add what its condition reads.
  - The entities of a mode are the game's to spawn and despawn. It can keep them
    in a group of their own, which sleeps while another mode runs (`ecs.md`,
    "Groups", M18.4): the enter systems of a battle put the map to sleep and ask
    for the arena, and its exit systems wake the map and ask for the battle's
    group to be unloaded. They run too when the player leaves a battle for the
    main menu, so that the next new game finds its map awake: a `Loading`
    replaces the main group's level alone. If `ModeChange::restored` says that
    the play goes on from a save, the enter systems ask for nothing, as the save
    has both.
- **Saves** keep the mode and the change queued, as
  `{"mode": "Battle", "queued": null}` under the enum's name in `globals`.
  - A save asked for in the same tick as a level is of the level that the game
    leaves. So it keeps neither the new level nor the mode asked for with it.
    One asked for along with the main menu keeps the change queued.
  - A load of a save with a level ends the play as the game leaves for that
    level. If the save then doesn't fit, the level's play starts in the first
    mode.
  - A save with no level is restored where the game is. That ends the play only
    once the save is sure to fit (`check_restore`), so a load that fails leaves
    the player in the mode they were in. The exit systems of the mode then run
    in the world that they know, before the save replaces it.
  - The enter systems of the save's play are told that it goes on from a save
    (`ModeChange::restored`), so that they don't spawn what the save has.
  - A save from before the game had modes loads into the first, whatever mode
    was chosen before. One whose mode is not in the enum any more, as after a
    rename, doesn't load.
- **Determinism:** a change queued in a tick is made right after that tick, and
  so is whatever its enter and exit systems ask for. So a replay meets each mode,
  each state and the world of each save at the same tick, whatever its frames
  (`crates/engine/tests/modes.rs`). Two things escape this: what a frame system
  asks for, which is made at the end of its frame, and what follows the 32nd
  change in a row, which waits for the next place.

## Tests

- **Reflection:**
  - the macro generates correct field lists
  - Value round-trip for every built-in type
  - unknown-field warnings
- **Prefabs:**
  - inheritance and override order
  - a cycle is a clear error
  - the work budget (`crates/scene/tests/prefabs.rs`, M11.10): each
    prefab's exact count; a level's and a save's entities share the
    budget, which takes its own value and refuses the entity one byte past
    it, spawning none; the budget is checked before an override that does
    not fit is read; and the default refuses the 21st entity of a prefab of
    100,000 integers
- **Data files** (`crates/scene/tests/data_files.rs`, M17.6): a table's rows,
  with a field of each type that a schema has, and defaults where one is
  missing; a file that is not a table; the file, row and field of an error;
  the warnings, in a context of the game's own; and a file that is not KBJ,
  or not of its extension.
- **Saves** (`crates/scene/tests/saves.rs`, M9.4):
  - write/read round-trip
  - a corrupted main file falls back to `.bak`
  - migrations from stored fixtures
  - fuzz the reader (`cargo xtask fuzz-smoke --target ksav`)
  - the facade's (`crates/engine/src/saves/tests.rs` and
    `disk/tests.rs`): saves and loads through the level; and, with a write
    held back as a busy disk holds it, that the game goes on, when its event
    comes, a later save of the slot, a load of it from memory, the 16 slots,
    a write that fails or panics, two runs that take turns, and that the thread
    ends only once every write is made; and a later save of a slot whose first
    is written, with the thread and without. No test runs `App::run`, which opens a
    window, or cuts the power: on Linux, a game with a window and `strace` (a
    tool that lists a program's system calls) showed the wait, the turns and
    the folder's flush;
  - there too, a save and a load that enter and exit systems ask for, at five
    pacings of the frames; as a level comes into play, new or from a save; as
    the game leaves for a level; and one asked for between two frames
  - groups (`crates/engine/src/saves/tests/in_groups.rs`, M18.4): a save made in a
    battle loads into it, and one made on the map out of it; saves of no main
    level; what a save without groups does; and each way in which one doesn't
    fit, with what is left then
- **Levels in groups** (`crates/engine/src/level/tests/in_groups.rs`, M18.4): what
  a group's level adds, replaces and leaves alone; each way to fail, and that
  the other groups' levels are as they were then; what `unload_group` takes; the
  order in which what a tick asks for is made; what is drawn, and the clear color;
  and that a steady frame of two levels allocates nothing
- **States:** enter/exit ordering; no transition mid-tick. The facade's
  (`crates/engine/src/states.rs`): transitions that enter and exit systems ask
  for, at five pacings; a state left at once, which gets no tick and no frame;
  and the loading, whose screen shows first.
- **Modes** (`crates/scene/tests/modes.rs`, M18.3):
  - exit and enter systems in the order they were added, their commands applied
    between, and no change mid-tick;
  - where a play starts and ends among the states, the mode that it starts in,
    and what becomes of a mode asked for along with a level, or as a play ends;
  - each of 32 modes has conditions of its own, and a 33rd is refused; a pause
    stops a mode's ticks and not its frames;
  - a save keeps the mode and the change queued, and one whose mode doesn't read
    changes nothing;
  - the facade's (`crates/engine/src/modes/tests.rs`): changes among the ticks
    of a frame; the modes, states, saves and loads that the systems of a mode
    ask for, at five pacings, and their order; systems that ask for each other,
    in four kinds of circle; the first mode of each play, and the one asked for
    with a level; saves made as the game leaves for a level or for its main
    menu; loads through a level, in place, from the main menu, of a save that
    doesn't fit, and of one from before the game had modes; exit systems that
    change the world that a save replaces; and the panics. What a change does to
    a fast-forward and to the sound is tested beside those;
  - a replay of 1,200 ticks (`crates/engine/tests/modes.rs`): a campaign whose
    enter systems ask for modes, pauses, saves and loads, with a level and four
    loads, meets the same states, modes and world hashes at the same ticks, at
    three pacings under both schedules, and in fast-forwards on three budgets
