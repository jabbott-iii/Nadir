# Class diagrams: data and hierarchy structures

These diagrams show the engine's main types: what each one owns, what it
refers to, and which traits it implements. They are drawn from the code at
commit 0cba65f (version 0.2). A small overview of how the crates' types
connect comes first, then one or more diagrams per subsystem. Each class
shows only a few of its fields and methods: the ones the design rests on.

## Legend

- `A <|.. B`, a dashed line with a hollow triangle: B implements the trait A.
- `A <|-- B`, a solid line with a hollow triangle: the trait B requires the
  trait A (a supertrait).
- `A *-- B`, a filled diamond: A owns B, as a field, a `Vec`, an `Option`,
  a `Box` or an enum variant's value.
- `A o-- B`, a hollow diamond: A holds B without being its only owner, such
  as a resource in the `World`, an `Arc` or a borrow.
- `A --> B`, a solid arrow: A refers to B by a handle or an id.
- `A ..> B`, a dashed arrow: A uses B in a method, or makes or returns one.
- `+` is public. `-` is private or crate-private.
- `<<trait>>`, `<<unsafe trait>>`, `<<enumeration>>`, `<<alias>>` (a type
  alias) and `<<function>>` (a free function) mark what is not a plain
  struct.
- A name such as `ecs::World` is a type from another crate, shown for
  context. `nadir::` is the engine facade, the `nadir_engine` package.
- Generic parameters show in angle brackets. References, lifetimes and the
  error type of a `Result` are left out.

Nothing here is planned work: the diagrams show only what is built. The
Metal backend, audio's output on macOS, and gamepads on macOS are not
built yet (see `docs/roadmap.md`), so they do not appear; audio's mixer
is (M6.2), its output on Linux and Windows (M6.3, M6.4), its
assets (M6.7), and the game's sound (M6.8); bitmap text in the world is
(M7.2), the UI pass (M7.3), the debug UI (M7.4), which the facade's `dev`
shows (M7.6), its stats overlay and profiler (M7.7), and the inspector,
console and other debug tools (M7.10 to M7.12); saves are (M9.4),
pathfinding (M9.5), and gamepads on Linux and Windows (M8.1, M8.2,
M8.4), whose types are in the input crate's docs rather than here.
The members only the `dev` feature compiles, the facade's hot reload's
(roadmap M5.17), are marked `dev`. One member that exists in the code for
planned work, `ShaderSource::msl`, carries a note.

## Overview: types across crates

The core's generational index is the identity of entities, asset handles
and GPU resources. The `App` owns the ECS `World`, and the other crates'
state lives in the `World` as resources. `Graphics` is the facade's private
pair of renderer and device, which the main loop and `Offscreen` own beside
the `App`.

```mermaid
classDiagram
    direction LR
    class GenIndex["core::GenIndex"]
    class GenArena["core::GenArena"]
    class Handle["core::Handle"]
    class World["ecs::World"]
    class Entity["ecs::Entity"]
    class Component["ecs::Component"] {
        <<trait>>
    }
    class AssetServer["assets::AssetServer"]
    class Asset["assets::Asset"] {
        <<trait>>
    }
    class Source["assets::Source"] {
        <<trait>>
    }
    class Device["gfx::Device"]
    class TextureId["gfx::TextureId"]
    class Renderer["render::Renderer"]
    class RenderFrame["render::RenderFrame"]
    class Texture["render::Texture"]
    class Atlas["render::Atlas"]
    class TypeRegistry["scene::TypeRegistry"]
    class PrefabLibrary["scene::PrefabLibrary"]
    class StateMachine["scene::StateMachine"]
    class Level["scene::Level"]
    class PrefabAsset["scene::PrefabAsset"]
    class CollisionWorld["collision::CollisionWorld"]
    class App["nadir::App"]
    class Graphics["nadir::Graphics"]
    class Collisions["nadir::Collisions"]
    class Sprite["nadir::Sprite"]
    Handle *-- GenIndex : wraps
    Entity *-- GenIndex : wraps
    TextureId *-- GenIndex : wraps
    GenArena ..> GenIndex : hands out
    World *-- GenArena : entities
    App *-- World
    Graphics *-- Renderer
    Graphics *-- Device
    Renderer ..> Device : draws with
    Renderer ..> RenderFrame : draws
    World o-- AssetServer : resource
    World o-- RenderFrame : resource
    World o-- TypeRegistry : resource
    World o-- PrefabLibrary : resource
    World o-- StateMachine : resource
    World o-- Collisions : resource
    Collisions *-- CollisionWorld
    AssetServer o-- Source : Arc
    AssetServer ..> Handle : load returns
    Asset <|.. Texture
    Asset <|.. Atlas
    Asset <|.. Font
    Asset <|.. Level
    Asset <|.. PrefabAsset
    Texture *-- TextureId
    Component <|.. Sprite
    Sprite --> Texture : Handle
    TypeRegistry ..> World : registers storages
```

## core: generational handles

A `GenArena` stores values in reusable slots and hands out a `GenIndex` for
each. A `Handle` is a `GenIndex` tagged with the type it points at. It is
`Copy` and owns nothing.

```mermaid
classDiagram
    direction TB
    class GenIndex {
        -index u32
        -generation NonZeroU32
        +new(index, generation) GenIndex
        +index() u32
        +generation() NonZeroU32
    }
    class GenArena~T~ {
        -slots Vec~Slot~T~~
        -free_head Option~u32~
        -len usize
        +new() GenArena~T~
        +insert(value) GenIndex
        +remove(index) Option~T~
        +get(index) Option~T~
        +get_mut(index) Option~T~
        +contains(index) bool
        +iter() Iterator
    }
    class Slot~T~ {
        -generation NonZeroU32
        -value Option~T~
        -next_free Option~u32~
    }
    class Handle~T~ {
        -id GenIndex
        -marker PhantomData
        +new(id) Handle~T~
        +id() GenIndex
    }
    GenArena "1" *-- "0..*" Slot : slots
    GenArena ..> GenIndex : insert returns
    Handle "1" *-- "1" GenIndex : id
    note for GenArena "A removed index never resolves again. A slot whose generation runs out is retired."
```

## core: math and color

The math types are plain `Copy` values. World space is +X right and +Y
down.

```mermaid
classDiagram
    direction LR
    class Vec2 {
        +x f32
        +y f32
        +ZERO Vec2
        +new(x, y) Vec2
        +dot(rhs) f32
        +length() f32
        +normalize_or_zero() Vec2
        +rotate(angle) Vec2
        +lerp(rhs, t) Vec2
        +as_ivec2() IVec2
    }
    class IVec2 {
        +x i32
        +y i32
    }
    class UVec2 {
        +x u32
        +y u32
    }
    class Rect {
        +min Vec2
        +max Vec2
        +from_min_size(min, size) Rect
        +from_center_size(center, size) Rect
        +contains(point) bool
        +intersects(other) bool
        +intersection(other) Option~Rect~
        +union(other) Rect
    }
    class IRect {
        +min IVec2
        +max IVec2
        +as_rect() Rect
    }
    class Affine2 {
        +x_axis Vec2
        +y_axis Vec2
        +translation Vec2
        +IDENTITY Affine2
        +from_scale_angle_translation(scale, angle, translation) Affine2
        +transform_point(point) Vec2
        +inverse() Option~Affine2~
    }
    class Mat3 {
        +cols f32[3][3]
        +IDENTITY Mat3
        +transform_point(point) Vec2
        +inverse() Option~Mat3~
    }
    class Color {
        +r u8
        +g u8
        +b u8
        +a u8
        +rgba(r, g, b, a) Color
        +from_hex(hex) Result~Color~
        +to_linear() LinearColor
    }
    class LinearColor {
        +r f32
        +g f32
        +b f32
        +a f32
        +to_srgb() Color
        +to_array() f32[4]
    }
    Rect "1" *-- "2" Vec2 : min, max
    IRect "1" *-- "2" IVec2 : min, max
    Affine2 "1" *-- "3" Vec2 : axes, translation
    Mat3 ..> Affine2 : From
    IRect ..> Rect : as_rect
    Color ..> LinearColor : to_linear
    LinearColor ..> Color : to_srgb
```

## core: time and the error enum pattern

`FixedClock` turns frame lengths into ticks of one fixed length, at the
rate it is made with: 60 Hz in the facade (`TICK_HZ`). It does not read the
time itself: the caller passes each frame's length, and may pass a speed
beside it and cap the ticks due, as the facade does for `SimSpeed` (M18.1).
`step` gives the next tick at once, before its time, as the facade's
fast-forward asks (M18.2).
`CoreError` shows
the pattern every crate follows: one error enum that implements `Display`
and `std::error::Error`.

```mermaid
classDiagram
    direction LR
    class FixedClock {
        -tick_hz u32
        -max_frame Duration
        -accumulator u64
        -next_index u64
        +new(tick_hz, max_frame) FixedClock
        +begin_frame(elapsed) Frame
        +begin_frame_at(elapsed, speed) Frame
        +cap_ticks(most) u64
        +consume_tick() Option~Tick~
        +step() Tick
        +alpha() f32
        +tick_dt() f32
        +ticks() u64
    }
    class Tick {
        +index u64
        +dt f32
    }
    class Frame {
        +dt f32
        +alpha f32
    }
    class Stopwatch {
        -start Instant
        -lap Instant
        +start() Stopwatch
        +elapsed() Duration
        +lap() Duration
    }
    class CoreError {
        <<enumeration>>
        InvalidHexColor
        MissingOptionValue
        InvalidOptionValue
        UnexpectedArgument
    }
    class Display["std::fmt::Display"] {
        <<trait>>
    }
    class StdError["std::error::Error"] {
        <<trait>>
    }
    FixedClock ..> Frame : begin_frame
    FixedClock ..> Tick : consume_tick, step
    Display <|.. CoreError
    StdError <|.. CoreError
```

## ecs: the world and its storage

The `World` keeps the live entities in a `GenArena`, one sparse set per
registered component type, and resources by type. Each storage and resource
sits in a `Lock`, an `RwLock` that is never waited for, so systems that take
the `World` by shared reference can borrow several at once, and threads can
share the `World`. A clashing borrow panics with the system's name. Only the
`GenArena`'s lock is waited for, as no borrow of it outlives a call. Events
are resources too, which the schedule clears.

```mermaid
classDiagram
    direction TB
    class World {
        -entities Lock~GenArena~
        -spawning AtomicBool
        -storages FastHashMap
        -resources FastHashMap
        -queues Vec~Lock~Queue~~
        -events Vec~EventClears~
        -ticked bool
        +new() World
        +register~T~()
        +read~T~() Read~T~
        +write~T~() Write~T~
        +insert_resource~R~(resource)
        +resource~R~() Res~R~
        +resource_mut~R~() ResMut~R~
        +add_event~T~()
        +spawn() EntityMut
        +despawn(entity) bool
        +is_alive(entity) bool
        +commands() Commands
        +apply_commands()
    }
    class Entity {
        -0 GenIndex
        +index() u32
        +generation() NonZeroU32
    }
    class Component {
        <<trait>>
    }
    class ErasedStorage {
        <<trait>>
        -remove(entity)
        -apply_insert(inserts, entities)
    }
    class Storage~T~ {
        -set Lock~SparseSet~T~~
    }
    class SparseSet~T~ {
        -sparse Vec~u32~
        -dense Vec~Entity~
        -data Vec~T~
        +new() SparseSet~T~
        +insert(entity, value) Option~T~
        +remove(entity) Option~T~
        +get(entity) Option~T~
        +get_mut(entity) Option~T~
        +contains(entity) bool
        +iter() Iterator
        +entities() Entity[]
    }
    class GenArena["core::GenArena"]
    class Events~T~ {
        -tick Vec~T~
        -frame Vec~T~
        +send(event)
        +tick_events() T[]
        +frame_events() T[]
    }
    class EventClears {
        -type_id TypeId
        -tick fn
        -frame fn
    }
    World "1" *-- "1" GenArena : entities
    World "1" *-- "0..*" Storage : one per component type
    ErasedStorage <|.. Storage
    Storage "1" *-- "1" SparseSet : set
    Storage ..> Component : T is a
    SparseSet "1" o-- "0..*" Entity : dense
    World "1" o-- "0..*" Events : as resources
    World "1" *-- "0..*" EventClears : one per event type
    EventClears ..> Events : clears
```

## ecs: commands, borrows and joins

Systems change the world's structure through `Commands`, which queue an
`Op` for each insert, remove and despawn in a `Queue`, where an insert's
value waits too, with the others of its type. The world has a `Queue` of its
own, and one for each system that the parallel schedule runs. `spawn`
reserves the entity at once, alive before any command runs.
`apply_commands` runs the queues, in the systems' order, at the end of each
tick and frame. `read` and `write` return borrows of a whole sparse
set. The free function `join2` makes a `Join2`, which walks the smaller of
two sets and looks each entity up in the other. `for_each_mut_with` walks a mutable
first set, whatever its size, and looks each entity up in the second.

```mermaid
classDiagram
    direction LR
    class World
    class Commands {
        -world World
        -queue Lock~Queue~
        +spawn() EntityCommands
        +entity(entity) EntityCommands
        +insert(entity, value)
        +remove~T~(entity)
        +despawn(entity)
    }
    class EntityCommands {
        -commands Commands
        -entity Entity
        +with(value) EntityCommands
        +without~T~() EntityCommands
        +id() Entity
    }
    class EntityMut {
        -world World
        -entity Entity
        +with(value) EntityMut
        +id() Entity
    }
    class Queue {
        -ops Vec~Op~
        -inserts FastHashMap
    }
    class Op {
        <<enumeration>>
        Insert
        Remove
        Despawn
    }
    class Read~T~ {
        <<alias>>
        Res of SparseSet~T~
    }
    class Write~T~ {
        <<alias>>
        ResMut of SparseSet~T~
    }
    class Res~R~ {
        -0 RwLockReadGuard~R~
    }
    class ResMut~R~ {
        -0 RwLockWriteGuard~R~
    }
    class SparseSet~T~
    class Join2 {
        -a SparseSet~A~
        -b SparseSet~B~
        -a_drives bool
        -next usize
        +next() Option
    }
    class Iterator["std::iter::Iterator"] {
        <<trait>>
    }
    World ..> Commands : commands
    World ..> EntityMut : spawn
    Commands ..> EntityCommands : spawn, entity
    Commands ..> Queue : queues in
    EntityCommands "1" *-- "1" Commands
    World "1" *-- "1..*" Queue : apply_commands runs
    Queue "1" *-- "0..*" Op
    World ..> Read : read
    World ..> Write : write
    World ..> Res : resource
    World ..> ResMut : resource_mut
    Read ..> SparseSet : borrows
    Write ..> SparseSet : borrows mutably
    Iterator <|.. Join2
    Join2 "1" o-- "2" SparseSet : walks
```

## ecs: the schedule and systems

A system is a plain function with a name. The schedule runs the fixed
stages once per tick and the frame stages once per frame, in the order of
the stage enums. `set_workers` gives it a `Crew` for the tick and one for the
frame, which run the systems of a stage at the same time when their `Access`
allows it. A `Crew` keeps a `Plan`, the systems in waves that don't conflict,
and lends the `World` to a `Team` of threads, which take the systems of each
`Wave` from a list.

```mermaid
classDiagram
    direction TB
    class Schedule {
        -fixed Vec~Entry~ per FixedStage
        -frame Vec~Entry~ per FrameStage
        -parallel Option~Parallel~
        +new() Schedule
        +set_workers(workers) Schedule
        +add_fixed(stage, name, run) Schedule
        +add_fixed_if(stage, name, run, condition) Schedule
        +add_frame(stage, name, run) Schedule
        +add_frame_if(stage, name, run, condition) Schedule
        +add_fixed_with(stage, name, run, access) Schedule
        +add_fixed_if_with(stage, name, run, condition, access) Schedule
        +add_frame_with(stage, name, run, access) Schedule
        +add_frame_if_with(stage, name, run, condition, access) Schedule
        +run_fixed(world, tick)
        +run_frame(world, frame)
        +describe() Iterator~SystemInfo~
    }
    class Entry~C~ {
        -name str
        -run fn
        -condition Option~RunCondition~
        -access Option~Arc~Access~~
    }
    class Access {
        -uses Vec~Use~
        -spawns bool
        +new() Access
        +reads~T~() Access
        +writes~T~() Access
        +reads_resource~R~() Access
        +writes_resource~R~() Access
        +reads_events~T~() Access
        +sends_events~T~() Access
        +spawns() Access
    }
    class Parallel {
        -fixed Mutex~Crew~Tick~~
        -frame Mutex~Crew~Frame~~
    }
    class Crew~C~ {
        -workers Background
        -spare Arc~World~
        -plan Option~Arc~Plan~C~~~
        -team Arc~Team~C~~
        -work Arc~Fn~
    }
    class Plan~C~ {
        -systems Vec~Planned~C~~
        -waves Vec~Range~
    }
    class Team~C~ {
        -wave Mutex~Wave~C~~
        -ended Condvar
    }
    class Wave~C~ {
        -shared Option~Shared~C~~
        -left Range
        -running usize
        -panic Option
    }
    class Background["core::jobs::Background"] {
        +spawn(name, function) BackgroundJob
        +invite(work, most) usize
    }
    class FixedStage {
        <<enumeration>>
        Input
        Gameplay
        Movement
        PostMovement
        Cleanup
    }
    class FrameStage {
        <<enumeration>>
        Animate
        Camera
        Ui
        Extract
    }
    class Stage {
        <<enumeration>>
        Fixed
        Frame
    }
    class SystemInfo {
        +stage Stage
        +name str
        +conditional bool
        +access Option~Access~
    }
    class FixedSystem {
        <<alias>>
        fn of World and Tick
    }
    class FrameSystem {
        <<alias>>
        fn of World and Frame
    }
    class RunCondition {
        <<alias>>
        fn of World, returns bool
    }
    class SystemScope {
        -previous str
    }
    class GrantScope {
        -previous Option~Grant~
    }
    class World
    Schedule "1" *-- "0..*" Entry : fixed and frame lists
    Schedule ..> FixedStage : orders by
    Schedule ..> FrameStage : orders by
    Entry ..> FixedSystem : run, in a fixed stage
    Entry ..> FrameSystem : run, in a frame stage
    Entry ..> RunCondition : condition
    Schedule ..> SystemInfo : describe
    SystemInfo *-- Stage
    Stage *-- FixedStage : Fixed
    Stage *-- FrameStage : Frame
    Entry ..> SystemScope : names the running system
    Entry ..> GrantScope : holds it to its access
    Entry "1" o-- "0..1" Access
    Schedule ..> World : runs systems on
    Schedule "1" *-- "0..1" Parallel
    Parallel "1" *-- "2" Crew : tick and frame
    Crew "1" *-- "0..1" Plan : made when systems change
    Crew "1" *-- "1" Team
    Crew ..> Background : invites workers
    Team "1" *-- "1" Wave : the systems that run at once
    Plan "1" *-- "0..*" Entry
```

## assets: the server, its storage and its workers

The `AssetServer` keeps one typed `Assets` store per asset type behind a
private `Storage` trait. `load` hands back a handle at once, and a worker
thread reads and decodes the file. `finish_completed_loads` then finalizes
what the workers decoded. `load_now` does all of it on the caller. The pool
has from 1 to 4 threads, named `nadir-assets-N`: the number of cores minus
2.

```mermaid
classDiagram
    direction TB
    class AssetServer {
        -workers Workers
        -watch Option~Watch~
        -source Arc~Source~
        -on_failure OnFailure
        -limits Limits
        -finish_budget Duration
        -storages Storages
        +new(root, on_failure) AssetServer
        +with_source(source, on_failure) AssetServer
        +load~T~(path) Handle~T~
        +load_in~T~(path, scope) Handle~T~
        +load_now~T~(path, ctx) Result~Handle~T~~
        +load_now_in~T~(path, scope, ctx) Result~Handle~T~~
        +get~T~(handle) Option~T~
        +state~T~(handle) Option~LoadState~
        +assets~T~() Option~Assets~T~~
        +unload_scope(scope) usize
        +finish_completed_loads(ctx)
        +finish_all_loads(ctx)
        +reload(path) usize
        +reload_all() usize
        +start_watcher() Result
        +reload_changed() usize
        +error~T~(handle) Option~AssetError~
        +path~T~(handle) Option~str~
        +has_pending() bool
        +set_finish_budget(budget)
        +drain_swapped~T~() Iterator~Handle~T~~
    }
    class Watch {
        -shared Arc~Shared~
        -changed Mutex~Receiver~
        -thread Option~JoinHandle~
        -start(source) Result~Watch~
        -next_changed() Option~AssetPath~
    }
    class Shared["watch::Shared"] {
        -paths Mutex~FastHashMap~
        -stop Mutex~bool~
        -woken Condvar
        -stopping AtomicBool
        -watch(path)
        -before_read(path, source)
        -retain(keep)
    }
    class Workers {
        -jobs Option~Sender~Job~~
        -threads Vec~JoinHandle~
        -stop Arc~AtomicBool~
        -count() usize
        -new(count) Workers
        -run(job)
    }
    class Storages {
        -list Vec~Box~Storage~~
        -index FastHashMap
        -turn usize
    }
    class Storage {
        <<trait>>
        -finish(ctx, on_failure, budget)
        -wait()
        -unload(scope) usize
        -has_pending() bool
        -reload(path, reader) bool
        -holds(path) bool
        -paths(each)
    }
    class Assets~T~ {
        -arena GenArena~Entry~T~~
        -by_path FastHashMap
        -pending Vec~Handle~T~~
        -done Sender
        -decoded Mutex~Receiver~
        -in_flight usize
        -reloading Vec~Handle~T~~
        -swapped Vec~Handle~T~~
        +get(handle) Option~T~
        +state(handle) Option~LoadState~
        +error(handle) Option~AssetError~
        +path(handle) Option~str~
        +handle(path) Option~Handle~T~~
        +has_pending() bool
    }
    class Entry~T~ {
        -path String
        -scopes Scopes
        -slot Slot~T~
        -reads u64
        -landed u64
        -reloaded Option~Result~
    }
    class Slot~T~ {
        <<enumeration>>
        Decoding
        Pending
        Loaded
        Failed
        Finalizing
    }
    class LoadState {
        <<enumeration>>
        Loading
        Loaded
        Failed
    }
    class Scope {
        <<enumeration>>
        Global
        Level
        Transient
        Group
    }
    class OnFailure {
        <<enumeration>>
        Placeholder
        Nothing
    }
    class Handle["core::Handle"]
    AssetServer *-- Workers : worker pool
    AssetServer *-- Watch : once started
    Watch o-- Shared : Arc, with the thread
    AssetServer *-- Storages
    Storages "1" *-- "0..*" Storage : one per asset type
    Storage <|.. Assets
    Assets "1" *-- "0..*" Entry : arena
    Entry *-- Slot
    Entry ..> Scope : held in
    Assets ..> LoadState : state
    Assets ..> Handle : hands out
    AssetServer *-- OnFailure : on_failure
```

## assets: the Asset and Source traits

An asset type decodes its bytes off the main thread and finalizes the
result on it, for example by uploading a texture. A `Source` reads the
bytes: loose files, or the cook's pack `game.kpak`. In builds without the
`dev` feature, the facade reads the pack when there is one. If the pack is
there but does not open, the facade's private `Unopened` source fails every
read with the error that opening gave. `Source::modified` gives a file's
time of change to the asset server's watcher thread, `nadir-assets-watch`,
which asks it for each loaded path every 250 ms (M5.15), and which the
facade starts under `dev` (M5.17). Of these sources only `LooseSource`
overrides its default, `None`.

```mermaid
classDiagram
    direction LR
    class Asset {
        <<trait>>
        +type Decoded
        +EXTENSIONS str[]
        +decode(bytes, ctx) Result~Decoded~
        +finalize(decoded, ctx) Result~Self~
        +placeholder(ctx) Result~Self~
        +release(ctx) Result
    }
    class DecodeCtx {
        -path str
        -limits Limits
        +new(path, limits) DecodeCtx
        +path() str
        +limits() Limits
    }
    class FinalizeCtx {
        -resources Option~dyn Any~[4]
        +CAPACITY usize
        +new() FinalizeCtx
        +with(resource) FinalizeCtx
        +get_mut~R~() Result~R~
    }
    class Source {
        <<trait>>
        +read(path) Result~Vec~u8~~
        +modified(path) Option~SystemTime~
    }
    class LooseSource {
        -root PathBuf
        +new(root) LooseSource
        +root() Path
    }
    class PackSource {
        -path PathBuf
        -file Mutex~File~
        -toc Toc
        +FILE_NAME str
        +open(path) Result~PackSource~
        +path() Path
        +len() usize
    }
    class Unopened["nadir::pack::Unopened"] {
        -0 AssetError
    }
    class AssetPath {
        -0 String
        +new(path) Result~AssetPath~
        +as_str() str
        +extension() Option~str~
    }
    class Texture["render::Texture"]
    class Atlas["render::Atlas"]
    class Font["render::Font"]
    class Level["scene::Level"]
    class PrefabAsset["scene::PrefabAsset"]
    class DataFile["scene::DataFile"]
    class Sound["audio::Sound"]
    class Music["audio::Music"]
    Asset <|.. Texture : qoi
    Asset <|.. Atlas : kbj
    Asset <|.. Font : font.kbj
    Asset <|.. Level : klvl
    Asset <|.. PrefabAsset : kbj
    Asset <|.. DataFile : kbj
    Asset <|.. Sound : kpcm, qoa
    Asset <|.. Music : qoa
    Asset ..> DecodeCtx : decode
    Asset ..> FinalizeCtx : finalize
    Source <|.. LooseSource
    Source <|.. PackSource
    Source <|.. Unopened
    Source ..> AssetPath : reads by
    note for Source "modified: the times of change the watcher compares, M5.15."
```

## scene: reflection

`Reflect` reads and writes a value as JSON-like `Value`s, field by field.
`FromValue` builds a new value from one. The `reflect_struct!`,
`reflect_enum!` and `reflect_newtype!` macros implement both for a type,
and `reflect_enum!` implements `ReflectEnum` too, which lists an enum's
variants.
The scene crate implements both itself for the integers, `f32`, `f64`,
`bool`, `String`, `Vec2`, `IVec2`, `Color`, `Rect`, `Option`, `Vec` and
`Handle`.

```mermaid
classDiagram
    direction TB
    class Reflect {
        <<trait>>
        +type_name() str
        +kind() ReflectKind
        +fields() FieldInfo[]
        +variants() str[]
        +field(index) Option~Reflect~
        +field_mut(index) Option~Reflect~
        +to_value(cx) Value
        +apply_value(value, cx) Result
    }
    class FromValue {
        <<trait>>
        +TYPE_NAME str
        +from_value(value, cx) Result~Self~
    }
    class ReflectEnum {
        <<trait>>
        +ALL [Self]
    }
    class ReflectKind {
        <<enumeration>>
        Struct
        Enum
        Primitive
        List
        Option
        Handle
    }
    class FieldInfo {
        +name str
        +type_name str
        +doc str
    }
    class ReflectContext {
        -source str
        -path Vec~Segment~
        -warnings Vec~ReflectWarning~
        +new(source) ReflectContext
        +with_assets(server) ReflectContext
        +loading(server, scope) ReflectContext
        +with_resource(resource) ReflectContext
        +warnings() ReflectWarning[]
        +error(kind) ReflectError
    }
    class ReflectError {
        +source String
        +path String
        +kind ReflectErrorKind
    }
    class ReflectWarning {
        +source String
        +type_name str
        +field String
        +path String
    }
    class Value["codec::json::Value"] {
        <<enumeration>>
        Null
        Bool
        Int
        Float
        String
        Array
        Object
    }
    class AssetServer["assets::AssetServer"]
    Reflect <|-- FromValue
    FromValue <|-- ReflectEnum
    Reflect ..> ReflectKind : kind
    Reflect ..> FieldInfo : fields
    Reflect ..> Value : to_value, apply_value
    Reflect ..> ReflectContext : cx
    ReflectContext "1" *-- "0..*" ReflectWarning
    ReflectContext ..> ReflectError : error
    ReflectContext o-- AssetServer : optional, for handles
```

## scene: the type registry

The `TypeRegistry` keeps, for each component type, a `Registration`: the
functions that build the component from a `Value`, insert it through
`Commands`, and inspect it in a `World`, and whether saves keep it. For
each resource type saves keep, it keeps a `ResourceRegistration` (M9.4).

```mermaid
classDiagram
    direction TB
    class TypeRegistry {
        -registrations Vec~Registration~
        -by_name FastHashMap
        -resources Vec~ResourceRegistration~
        +new() TypeRegistry
        +register_component~T~()
        +register_saved_component~T~()
        +register_saved_resource~T~()
        +get(name) Option~Registration~
        +iter() Iterator
        +resource(name) Option~ResourceRegistration~
        +resources() Iterator
        +register_components(world)
        +hash_world(world, cx) u64
    }
    class Registration {
        -name str
        -type_id TypeId
        -construct fn
        -insert fn
        -inspect fn
        -saved bool
        +name() str
        +type_id() TypeId
        +is_saved() bool
        +from_value(value, cx) Result~Box~Reflect~~
        +insert(commands, entity, value, cx) Result
        +insert_layers(commands, entity, layers, cx) Result
        +inspect(world, entity, f) bool
        +inspect_mut(world, entity, f) bool
        +remove(commands, entity)
        +each(world, f)
    }
    class ResourceRegistration {
        -name str
        -type_id TypeId
        +name() str
        +type_id() TypeId
    }
    class Layer {
        +source str
        +at String
        +value Value
    }
    class FromValue {
        <<trait>>
    }
    class Value["codec::json::Value"]
    class World["ecs::World"]
    class Commands["ecs::Commands"]
    TypeRegistry "1" *-- "0..*" Registration : one per component type
    TypeRegistry "1" *-- "0..*" ResourceRegistration : one per saved resource type
    TypeRegistry ..> FromValue : register_component, T is a
    Registration ..> Commands : inserts with
    Registration ..> World : registers, inspects
    Registration ..> Layer : insert_layers
    Layer o-- Value : borrows
```

## scene: prefabs and levels

A prefab file names components and their values, and may extend another
prefab. The `PrefabLibrary` loads a prefab with its whole `extends` chain
(at most `MAX_EXTENDS`, 16) and spawns it through `Commands`. A level file,
from the cook's LDtk step, lists tilesets, tile layers, a collision grid and
entities, each an instance of a prefab.

```mermaid
classDiagram
    direction TB
    class PrefabLibrary {
        -prefabs BTreeMap
        +new() PrefabLibrary
        +path(name) String
        +get(name) Option~Prefab~
        +iter() Iterator~Prefab~
        +insert(source, file)
        +remove(name) Option~Prefab~
        +load(server, registry, name, scope) Result
        +load_level(server, registry, level, scope) Result
        +load_save(server, registry, data, scope) Result
        +chain(name) Result~Vec~Prefab~~
        +check(name, registry) Result
        +spawn(name, overrides, registry, commands, cx) Result~Entity~
        +spawn_level(level, registry, commands, cx) Result~Vec~
    }
    class Prefab {
        -source String
        -file PrefabFile
        +name() str
        +source() str
        +extends() Option~str~
        +components() slice
    }
    class PrefabAsset {
        -file PrefabFile
        +file() PrefabFile
    }
    class PrefabFile["codec::prefab::PrefabFile"] {
        +name String
        +extends Option~String~
        +components Vec
    }
    class Level {
        -file LevelFile
        +file() LevelFile
    }
    class LevelFile["codec::level::LevelFile"] {
        +size u32[2]
        +background u8[3]
        +assets Vec~String~
        +tilesets Vec~TilesetEntry~
        +layers Vec~LayerEntry~
        +grid Option~GridEntry~
        +tall Vec~TallEntry~
        +entities Vec~EntityEntry~
        +camera Option~Bounds~
        +music Option~String~
        +ambience Option~String~
    }
    class TilesetEntry {
        +atlas String
        +sprite String
        +columns u16
        +rows u16
        +animations Vec~Animation~
    }
    class LayerEntry {
        +tileset u32
        +size u32[2]
        +cell u32
        +origin i32[2]
        +layer u8
        +depth u32
        +cells Vec~Option~Cell~~
    }
    class GridEntry {
        +size u32[2]
        +cell u32
        +origin i32[2]
        +layer String
        +solid Vec~bool~
    }
    class EntityEntry {
        +prefab String
        +position i32[2]
        +overrides Vec
    }
    class Asset["assets::Asset"] {
        <<trait>>
    }
    class TypeRegistry
    Asset <|.. PrefabAsset
    Asset <|.. Level
    PrefabLibrary "1" *-- "0..*" Prefab : by name
    Prefab *-- PrefabFile
    PrefabAsset *-- PrefabFile
    PrefabLibrary ..> PrefabAsset : load reads
    PrefabLibrary ..> TypeRegistry : check, spawn
    PrefabLibrary ..> LevelFile : load_level, spawn_level
    Level *-- LevelFile
    LevelFile "1" *-- "0..*" TilesetEntry
    LevelFile "1" *-- "0..*" LayerEntry
    LevelFile "1" *-- "0..1" GridEntry
    LevelFile "1" *-- "0..*" EntityEntry
    EntityEntry --> Prefab : by name
```

## scene: game states and modes

The `StateMachine` resource holds the game's state and the transition
queued; `StateSystems`, which the facade's `App` keeps beside its
`Schedule`, makes it between ticks, running the exit systems of the state
left, then the enter systems of the next. Run conditions and those systems
are by `StateKind`, the state without its level (ADR-0067).

A game's own modes, such as a campaign map and a battle, are a second state
machine, over the game's enum, which implements `Mode` (M18.3, ADR-0143).
The game is in a mode while it plays, in `InGame` and `Paused`. The `Modes`
resource holds the mode and the change queued, and a save keeps both.
`ModeSystems`, which the `App` keeps too, takes one step at a time, between
ticks: it starts a play in its mode, or makes the change queued, running the
exit systems of the mode left, then the enter systems of the next.

```mermaid
classDiagram
    direction TB
    class GameState {
        <<enumeration>>
        Boot
        Loading(LevelId)
        MainMenu
        InGame
        Paused
        +kind() StateKind
    }
    class StateKind {
        <<enumeration>>
        +ALL [StateKind; 5]
        +in_play() bool
        +condition() RunCondition
    }
    class LevelId {
        +new(name) LevelId
        +as_str() str
    }
    class StateMachine {
        -state GameState
        -queued Option~GameState~
        +new(first) StateMachine
        +state() GameState
        +is(kind) bool
        +queued() Option~GameState~
        +set(next)
    }
    class StateSystems {
        -enter Vec~Hook~ per StateKind
        -exit Vec~Hook~ per StateKind
        +on_enter(kind, name, system) StateSystems
        +on_exit(kind, name, system) StateSystems
        +apply(world) Option~Transition~
        +apply_with(world, before) Option~Transition~
        +describe() Iterator~StateSystemInfo~
    }
    class Transition {
        +from Option~GameState~
        +to GameState
    }
    class Mode {
        <<trait>>
    }
    class Modes~M~ {
        -mode M
        -queued Option~M~
        -play Play
        +new(first) Modes~M~
        +mode() M
        +is(mode) bool
        +queued() Option~M~
        +in_play() bool
        +is_restored() bool
        +set(next)
        +mark_restored()
        +tick_condition(mode) RunCondition
        +frame_condition(mode) RunCondition
    }
    class ModeSystems~M~ {
        -first M
        -enter Vec~Hook~
        -exit Vec~Hook~
        +new(first) ModeSystems~M~
        +on_enter(mode, name, system) ModeSystems~M~
        +on_exit(mode, name, system) ModeSystems~M~
        +apply(world) Option~ModeChange~
        +apply_with(world, before) Option~ModeChange~
        +end(world) Option~M~
        +describe() Iterator~ModeSystemInfo~
    }
    class ModeChange~M~ {
        +from Option~M~
        +to Option~M~
        +restored bool
    }
    StateMachine *-- GameState
    GameState *-- LevelId
    GameState ..> StateKind : kind
    StateSystems ..> StateMachine : apply takes the queued
    StateSystems ..> Transition : gives its systems
    Modes ..> Mode : M is one
    ModeSystems ..> Modes : apply takes the queued
    ModeSystems ..> StateMachine : asks whether the game plays
    ModeSystems ..> ModeChange : gives its systems
```

## scene: saves

`capture` turns the entities with a `SaveId` and the saved resources into
a `SaveData`, the codec's payload of a save file; `write_file` writes it
beside a backup, and `read_file` reads it back, from the backup when the
file is damaged; `restore` puts it into a world, and `check_restore` says
beforehand whether it fits, changing nothing (M18.3, ADR-0143). While they
run, the `ReflectContext` holds a `SaveIdMap`, so that an `Entity` is written
as its entity's id (M9.4, ADR-0068).

```mermaid
classDiagram
    direction TB
    class save["scene::save"] {
        <<module>>
        +capture(world, registry, cx) Result~SaveData~
        +restore(data, world, registry, library, cx) Result~Vec~Entity~~
        +check_restore(data, world, registry, library, cx) Result
        +write_file(path, data, game_version) Result
        +read_file(path, limits) Result~LoadedSave~
        +migrate(payload, version, migrations) Result
        +MIGRATIONS [Migration]
    }
    class SaveId {
        +0 u64
    }
    class SaveIds {
        -next u64
        +assign() SaveId
        +next_id() u64
    }
    class SaveIdMap {
        +of_world(world) Result~SaveIdMap~
        +insert(entity, id) Option~Entity~
        +id(entity) Option~u64~
        +entity(id) Option~Entity~
    }
    class SpawnedFrom {
        +0 String
    }
    class LoadedSave {
        +header ksav::Header
        +data SaveData
        +from_backup Option~SaveError~
    }
    class SaveData["codec::ksav::SaveData"] {
        +next_id u64
        +globals Vec~(String, Value)~
        +entities Vec~SavedEntity~
        +to_value() Value
    }
    class SavedEntity["codec::ksav::SavedEntity"] {
        +id u64
        +prefab Option~String~
        +components Vec~(String, Value)~
    }
    class ReflectContext {
        +with_save_ids(ids) ReflectContext
        +save_ids() Option~SaveIdMap~
    }
    save ..> SaveData : captures, restores
    save ..> LoadedSave : read_file
    save ..> SaveIdMap : gives the context
    ReflectContext o-- SaveIdMap
    SaveData "1" *-- "0..*" SavedEntity
    LoadedSave *-- SaveData
    SaveIds ..> SaveId : gives out
    SaveIdMap ..> SaveId : of the entities with one
```

## render: the renderer

The `Renderer` draws one `RenderFrame` with the textures, fonts and atlases
the asset server holds and the tile layers in `TileLayers`. It draws the
world at the
virtual resolution, then scales it up to the window by a whole number, the
`Upscale`, and draws the frame's UI on the window after it. While the game runs, it can rebuild one of its `Program`s
from new GLSL sources, keeping the one it had when they do not build or
do not declare the program's interface.

```mermaid
classDiagram
    direction LR
    class Renderer {
        -virtual_size UVec2
        -sprite PipelineId
        -tile_chunk PipelineId
        -blit PipelineId
        -text PipelineId
        -instances BufferId
        -world RenderTargetId
        -batcher SpriteBatcher~TextureId~
        -texts TextPass~TextureId~
        -ui UiPass~TextureId~
        -tiles TileCache
        +new(device, config) Result~Renderer~
        +render(device, assets, tiles, frame, output) Result~FrameStats~
        +reload_program(device, program, source) Result
        +upscale(size) Upscale
        +ui_space(scale, size) UiSpace
        +screen_to_world(camera, size, screen) Vec2
        +world_to_screen(camera, size, world) Vec2
    }
    class RenderConfig {
        +virtual_resolution UVec2
    }
    class Output {
        +target PassTarget
        +size UVec2
    }
    class FrameStats {
        +sprites u32
        +skipped u32
        +batches u32
        +tiles u32
        +chunks u32
        +texts u32
        +glyphs u32
        +skipped_texts u32
        +ui_sprites u32
        +ui_glyphs u32
        +ui_texts u32
        +ui_batches u32
    }
    class Upscale {
        +factor u32
        +rect IRect
    }
    class Program {
        <<enumeration>>
        Sprite
        TileChunk
        Blit
        Text
        +Program[] ALL$
        +name() str
        +vertex_file() str
        +fragment_file() str
    }
    class RenderFrame
    class TileLayers
    class Device["gfx::Device"]
    class AssetServer["assets::AssetServer"]
    Renderer ..> RenderConfig : new
    Renderer ..> Device : new, render, reload_program
    Renderer ..> AssetServer : render finds textures, fonts, atlases
    Renderer ..> TileLayers : render
    Renderer ..> RenderFrame : render
    Renderer ..> Output : render
    Renderer ..> FrameStats : render returns
    Renderer ..> Upscale : upscale
    Renderer ..> Program : reload_program
```

## render: batching and tile chunks

The `TextPass` lays out the frame's texts and finds their glyphs in their
atlases, as `GlyphQuad`s. The `SpriteBatcher` sorts the frame's sprites and
those glyphs and cuts them into batches, each a run with one texture and
one program (`Pipe`), drawn in one instanced draw. The sort key is a `u64`:
the layer, then the depth (the sprite's y, or a fixed depth); then sprites
before each text's glyphs, then the texture, then the submission order. The
`TileCache` keeps each tile layer's chunks in GPU buffers between frames.

```mermaid
classDiagram
    direction TB
    class Renderer
    class SpriteBatcher~K~ {
        -plan Plan~KPipe~
        -packed Vec~f32~
        +new() SpriteBatcher~K~
        +build(sprites, camera, texture)
        -build_with(sprites, glyphs, camera, texture)
        +instances() f32[]
        +stats() FrameStats
    }
    class TextPass~K~ {
        -placed Vec~PlacedGlyph~
        -quads Vec~GlyphQuad~
        -warned FastHashSet
        -missing FastHashSet
        -build(texts, library)
    }
    class GlyphQuad~K~ {
        -sprite SpriteDraw
        -text u32
        -texture K
        -placeholder bool
    }
    class Pipe {
        <<enumeration>>
        Sprite
        Text
    }
    class Plan~K~ {
        -keys Vec
        -order Vec~Drawn~
        -batches Vec~Batch~K~~
        -skipped u32
        -glyphs u32
    }
    class Batch~K~ {
        -texture K
        -start u32
        -count u32
    }
    class TileCache {
        -layers Vec~LayerCache~
        -packed Vec~f32~
    }
    class LayerCache {
        -handle Handle~TileLayer~
        -chunks UVec2
        -built Vec~Built~
    }
    class View {
        -origin Vec2
        -zoom f32
        -size Vec2
    }
    Renderer *-- SpriteBatcher : batcher
    Renderer *-- TextPass : texts
    Renderer *-- TileCache : tiles
    TextPass "1" *-- "0..*" GlyphQuad : quads
    SpriteBatcher ..> GlyphQuad : plans with the sprites
    SpriteBatcher ..> Pipe : a batch's program
    Renderer ..> View : per frame
    SpriteBatcher *-- Plan
    Plan "1" *-- "0..*" Batch : one instanced draw each
    TileCache "1" *-- "0..*" LayerCache : one per tile layer
```

## render: a frame's contents

Each frame, the facade's extract systems fill the `RenderFrame` resource
with sprite draws and tile layer draws, and a game's systems may push texts,
and sprites and texts into the UI (see "render: the UI").

```mermaid
classDiagram
    direction LR
    class RenderFrame {
        +camera Camera2D
        +clear Color
        +sprites Vec~SpriteDraw~
        +tile_layers Vec~TileLayerDraw~
        +texts TextList
        +ui UiList
        +time Duration
        +new() RenderFrame
        +clear()
    }
    class TextList {
        -text String
        -draws Vec
        +push(draw, text)
        +write(draw, args)
        +iter() Iterator
        +clear()
    }
    class Camera2D {
        +position Vec2
        +zoom f32
        +shake Vec2
    }
    class SpriteDraw {
        +texture Handle~Texture~
        +uv Rect
        +position Vec2
        +size Vec2
        +pivot Vec2
        +rotation f32
        +color Color
        +layer u8
        +sort SortMode
        +flip Flip
        +new(texture, position, size) SpriteDraw
    }
    class SortMode {
        <<enumeration>>
        YSort
        Fixed
    }
    class Flip {
        +x bool
        +y bool
    }
    class TileLayerDraw {
        +tiles Handle~TileLayer~
        +layer u8
        +depth u32
    }
    class Texture
    class TileLayer
    class UiList
    RenderFrame *-- Camera2D
    RenderFrame "1" *-- "0..*" SpriteDraw
    RenderFrame "1" *-- "0..*" TileLayerDraw
    RenderFrame *-- TextList
    RenderFrame *-- UiList
    SpriteDraw *-- SortMode
    SpriteDraw *-- Flip
    SpriteDraw --> Texture : Handle
    TileLayerDraw --> TileLayer : Handle
```

## render: textures and atlases

`Texture` and `Atlas` are assets. An atlas lists its pages, each a texture,
and its sprites with their frames, animation clips, and named points and
shapes. Frames and clip frames refer to pages and frames by index, and so
do a point's and a shape's frames.

```mermaid
classDiagram
    direction TB
    class Texture {
        -id TextureId
        -size UVec2
        -format TextureFormat
        +id() TextureId
        +size() UVec2
        +format() TextureFormat
    }
    class DecodedTexture {
        -label String
        -image Image
    }
    class Atlas {
        -pages Vec~AtlasPage~
        -sprites Vec~AtlasSprite~
        +pages() AtlasPage[]
        +sprite(name) Option~AtlasSprite~
        +load_pages(server, scope) Vec~Handle~Texture~~
    }
    class AtlasPage {
        -path String
        -size UVec2
    }
    class AtlasSprite {
        -name String
        -frames Vec~AtlasFrame~
        -pivot Option~Vec2~
        -tile_size Option~UVec2~
        -clips Vec~AtlasClip~
        -points Vec~AtlasPoint~
        -shapes Vec~AtlasShape~
        +frame(index) Option~AtlasFrame~
        +clip(name) Option~AtlasClip~
        +point(name, frame) Option~AtlasPoint~
        +shape(name, frame) Option~AtlasShape~
        +tile_set(texture) Option~TileSet~
    }
    class AtlasPoint {
        -name String
        -frames RangeInclusive~usize~
        -position Vec2
        -angle f32
    }
    class AtlasShape {
        -name String
        -frames RangeInclusive~usize~
        -parts Vec~AtlasShapePart~
    }
    class AtlasShapePart {
        <<enumeration>>
        Box with center and half Vec2
        Circle with center Vec2, radius f32
        Polygon of Vec~Vec2~
    }
    class AtlasFrame {
        -page usize
        -uv Rect
        -size UVec2
        -offset UVec2
        -source_size UVec2
    }
    class AtlasClip {
        -name String
        -looping bool
        -frames Vec~AtlasClipFrame~
    }
    class AtlasClipFrame {
        -frame usize
        -duration Duration
    }
    class TileSet
    class Asset["assets::Asset"] {
        <<trait>>
    }
    class TextureId["gfx::TextureId"]
    class Device["gfx::Device"]
    Asset <|.. Texture
    Asset <|.. Atlas
    Texture ..> DecodedTexture : Decoded
    Texture ..> Device : finalize uploads with
    Texture *-- TextureId
    Atlas "1" *-- "0..*" AtlasPage
    Atlas "1" *-- "0..*" AtlasSprite
    Atlas ..> Texture : load_pages
    AtlasSprite "1" *-- "0..*" AtlasFrame
    AtlasSprite "1" *-- "0..*" AtlasClip
    AtlasSprite "1" *-- "0..*" AtlasPoint
    AtlasSprite "1" *-- "0..*" AtlasShape
    AtlasShape "1" *-- "1..32" AtlasShapePart
    AtlasClip "1" *-- "0..*" AtlasClipFrame
    AtlasClipFrame --> AtlasFrame : frame index
    AtlasFrame --> AtlasPage : page index
    AtlasSprite ..> TileSet : tile_set
```

## render: fonts and text

`Font` is an asset, the cook's font file: its glyphs by character, each a
frame of a sprite of an atlas it names by path, and its kerning. It lays a
text out alone, into `PlacedGlyph`s. A `TextDraw` pushed into the frame's
`TextList` with its text draws it in the world; the renderer finds the
font's atlas and pages by their paths each frame.

```mermaid
classDiagram
    direction LR
    class Font {
        -atlas String
        -sprite String
        -glyphs Vec
        -kerning Vec
        -fallback Glyph
        +load_now_in(server, path, scope, ctx)$ Result~Handle~Font~~
        +line_height() u32
        +glyph(c) Option~Glyph~
        +fallback() Glyph
        +kerning(first, second) i32
        +measure(text, layout) UVec2
        +layout(text, layout, out) UVec2
    }
    class Glyph {
        +frame() Option~usize~
        +offset() IVec2
        +advance() i32
    }
    class TextLayout {
        +max_width Option~u32~
        +align Align
        +markup bool
    }
    class Align {
        <<enumeration>>
        Left
        Center
        Right
    }
    class PlacedGlyph {
        +character char
        +byte usize
        +glyph Glyph
        +position IVec2
        +run Option~Color~
        +missing bool
        +line u32
    }
    class TextDraw {
        +font Handle~Font~
        +position Vec2
        +pivot Vec2
        +layout TextLayout
        +color Color
        +glyphs GlyphMode
        +layer u8
        +sort SortMode
        +new(font, position) TextDraw
    }
    class GlyphMode {
        <<enumeration>>
        Mask
        Rgba
    }
    class Escaped {
        +0 str
    }
    class Atlas
    Font "1" *-- "1..*" Glyph
    Font ..> PlacedGlyph : layout
    Font ..> TextLayout : layout, measure
    Font --> Atlas : by path
    TextLayout *-- Align
    TextDraw --> Font : Handle
    TextDraw *-- TextLayout
    TextDraw *-- GlyphMode
```

## render: the UI

`RenderFrame::ui` is a `UiList`: sprites and texts in UI units, drawn on
the output after the world in the order pushed, each in the `UiView` set
before it, a `UiScale` and a clip. `UiSpace` is where a scale puts the UI
in an output, and maps the pointer to UI units.

```mermaid
classDiagram
    direction LR
    class UiList {
        -items Vec
        -sprites Vec~SpriteDraw~
        -texts TextList
        -views Vec~UiView~
        +set_view(view)
        +view() UiView
        +sprite(sprite)
        +text(draw, text)
        +write(draw, args)
        +iter() Iterator
        +clear()
    }
    class UiView {
        -scale UiScale
        -clip Option~Rect~
        +new(scale)$ UiView
        +clipped(rect) UiView
        +scale() UiScale
        +clip() Option~Rect~
    }
    class UiScale {
        <<enumeration>>
        Pixel(u32)
        Free(f32)
    }
    class UiSpace {
        +scale f32
        +origin IVec2
        +size Vec2
        +rect IRect
        +new(scale, virtual_resolution, output_size)$ UiSpace
        +to_ui(screen) Vec2
        +to_screen(ui) Vec2
    }
    class UiDraw {
        <<enumeration>>
        Sprite(SpriteDraw)
        Text(TextDraw, str)
    }
    class SpriteDraw
    class TextDraw
    class TextList
    UiList "1" *-- "*" SpriteDraw
    UiList "1" *-- "1" TextList
    UiList "1" *-- "*" UiView
    UiList ..> UiDraw : iter
    UiView *-- UiScale
    UiSpace ..> UiScale : new
    TextList "1" *-- "*" TextDraw
```

## render: tile layers

A tile layer is a grid of tiles from one tile set. The renderer draws it in
chunks of `TileLayer::CHUNK` (32) cells a side. `TileLayers` holds the
layers behind handles.

```mermaid
classDiagram
    direction TB
    class TileLayers {
        -layers GenArena~TileLayer~
        +add(layer) Handle~TileLayer~
        +get(handle) Option~TileLayer~
        +get_mut(handle) Option~TileLayer~
        +remove(handle) Option~TileLayer~
    }
    class TileLayer {
        -tileset TileSet
        -size UVec2
        -tile_size f32
        -origin Vec2
        -cells Vec~Option~Tile~~
        -revisions Vec~u64~
        +CHUNK u32
        +new(tileset, size, tile_size, origin) TileLayer
        +get(cell) Option~Tile~
        +set(cell, tile)
        +pack_chunk(chunk, out) u32
    }
    class TileSet {
        +texture Handle~Texture~
        +columns u16
        +rows u16
        +block_uv(index, size) Rect
    }
    class Tile {
        +index u16
        +frames u16
        +frame_ms u16
        +flip Flip
    }
    class TileLayerDraw
    class Texture
    TileLayers "1" *-- "0..*" TileLayer
    TileLayer *-- TileSet
    TileLayer "1" *-- "0..*" Tile : cells
    TileSet --> Texture : Handle
    TileLayerDraw --> TileLayer : Handle
```

## debug: the UI core

`DebugUi` is an immediate-mode UI: each frame takes its events from a
`DebugInput`, its windows are filled through a `Frame` and their `Ui`, each
widget answering with a `Response`, and `Frame::finish` pushes the shapes
into render's `UiList`. Text is measured through `TextMetrics`.

```mermaid
classDiagram
    direction LR
    class DebugInput {
        -events VecDeque
        +pointer_moved(position)
        +button(button, pressed)
        +wheel(lines)
        +key(key, pressed, repeat)
        +text(text)
        +focus_lost()
    }
    class TextMetrics {
        <<trait>>
        +line_height() f32
        +caret_x(text, byte) f32
    }
    class FontMetrics {
        -font Font
        +new(font)$ FontMetrics
    }
    class DebugUi {
        -style Style
        -windows Vec
        -active Option
        -focus Option
        +new(font, metrics, white)$ DebugUi
        +frame(input, virtual_resolution, output_size) Frame
        +wants_mouse() bool
        +wants_keyboard() bool
        +places() Iterator~WindowPlace~
        +set_place(title, rect, collapsed)
        +places_revision() u64
    }
    class Frame {
        +window(title, first, add) bool
        +finish(out)
    }
    class Ui {
        +with_id(key, add)
        +horizontal(add)
        +key_pressed(key) bool
        +focus_next()
        +label(text)
        +button(text) Response
        +checkbox(text, value) Response
        +slider_f32(text, value, range) Response
        +text_input(text, value) Response
        +combo(text, selected, items) Response
        +tree_node(text, add) Response
        +plot(text, values, plot) PlotResponse
        +color_edit(text, color) Response
    }
    class Response {
        +hovered bool
        +active bool
        +clicked bool
        +changed bool
        +submitted bool
        +lost_focus bool
    }
    class WindowPlace {
        +title str
        +rect Rect
        +collapsed bool
    }
    class Style
    class UiList["render::UiList"]
    FontMetrics ..|> TextMetrics
    DebugUi *-- Style
    DebugUi o-- TextMetrics
    DebugUi ..> DebugInput : frame takes its events
    DebugUi ..> Frame : frame
    Frame ..> Ui : window
    Frame ..> UiList : finish
    Ui ..> Response
    DebugUi ..> WindowPlace : places
```

## debug: the stats overlay and the profiler

Each fills a window of the debug UI. The facade copies the frame's numbers
into a `Stats`, and pushes each frame, with the scopes core's
`profile::take_frame` collected from the main thread and the job pool's
workers, into its `Profiler`, whose records share one pool.

```mermaid
classDiagram
    direction LR
    class Stats {
        +frame_rate f32
        +frame_time Duration
        +tick_time Duration
        +ticks u32
        +draw_calls u32
        +sprites u32
        +entities usize
        +allocations u64
        +allocated_bytes u64
        +voices u32
        +underruns u64
        +show(ui)
    }
    class Profiler {
        -slots VecDeque
        -records Vec~ScopeRecord~
        +new()$ Profiler
        +push(timing, records)
        +frames() Iterator~ProfiledFrame~
        +frame(index) Option~ProfiledFrame~
        +frame_rate() f32
        +set_paused(paused)
        +select(index)
        +set_note(note)
        +show(ui) ProfilerResponse
        +trace_json() String
    }
    class FrameTiming {
        +start Instant
        +length Duration
        +work Duration
    }
    class ProfiledFrame {
        +index u64
        +timing FrameTiming
        +records ScopeRecord[]
        +dropped usize
    }
    class ProfilerResponse {
        +write_trace bool
    }
    class ScopeRecord["core::profile::ScopeRecord"]
    Profiler ..> FrameTiming : push
    Profiler ..> ProfiledFrame : frames
    Profiler o-- ScopeRecord
    Profiler ..> ProfilerResponse : show
    Stats ..> Ui : show
    Profiler ..> Ui : show
```

## gfx: the device and its backend

`Device` is the render hardware interface. It is one concrete type, not a
trait: today it wraps the OpenGL 3.3 core backend, `GlDevice`, and
`BackendKind` has only `OpenGl`. A device draws to a platform `GpuSurface`,
or to its own headless context. The Linux window's EGL context and the
Windows window's WGL context also implement `GlContext`. On macOS a
stand-in with no functions does, until its GL context lands.

```mermaid
classDiagram
    direction TB
    class Device {
        -gl GlDevice
        -context Option~HeadlessGl~
        +new(surface) Result~Device~
        +new_headless() Result~Device~
        +caps() Caps
        +create_texture(desc, data) Result~TextureId~
        +update_texture(id, region, data)
        +create_buffer(desc) Result~BufferId~
        +write_buffer(id, offset_elems, data)
        +create_render_target(size, format) Result~RenderTargetId~
        +create_pipeline(desc) Result~PipelineId~
        +destroy(resource)
        +begin_frame(surface)
        +begin_pass(target, clear) Result~Pass~
        +end_frame(surface)
        +read_pixels(target) Result~Vec~u8~~
    }
    class DeviceClaim {
        -context GlContextId
    }
    class Pass {
        -device GlDevice
        -state PassState
        +set_viewport(viewport)
        +set_pipeline(pipeline)
        +set_vertex_buffer(slot, buffer, offset_bytes)
        +set_texture(slot, texture, sampler)
        +set_uniforms(block, data)
        +draw(vertices, instances)
        +draw_indexed(indices, base_vertex, instances)
    }
    class GlDevice {
        -fns GlFns
        -caps Caps
        -textures GenArena~Texture~
        -buffers GenArena~Buffer~
        -targets GenArena~Target~
        -pipelines GenArena~Pipeline~
        -ring Ring
    }
    class Caps {
        +backend BackendKind
        +vendor String
        +renderer String
        +version String
        +max_texture_size u32
    }
    class BackendKind {
        <<enumeration>>
        OpenGl
    }
    class Pod {
        <<unsafe trait>>
    }
    class GpuSurface["platform::GpuSurface"] {
        <<enumeration>>
        Gl
    }
    class GlContext["platform::GlContext"] {
        <<unsafe trait>>
        +get_proc_address(name)
        +swap_buffers() Result
        +set_swap_interval(interval) bool
        +drawable_size() UVec2
    }
    class HeadlessGl["platform::HeadlessGl"]
    Device *-- GlDevice : gl
    Device *-- DeviceClaim : one per thread context
    Device "1" *-- "0..1" HeadlessGl : new_headless only
    Device ..> Pass : begin_pass
    Pass o-- GlDevice : borrows mutably
    Device ..> GpuSurface : new, begin_frame, end_frame
    GpuSurface o-- GlContext : Gl borrows
    GlContext <|.. HeadlessGl
    GlDevice *-- Caps
    Caps *-- BackendKind
    Device ..> Pod : write_buffer
    Pass ..> Pod : set_uniforms
```

## gfx: resource ids and descriptors

The game's code sees only ids. Each is a generational index into one of the
backend's arenas, so an id of a destroyed resource stops resolving. The
descriptors say what to create.

```mermaid
classDiagram
    direction LR
    class TextureId {
        -0 GenIndex
    }
    class BufferId {
        -0 GenIndex
    }
    class RenderTargetId {
        -0 GenIndex
    }
    class PipelineId {
        -0 GenIndex
    }
    class ResourceId {
        <<enumeration>>
        Texture
        Buffer
        RenderTarget
        Pipeline
        +kind() ResourceKind
    }
    class TextureRef {
        <<enumeration>>
        Texture
        RenderTarget
    }
    class PassTarget {
        <<enumeration>>
        Surface
        RenderTarget
    }
    class TextureDesc {
        +label str
        +size UVec2
        +format TextureFormat
    }
    class BufferDesc {
        +label str
        +kind BufferKind
        +usage BufferUsage
        +size usize
    }
    class PipelineDesc {
        +label str
        +shader ShaderSource
        +vertex_layouts VertexLayout[]
        +uniform_blocks UniformBlockDesc[]
        +textures str[]
        +blend BlendMode
        +topology Topology
        +target_format TextureFormat
    }
    class ShaderSource {
        +glsl_vs str
        +glsl_fs str
        +msl str
    }
    class Device
    class GenIndex["core::GenIndex"]
    TextureId *-- GenIndex
    BufferId *-- GenIndex
    RenderTargetId *-- GenIndex
    PipelineId *-- GenIndex
    ResourceId *-- TextureId : Texture
    ResourceId *-- BufferId : Buffer
    ResourceId *-- RenderTargetId : RenderTarget
    ResourceId *-- PipelineId : Pipeline
    TextureRef *-- TextureId : Texture
    TextureRef *-- RenderTargetId : RenderTarget
    PassTarget *-- RenderTargetId : RenderTarget
    Device ..> ResourceId : destroy
    Device ..> TextureDesc : create_texture
    Device ..> BufferDesc : create_buffer
    Device ..> PipelineDesc : create_pipeline
    PipelineDesc *-- ShaderSource
    note for ShaderSource "msl is for the Metal backend, roadmap M10. OpenGL does not read it."
```

## collision: the world and its shapes

`CollisionWorld` keeps colliders by index in flat lists, a uniform spatial
hash over them, and a tile grid. Its queries write collider indices into a
list the caller passes in, so the caller can reuse it.

```mermaid
classDiagram
    direction TB
    class CollisionWorld {
        -ids Vec~u64~
        -positions Vec~Vec2~
        -colliders Vec~Collider~
        -grid TileGrid
        -hash SpatialHash
        +DEFAULT_CELL_SIZE f32
        +new() CollisionWorld
        +with_cell_size(cell_size) CollisionWorld
        +rebuild(colliders)
        +set_grid(grid)
        +set_position(index, position)
        +point(point, mask, out)
        +aabb(rect, mask, out)
        +circle(center, radius, mask, out)
        +nearest(point, radius, mask, ignore) Option~u32~
    }
    class Collider {
        +shape Shape
        +offset Vec2
        +layer LayerMask
        +mask LayerMask
        +kind ColliderKind
        +solid(shape) Collider
        +trigger(shape) Collider
        +bounds(position) Rect
    }
    class Shape {
        <<enumeration>>
        Aabb with half Vec2
        Circle with radius f32
    }
    class ColliderKind {
        <<enumeration>>
        Solid
        Trigger
    }
    class LayerMask {
        +0 u32
        +NONE LayerMask
        +ALL LayerMask
        +bit(n) LayerMask
        +intersects(other) bool
    }
    class TileGrid {
        -width u32
        -height u32
        -cell_size f32
        -origin Vec2
        -solid Vec~u64~
        +layer LayerMask
        +new(width, height, cell_size, origin) TileGrid
        +is_solid(cell) bool
        +set_solid(cell, solid)
        +cell_at(point) IVec2
        +cell_rect(cell) Rect
    }
    class SpatialHash {
        -cell_size f32
        -slots Vec~Slot~
        -entries Vec~Entry~
        -oversized Vec~u32~
    }
    CollisionWorld "1" *-- "0..*" Collider : by index
    CollisionWorld *-- TileGrid : grid
    CollisionWorld *-- SpatialHash : hash
    Collider *-- Shape
    Collider *-- ColliderKind
    Collider "1" *-- "2" LayerMask : layer, mask
    TileGrid *-- LayerMask : layer
```

## collision: movement, sweeps and triggers

`move_and_slide` moves one collider against the others and the grid, and
reports what stopped it. The sweeps return the first hit along a path.
`Triggers` turns overlaps into entered and exited pairs. A pair's ids are
the `u64`s given to `rebuild`: the facade packs an `Entity` into each.

```mermaid
classDiagram
    direction TB
    class CollisionWorld {
        +segment(start, end, mask, ignore) Option~SweepHit~
        +sweep_aabb(center, half, delta, mask, ignore) Option~SweepHit~
        +sweep_circle(center, radius, delta, mask, ignore) Option~SweepHit~
    }
    class Triggers {
        -current Vec~TriggerPair~
        -previous Vec~TriggerPair~
        -entered Vec~TriggerPair~
        -exited Vec~TriggerPair~
        +new() Triggers
        +update(world)
        +entered() TriggerPair[]
        +exited() TriggerPair[]
        +overlapping() TriggerPair[]
    }
    class TriggerPair {
        +trigger u64
        +other u64
    }
    class move_and_slide {
        <<function>>
        +move_and_slide(world, self_index, start, delta, out_contacts) Vec2
    }
    class Contact {
        +obstacle Obstacle
        +normal Vec2
    }
    class SweepHit {
        +obstacle Obstacle
        +t f32
        +position Vec2
        +normal Vec2
    }
    class Obstacle {
        <<enumeration>>
        Tile
        Collider
    }
    Triggers "1" *-- "0..*" TriggerPair
    Triggers ..> CollisionWorld : update reads
    move_and_slide ..> CollisionWorld : reads
    move_and_slide ..> Contact : pushes
    CollisionWorld ..> SweepHit : segment, sweeps
    Contact *-- Obstacle
    SweepHit *-- Obstacle
```

## collision: paths and flow fields

`Pathfinder` is A* on the tile grid, with its arena kept from search to
search; `find` smooths the cells' path for an agent's box with
`line_of_sight`. `PathQueue` searches requests by key a budget of
expansions an update, the oldest first, and keeps each key's last path. Its
`update_where` passes over the keys that are not ready, such as the entities of a
group that is stopped (M18.4).
`FlowField` holds the way to one goal from every cell (roadmap M9.5,
ADR-0069).

```mermaid
classDiagram
    direction TB
    class Pathfinder {
        -cost Vec~u32~
        -parent Vec~u32~
        -state Vec~u32~
        -open BinaryHeap
        +new() Pathfinder
        +find_cells(grid, start, goal, limit, out) Option~u32~
        +find(grid, request, limit, out) Option~u32~
        +expansions() u32
    }
    class PathRequest {
        +from Vec2
        +to Vec2
        +clearance Vec2
        +new(from, to) PathRequest
        +with_clearance(half) PathRequest
    }
    class PathQueue~K~ {
        -finder Pathfinder
        -slots Vec~Slot~
        -waiting VecDeque~usize~
        +DEFAULT_BUDGET u32
        +DEFAULT_LIMIT u32
        +new() PathQueue
        +with_budget(budget) PathQueue
        +request(key, request)
        +cancel(key) bool
        +retain(keep)
        +update(grid) u32
        +update_where(grid, ready) u32
        +is_pending(key) bool
        +result(key) Option~PathResult~
        +results() Iterator
    }
    class PathResult {
        <<enumeration>>
        Found
        NotFound
    }
    class FlowField {
        -cost Vec~u32~
        -next Vec~u8~
        +EVERY u64
        +compute(grid, goal) bool
        +update(grid, goal, tick) bool
        +goal() Option~IVec2~
        +cost(cell) Option~u32~
        +next_cell(cell) Option~IVec2~
        +direction(cell) Vec2
        +direction_at(point) Vec2
    }
    class line_of_sight {
        <<function>>
        +line_of_sight(grid, from, to, clearance) bool
    }
    class TileGrid
    PathQueue *-- Pathfinder
    PathQueue ..> PathRequest : takes
    PathQueue ..> PathResult : gives
    Pathfinder ..> TileGrid : searches
    Pathfinder ..> line_of_sight : smooths with
    FlowField ..> TileGrid : integrates
```

## audio: the mixer and its two sides

`nadir_audio::new` makes the two sides, which share the queues through an
`Arc`. `Audio`, on the main thread, queues a command for each call;
`Mixer`, on the audio thread, carries the commands out at the start of
each `render`, then mixes its voices and music into the buses and the
master. The sounds it is done with go back through the return queue,
and `Audio::update` drops them. `Sound` and `Music`, nadir-assets
assets, hold `SoundData` and `MusicData` in `Arc`s: `play`, `play_at` and
`play_music` look a handle up in the `AssetServer` and play what is under
it (M6.7, ADR-0050). The facade's `nadir::sound` drives `Audio` from its
components (M6.8, "engine: sound" below).

A bus's gain is its `volume` times `playing`, which a pause takes to 0
(M18.2, ADR-0142). At 0, the mixer leaves what plays on the bus where it is.
The `paused` beside the queued commands tells `Audio` which sounds to leave
out: those that do not loop, for a bus that is paused.

```mermaid
classDiagram
    direction TB
    class Audio {
        -shared Arc~Shared~
        -spare Mutex~Vec~Retired~~
        +play(assets, sound, params) VoiceId
        +play_at(assets, sound, position, params) VoiceId
        +play_sound(sound, params) VoiceId
        +play_sound_at(sound, position, params) VoiceId
        +stop(voice, fade_ms)
        +stop_unlooped(bus, fade_ms)
        +set_voice(voice, change)
        +set_bus_volume(bus, volume, fade_ms)
        +pause_bus(bus, fade_ms)
        +resume_bus(bus, fade_ms)
        +set_listener(position)
        +play_music(assets, track, crossfade_ms)
        +play_track(track, crossfade_ms)
        +stop_music(fade_ms)
        +update()
        +stats() AudioStats
    }
    class Mixer {
        -slots Box~Slot[]~
        -music MusicSlot[2]
        -buses BusGain[4]
        -retired Vec~Retired~
        +render(out, channels, rate)
        +count_underrun()
    }
    class Shared {
        -queue Mutex~Queue~
        -returns Mutex~Vec~Retired~~
        -counters atomics
    }
    class Queue {
        -commands VecDeque~Command~
        -paused bool[4]
    }
    class BusGain {
        -volume Ramp
        -playing Ramp
    }
    class Slot {
        <<enumeration>>
        Free
        Live(Voice)
        Handoff(old, new)
    }
    class Voice {
        -id VoiceId
        -sound Arc~SoundData~
        -cursor u64
        -gains Ramp[2]
        -fade Ramp
    }
    class MusicSlot {
        -state MusicState
        -buffer Box~i16[]~
    }
    class Track {
        -music Arc~MusicData~
        -cursor u64
        -fade Ramp
    }
    class Sound {
        <<Asset>>
        -data Arc~SoundData~
        +new(data) Sound
        +data() Arc~SoundData~
    }
    class Music {
        <<Asset>>
        -data Arc~MusicData~
        +new(data) Music
        +data() Arc~MusicData~
    }
    class SoundData {
        +new(channels, sample_rate, samples) Result
    }
    class MusicData {
        -key u64
        +new(bytes) Result
    }
    class PlayParams {
        +bus Bus
        +volume f32
        +pitch f32
        +pan f32
        +looped bool
        +priority u8
        +max_instances u8
    }
    class Bus {
        <<enumeration>>
        Music
        Sfx
        Ui
        Ambience
    }
    Audio o-- Shared
    Mixer o-- Shared
    Shared *-- Queue
    Mixer "1" *-- "4" BusGain : one per bus
    Mixer "1" *-- "voices" Slot
    Slot *-- Voice
    Mixer "1" *-- "2" MusicSlot
    MusicSlot *-- Track
    Voice o-- SoundData
    Track o-- MusicData
    Sound o-- SoundData
    Music o-- MusicData
    Audio ..> Sound : play_sound
    Audio ..> Music : play_track
    Audio ..> PlayParams : play
    PlayParams *-- Bus
```

## platform: audio output

`open_audio` starts the audio thread, which opens the device (ALSA's, on
Linux; the default device, through WASAPI, on Windows) and calls the
`AudioRender` for each period, until the
`AudioStream` is dropped. The facade's private `MixerOutput` wraps the
`Mixer` in an `AudioRender`, whose `underrun` calls
`Mixer::count_underrun`, and `App::run` opens the output with it (M6.8).

```mermaid
classDiagram
    direction TB
    class open_audio["platform::open_audio"] {
        <<function>>
        +open_audio(config, render) Result~AudioStream~
    }
    class AudioOutputConfig {
        +sample_rate u32
        +channels u16
        +latency_ms u32
    }
    class AudioRender {
        <<trait>>
        +render(out, channels, sample_rate)
        +underrun()
    }
    class AudioStream {
        +latency() Option~Duration~
    }
    class Stream["linux::alsa::Stream"] {
        -stop Arc~AtomicBool~
        -thread JoinHandle
        -buffer_frames Arc~AtomicUsize~
    }
    class Pcm["linux::alsa::Pcm"] {
        -pcm NonNull~snd_pcm_t~
    }
    class WasapiStream["windows::wasapi::Stream"] {
        -stop Arc~AtomicBool~
        -thread JoinHandle
        -buffer_frames Arc~AtomicUsize~
    }
    class Endpoint["windows::wasapi::Endpoint"] {
        -renderer ComPtr~IAudioRenderClient~
        -client ComPtr~IAudioClient~
        -event Event
    }
    class MixerOutput["nadir::MixerOutput"] {
        -0 Mixer
    }
    class Mixer["audio::Mixer"]
    open_audio ..> AudioOutputConfig : takes
    open_audio ..> AudioRender : moves to the thread
    open_audio ..> AudioStream : returns
    AudioStream *-- Stream : on Linux
    Stream ..> Pcm : its thread opens, writes and closes
    Stream ..> AudioRender : its thread calls
    AudioStream *-- WasapiStream : on Windows
    WasapiStream ..> Endpoint : its thread opens, writes and closes
    WasapiStream ..> AudioRender : its thread calls
    AudioRender <|.. MixerOutput
    MixerOutput *-- Mixer
```

## engine: the App and what owns it

`App` owns the configuration, the ECS world, the schedule, the input action
set and the fixed clock. It does not own the GPU: the main loop's private
`EngineCore` owns a `Graphics` beside it, or none when there is no GPU
device. `Offscreen` does the same for headless rendering. Under `dev`,
`EngineCore` also owns the `HotReload`, where there is a `Graphics`, which
reloads what changed after each drawn frame, and its `ShaderWatch`. The
`App` holds the mixer from `App::new` until `App::run` hands it to the
audio output, `App::take_mixer` takes it, or the first `App::update`
drops it.

```mermaid
classDiagram
    direction LR
    class App {
        -config Config
        -world World
        -schedule Schedule
        -actions Actions
        -no_input Input
        -clock FixedClock
        -profile Vec~ScopeRecord~
        -shader_dir PathBuf, dev
        -mixer Option~Mixer~
        -debug DebugTools, dev
        -states States
        -volumes Volumes
        -settings Option~SettingsFile~
        +new(config) App
        +insert_resource(resource) App
        +add_event~T~() App
        +register_component~T~() App
        +collision_layers(names) App
        +add_actions(map) App
        +play_replay(replay) App
        +add_fixed_system(stage, name, system) App
        +add_frame_system(stage, name, system) App
        +add_fixed_system_with(stage, name, system, access) App
        +add_frame_system_with(stage, name, system, access) App
        +add_fixed_system_in(state, stage, name, system) App
        +add_frame_system_in(state, stage, name, system) App
        +on_enter(state, name, system) App
        +on_exit(state, name, system) App
        +add_mode(first) App
        +add_fixed_system_in_mode(mode, stage, name, system) App
        +add_frame_system_in_mode(mode, stage, name, system) App
        +on_enter_mode(mode, name, system) App
        +on_exit_mode(mode, name, system) App
        +add_debug_window(toggle, title, first, window) App, dev
        +add_console_command(usage, help, command) App, dev
        +load_level(name) Result
        +load_level_into(name, group) Result
        +unload_group(group)
        +world() World
        +world_mut() World
        +schedule() Schedule
        +take_mixer() Option~Mixer~
        +fast_forward(ticks, budget_per_frame)
        +update(elapsed, events)
        +world_hash() u64
        +run() Result
        +offscreen(size) Result~Offscreen~
    }
    class Config {
        +title String
        +studio String
        +game String
        +window_size UVec2
        +min_window_size UVec2
        +resizable bool
        +fullscreen bool
        +frame_rate_limit Option~u32~
        +vsync bool
        +virtual_resolution UVec2
        +assets PathBuf
        +volumes Volumes
        +threads Workers
        +schedule ScheduleMode
    }
    class ScheduleMode {
        <<enumeration>>
        Serial
        Parallel
    }
    class Volumes {
        +music u8
        +sfx u8
        +ui u8
        +ambience u8
        +get(bus) u8
        +set(bus, percent)
        +gain(bus) f32
    }
    class Actions {
        -set Option~str~
        -latch LatchFn
        -replay Option~Box~PlayReplay~~
        -bindings Option~Box~KeptBindings~~
    }
    class EngineCore {
        -app App
        -stopwatch Stopwatch
        -graphics Option~Graphics~
        -error Option~Error~
        -reload Option~HotReload~, dev
    }
    class HotReload {
        <<dev>>
        -shaders Option~ShaderWatch~
        -since Option
        -level_due bool
        -start(world, shaders) HotReload
        -frame(world, renderer, device)
    }
    class ShaderWatch {
        <<dev>>
        -dir PathBuf
        -shared Arc~Shared~
        -thread Option~JoinHandle~
        -take_changed() u64
    }
    class Graphics {
        -renderer Renderer
        -device Device
    }
    class Offscreen {
        -app App
        -graphics Graphics
        -target RenderTargetId
        -size UVec2
        +frame(elapsed, events) Result~Vec~u8~~
        +app() App
        +size() UVec2
        +renderer() str
    }
    class World["ecs::World"]
    class Schedule["ecs::Schedule"]
    class FixedClock["core::FixedClock"]
    class Renderer["render::Renderer"]
    class Device["gfx::Device"]
    class Mixer["audio::Mixer"]
    App *-- Config
    Config *-- Volumes
    Config ..> ScheduleMode
    App "1" *-- "0..1" Mixer : until run, take_mixer or update
    App *-- World
    App *-- Schedule
    App *-- Actions
    App *-- FixedClock
    EngineCore *-- App
    EngineCore "1" *-- "0..1" Graphics : none without a GPU
    EngineCore "1" *-- "0..1" HotReload : dev, with a GPU
    HotReload "1" *-- "0..1" ShaderWatch : if render's shaders/ is there
    HotReload ..> Renderer : reload_program
    Offscreen *-- App
    Offscreen *-- Graphics
    Graphics *-- Renderer
    Graphics *-- Device
```

`App::new` adds the engine's own systems to the schedule:
`nadir::snapshot`, `nadir::movement`, `nadir::parent_offsets`,
`nadir::triggers` and `nadir::navigation` in fixed stages, and
`nadir::animate`, `nadir::sound`, `nadir::extract_sprites` and
`nadir::extract_level` in frame stages.

## engine: the resources App::new inserts

Every hollow diamond here is a resource in the `World`. The game reaches
them with `world.resource` and `world.resource_mut`. Three event types are
added as `Events` resources.

```mermaid
classDiagram
    direction LR
    class World["ecs::World"]
    class Input["input::Input"]
    class AssetServer["assets::AssetServer"]
    class RenderFrame["render::RenderFrame"]
    class TileLayers["render::TileLayers"]
    class FrameStats["render::FrameStats"]
    class TypeRegistry["scene::TypeRegistry"]
    class PrefabLibrary["scene::PrefabLibrary"]
    class Events["ecs::Events"]
    class Audio["audio::Audio"]
    class AudioState {
        +music_area() Option~Entity~
    }
    class TickStats {
        +ticks u32
        +time Duration
        +longest Duration
    }
    class SimSpeed {
        +0 f32
    }
    class SimLag {
        +0 Duration
    }
    class FastForward {
        -ticks u64
        -ticks_run u64
        -budget Duration
        -stage Stage
        +start(ticks, budget_per_frame)
        +stop()
        +is_running() bool
        +ticks() u64
        +ticks_run() u64
        +progress() f32
    }
    class PausedBuses {
        +music bool
        +sfx bool
        +ui bool
        +ambience bool
        +get(bus) bool
        +set(bus, paused)
    }
    class Collisions
    class Navigation
    class Clips
    class CollisionLayers {
        -names Vec~String~
        +new(names) CollisionLayers
        +names() String[]
    }
    class CurrentLevel
    class Groups
    class AnimationClock {
        -0 Duration
    }
    class FrameAllocs {
        +0 AllocCounts
    }
    class TriggerEnter {
        +trigger Entity
        +other Entity
    }
    class TriggerExit {
        +trigger Entity
        +other Entity
    }
    class AnimationFinished {
        +entity Entity
        +clip Handle~Clip~
    }
    World o-- Input
    World o-- AssetServer
    World o-- RenderFrame
    World o-- TileLayers
    World o-- FrameStats
    World o-- TickStats
    World o-- SimSpeed
    World o-- SimLag
    World o-- FastForward
    World o-- PausedBuses
    World o-- Collisions
    World o-- Navigation
    World o-- Clips
    World o-- CollisionLayers
    World o-- PrefabLibrary
    World o-- CurrentLevel
    World o-- Groups
    World o-- StateMachine
    World o-- AnimationClock
    World o-- FrameAllocs
    World o-- Reloads
    World o-- WindowSize
    World o-- VirtualResolution
    World o-- DisplaySettings
    World o-- Volumes
    World o-- UiSettings
    World o-- Quit
    World o-- TypeRegistry
    World o-- Audio
    World o-- AudioState
    World "1" o-- "3" Events : one per event type
    Events ..> TriggerEnter
    Events ..> TriggerExit
    Events ..> AnimationFinished
    note for FrameAllocs "Only with the dev feature."
    note for Reloads "Only with the dev feature: what hot reload did, for the tests (crate-private)."
    note for WindowSize "The window's size, which maps the pointer to a UI's units with the VirtualResolution (every build since M9.2, ADR-0076)."
    note for DisplaySettings "Fullscreen and vsync: App::run applies a change after the frame."
    note for Volumes "Also a resource: App::update moves a bus it changed over 50 ms (ADR-0077)."
    note for UiSettings "The player's UI scale and language. App::run reads these, the display, the volumes, the deadzones and the bindings from settings.jsonc, and writes it after a frame that changed one (ADR-0077)."
    note for Quit "Asked for, App::run ends after the frame."
    note for SimSpeed "How fast the ticks of play come, as a factor of real time, which the game sets (M18.1, ADR-0139)."
    note for SimLag "The game's time that the last frame left out."
    note for FastForward "Many ticks run as fast as the machine can, within a budget of each frame's time (M18.2, ADR-0142)."
    note for PausedBuses "The buses held while the world stands still or a fast-forward runs, the effects' and the ambience's unless the game sets others (M18.2, ADR-0142)."
```

## engine: collision and level resources

`Collisions` wraps the collision crate's world for the ECS. It maps each
collider's index back to its `Entity` and sends `TriggerEnter` and
`TriggerExit` events. `Navigation` holds a path queue keyed by entity,
which `nadir::navigation` searches each tick across a grid of its own, if
the game gives it one, or else the grid of `Collisions` (M9.5). `CurrentLevel` remembers what `load_level` spawned and
loaded, so that `unload_level` can remove it.

`Groups` says which groups of entities run and which are drawn, and takes the
levels that systems ask for (M18.4, ADR-0144). `EntityGroups` tells a system the
group of an entity, by the component `Group` of it or of its nearest `Parent`
that has one. `Collisions` leaves out the entities of the groups that are
stopped. Its `Grids` keep a tile grid for each group, one in use at a time, and
`CurrentLevel` has a level for each group.

```mermaid
classDiagram
    direction LR
    class Collisions {
        -world CollisionWorld
        -entities Vec~Entity~[2]
        -stopped Vec~Group~
        -grids Grids
        -triggers Triggers
        -contacts Vec~Contact~
        +new() Collisions
        +with_cell_size(cell_size) Collisions
        +world() CollisionWorld
        +grid() TileGrid
        +set_grid(grid)
        +set_group_grid(group, grid)
        +entity(index) Entity
        +index(entity) Option~u32~
    }
    class Grids {
        -in_use Group
        -idle Vec~TileGrid~
    }
    class Groups {
        -stopped Vec~Group~
        -hidden Vec~Group~
        -asked Vec~Asked~
        +stop(group)
        +start(group)
        +hide(group)
        +show(group)
        +sleep(group)
        +wake(group)
        +is_running(group) bool
        +is_shown(group) bool
        +load_level_into(name, group)
        +unload(group)
    }
    class EntityGroups {
        +new(world) EntityGroups
        +group(entity) Group
        +is_running(entity) bool
        +is_shown(entity) bool
    }
    class Navigation {
        -queue PathQueue~Entity~
        -grid Option~TileGrid~
        +new() Navigation
        +with_budget(budget) Navigation
        +set_grid(grid)
        +grid() Option~TileGrid~
        +request(entity, request)
        +cancel(entity) bool
        +is_pending(entity) bool
        +path(entity) Option~PathResult~
        +paths() Iterator
        +queue() PathQueue
        +queue_mut() PathQueue
    }
    class PathQueue["collision::PathQueue"]
    class CurrentLevel {
        -levels Vec~LoadedLevel~
        -clear Option~Color~
        +in_group(group) Option~LoadedLevel~
        +name() Option~str~
        +background() Option~Color~
        +entities() Entity[]
        +tile_layers() TileLayerDraw[]
    }
    class LoadedLevel {
        -name String
        -group Group
        -background Color
        -entities Vec~Entity~
        -layers Vec~TileLayerDraw~
        -atlases Vec~Vec~Handle~Texture~~~
        -grid bool
        +name() str
        +background() Color
        +entities() Entity[]
        +tile_layers() TileLayerDraw[]
    }
    class CollisionWorld["collision::CollisionWorld"]
    class Triggers["collision::Triggers"]
    class TileGrid["collision::TileGrid"]
    class TileLayerDraw["render::TileLayerDraw"]
    class Entity["ecs::Entity"]
    class TriggerEnter
    class TriggerExit
    Collisions *-- CollisionWorld
    Collisions *-- Grids
    Grids "1" *-- "0..*" TileGrid : of the groups not in use
    Collisions ..> EntityGroups : leaves out the stopped
    EntityGroups ..> Groups : reads
    Groups ..> CurrentLevel : asks for levels
    Collisions *-- Triggers
    CollisionWorld *-- TileGrid
    Collisions ..> TriggerEnter : sends
    Collisions ..> TriggerExit : sends
    Collisions o-- Entity : by collider index
    Navigation *-- PathQueue
    Navigation ..> Collisions : searches its grid
    CurrentLevel "1" *-- "0..*" LoadedLevel : one a group
    LoadedLevel o-- Entity : spawned
    LoadedLevel "1" *-- "0..*" TileLayerDraw : layers
```

## engine: built-in components and the traits they implement

This shows fourteen of the facade's components, and a fifteenth it
re-exports, nadir-scene's `SaveId` (M9.4, ADR-0068). The later `Hull`,
`Steering`, `ParticleEmitter`, `Trail` and `Stats` are left out. All
implement `Component`. Eleven also implement `FromValue`, and so `Reflect`:
`App::new` registers those in the `TypeRegistry`, so prefabs and levels can
name them, but for `Parent`, which only a save can give. `PrevTransform`,
`AudioListener`, `AudioEmitter` and `MusicArea` are not reflected.

```mermaid
classDiagram
    direction LR
    class Component["ecs::Component"] {
        <<trait>>
    }
    class FromValue["scene::FromValue"] {
        <<trait>>
    }
    class Transform
    class PrevTransform
    class Velocity
    class TimeScale
    class Sprite
    class Collider
    class Player
    class Facing
    class Parent
    class Group
    class SaveId["scene::SaveId"]
    class Animator
    class AudioListener
    class AudioEmitter
    class MusicArea
    Component <|.. Transform
    Component <|.. PrevTransform
    Component <|.. Velocity
    Component <|.. TimeScale
    Component <|.. Sprite
    Component <|.. Collider
    Component <|.. Player
    Component <|.. Facing
    Component <|.. Parent
    Component <|.. Group
    Component <|.. SaveId
    Component <|.. Animator
    Component <|.. AudioListener
    Component <|.. AudioEmitter
    Component <|.. MusicArea
    FromValue <|.. Transform
    FromValue <|.. Velocity
    FromValue <|.. TimeScale
    FromValue <|.. Parent
    FromValue <|.. Group
    FromValue <|.. Player
    FromValue <|.. Facing
    FromValue <|.. SaveId
    FromValue <|.. Sprite
    FromValue <|.. Collider
    FromValue <|.. Animator
```

## engine: the components' data and animation

Components hold plain values, handles and entities. Each frame, `Sprite`
turns into a render crate `SpriteDraw` at the entity's position, blended
between `PrevTransform` and `Transform`. `Collider`
wraps the collision crate's collider. `Animator` plays a `Clip` from the
`Clips` resource.

```mermaid
classDiagram
    direction LR
    class Transform {
        +position Vec2
        +at(position) Transform
    }
    class PrevTransform {
        +0 Transform
    }
    class Velocity {
        +0 Vec2
    }
    class TimeScale {
        +0 f32
    }
    class Group {
        +0 u16
        +MAIN Group
    }
    class Sprite {
        +texture Handle~Texture~
        +uv Rect
        +size Vec2
        +pivot Vec2
        +rotation f32
        +color Color
        +layer u8
        +sort SortMode
        +flip Flip
        +new(texture, size) Sprite
        +from_atlas(texture, sprite, frame) Option~Sprite~
        +draw(position) SpriteDraw
    }
    class Collider {
        +0 CollisionCollider
        +solid(shape) Collider
        +trigger(shape) Collider
        +from_atlas(sprite, shape, frame) Option~Collider~
    }
    class Player
    class Facing {
        <<enumeration>>
        Down
        Up
        Left
        Right
    }
    class Parent {
        +entity Entity
        +offset Vec2
    }
    class SaveId["scene::SaveId"] {
        +0 u64
    }
    class Animator {
        -clip Handle~Clip~
        -elapsed Duration
        -finished bool
        +new(clip) Animator
        +play(clip)
        +restart()
        +is_finished() bool
    }
    class Clips {
        -clips GenArena
        -names BTreeMap
        +add(clip) Handle~Clip~
        +add_atlas(atlas, pages) Result~Vec~
        +release_atlas(pages) bool
        -reload_atlas(atlas, pages) Option~AtlasReload~, dev
        +get(handle) Option~Clip~
        +find(name) Option~Handle~Clip~~
    }
    class Clip {
        -frames Vec~ClipFrame~
        -ends Vec~Duration~
        -playback Playback
        +new(frames, playback) Clip
        +try_new(frames, playback) Result~Clip~
        +duration() Duration
        +frame_at(elapsed) usize
    }
    class ClipFrame {
        +texture Handle~Texture~
        +uv Rect
        +duration Duration
        +placement Option~Placement~
    }
    class Playback {
        <<enumeration>>
        Loop
        Once
    }
    class CollisionCollider["collision::Collider"]
    class SpriteDraw["render::SpriteDraw"]
    class Texture["render::Texture"]
    class Entity["ecs::Entity"]
    PrevTransform *-- Transform
    Sprite --> Texture : Handle
    Sprite ..> SpriteDraw : draw
    Collider *-- CollisionCollider : wraps
    Parent --> Entity
    Animator --> Clip : Handle
    Clips "1" *-- "0..*" Clip
    Clip "1" *-- "1..*" ClipFrame
    Clip *-- Playback
    ClipFrame --> Texture : Handle
```

## engine: sound

Each frame, `nadir::sound` reads the three sound components and sends the
mixer, through `Audio`, where the listener is, what each emitter plays and
where, and the track of the area the listener is in. `AudioState` keeps
what it sent: an entry for each emitter it started, or warned of, which a
private marker on the entity, `Tracked`, finds in one lookup, and the area
whose track it sent last. None of the three is reflected.

```mermaid
classDiagram
    direction LR
    class AudioListener
    class AudioEmitter {
        +sound Handle~Sound~
        +params PlayParams
        +new(sound, params) AudioEmitter
        +looped(sound) AudioEmitter
    }
    class MusicArea {
        +music Handle~Music~
        +half Vec2
        +crossfade_ms u32
        +new(music, half) MusicArea
    }
    class AudioState {
        -emitters Vec~Entry~
        -area Option
        -failed Vec
        -placed Option~Vec2~
        -listener Vec2
        -range f32
        +music_area() Option~Entity~
    }
    class Entry {
        -entity Entity
        -emitter AudioEmitter
        -voice Option~VoiceId~
        -position Vec2
    }
    class Tracked
    class Audio["audio::Audio"]
    class Sound["audio::Sound"]
    class Music["audio::Music"]
    class PlayParams["audio::PlayParams"]
    class VoiceId["audio::VoiceId"]
    class Entity["ecs::Entity"]
    AudioEmitter --> Sound : Handle
    AudioEmitter *-- PlayParams
    MusicArea --> Music : Handle
    AudioState "1" *-- "0..*" Entry
    Entry --> Entity
    Entry *-- AudioEmitter : as it was sent
    Entry "1" *-- "0..1" VoiceId : none if it did not load
    Tracked ..> Entry : marks the entity of each
    AudioState --> MusicArea : by its entity, the one sent last
    AudioState ..> Audio : the frame system sends through
```

## Error enums across crates

An error enum wraps the error that caused it, from a crate below or from
its own crate (`ClipError` in the facade, `ReflectError` in the scene
crate), so a failure keeps its cause. `ReflectError` is a struct, not an
enum. The boxes list only some variants.

```mermaid
classDiagram
    direction TB
    class EngineError["nadir::Error"] {
        <<enumeration>>
        Platform
        Render
    }
    class LevelError["nadir::LevelError"] {
        <<enumeration>>
        BadName
        Load
        Tileset
        Clips
        UnknownLayer
        Prefab
    }
    class ClipError["nadir::ClipError"] {
        <<enumeration>>
        NoFrames
        TooLong
        NameTaken
    }
    class RenderError {
        <<enumeration>>
        Gfx
        BadConfig
    }
    class GfxError {
        <<enumeration>>
        UnsupportedSurface
        StaleHandle
        Shader
        Present
        OffscreenContext
    }
    class PlatformError {
        <<enumeration>>
        Unsupported
        NoDisplay
        LibraryNotFound
        AudioCallFailed
    }
    class PrefabError {
        <<enumeration>>
        Load
        MissingBase
        Cycle
        UnknownComponent
        Reflect
    }
    class ReflectError {
        +source String
        +path String
        +kind ReflectErrorKind
    }
    class AssetError {
        <<enumeration>>
        BadPath
        NotFound
        Read
        Decode
        Invalid
        MissingContext
    }
    class CodecError {
        <<enumeration>>
        Json
        Qoi
        Kpak
        Level
        Prefab
    }
    EngineError *-- PlatformError : Platform
    EngineError *-- RenderError : Render
    RenderError *-- GfxError : Gfx
    GfxError *-- PlatformError : Present, OffscreenContext
    LevelError *-- AssetError : Load
    LevelError *-- ClipError : Clips
    LevelError *-- PrefabError : Prefab
    PrefabError *-- AssetError : Load
    PrefabError *-- ReflectError : Reflect
    AssetError *-- CodecError : Decode
```

## Sources

The main files these diagrams were drawn from:

- `crates/core/src/handle.rs`, `math/*.rs`, `color.rs`, `time.rs`, `error.rs`
- `crates/ecs/src/world.rs`, `entity.rs`, `sparse.rs`, `commands.rs`,
  `events.rs`, `join.rs`, `schedule.rs`, `system.rs`, `access.rs`,
  `parallel.rs`
- `crates/assets/src/server.rs`, `assets.rs`, `asset.rs`, `source.rs`,
  `workers.rs`, `path.rs`, `error.rs`
- `crates/scene/src/reflect.rs`, `registry.rs`, `prefab.rs`, `level.rs`,
  `builtin.rs`, `macros.rs`
- `crates/codec/src/level.rs`, `prefab.rs`
- `crates/render/src/renderer.rs`, `frame.rs`, `batcher.rs`, `plan.rs`,
  `sort.rs`, `tiles.rs`, `chunks.rs`, `atlas.rs`, `texture.rs`, `view.rs`
- `crates/gfx/src/device.rs`, `types.rs`, `pod.rs`, `gl/mod.rs`
- `crates/platform/src/gpu.rs`, `no_gl.rs`, `linux/x11.rs`, `audio.rs`,
  `linux/alsa.rs`, `windows/wasapi.rs`
- `crates/collision/src/world.rs`, `shape.rs`, `grid.rs`, `hash.rs`,
  `slide.rs`, `sweep.rs`, `trigger.rs`
- `crates/audio/src/lib.rs`, `asset.rs`, `audio.rs`, `mixer.rs`,
  `voice.rs`, `music.rs`, `data.rs`, `params.rs`, `shared.rs`
- `crates/engine/src/app.rs`, `components.rs`, `collisions.rs`,
  `animation.rs`, `level.rs`, `reflected.rs`, `pack.rs`, `sound.rs`,
  `error.rs`, `hot_reload.rs`
