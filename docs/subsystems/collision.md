# Subsystem: `nadir-collision`

Kinematic collision and spatial queries for top-down games, plus
pathfinding (M9.5) and steering (M14.6). It is a pure library: it depends only on `nadir-core`. The
facade wires it to the ECS. There is no rigid-body physics (ADR-0011).

## Shapes and colliders

```rust
pub enum Shape { Aabb { half: Vec2 }, Circle { radius: f32 }, Polygon(ConvexPolygon) }

pub struct Collider {
    pub shape: Shape,
    pub offset: Vec2,          // from entity position (feet pivot)
    pub layer: LayerMask,      // what I am (bitflags, u32)
    pub mask: LayerMask,       // what I collide with / detect
    pub kind: ColliderKind,    // Solid | Trigger
}
```

- `Collider::solid(shape)` and `Collider::trigger(shape)` put the shape on
  every layer, colliding with every layer. Sizes are finite and not
  negative. Other sizes give meaningless results, but nothing panics or
  returns NaN.
- A convex polygon of 3 to 16 points is the third shape (M13.2,
  ADR-0115); "Polygons" below says how it is made, turned and met.
- Shapes that only touch do not overlap. A point on an edge is outside.
- Who meets whom:
  - A solid collider stops a mover whose mask has the collider's layer.
  - Tiles stop a mover whose mask has the grid's layer.
  - Overlap queries match every collider, solid or trigger, whose layer
    is in the query's mask.
  - Casts stop at solids only.
  - A trigger detects any other collider whose layer is in its mask.
- **Tiles** collide through a `TileGrid`: a solid bit per cell, a cell
  size in pixels, and an origin. There are no per-tile colliders.
  - Cells outside the grid are not solid, so a level needs walls round its
    edge.
  - Neighboring cells share their edges exactly (`cell_rect`), so a seam
    between two solid tiles is one line, whatever the cell size and
    origin.
  - The grid has a `layer`, every layer by default (ADR-0021). A level
    loader sets it to the layer its masks call "World".
  - **Per-cell shapes**, M4.3 has full cells only. Half cells (top,
    bottom, left, right) and four corner triangles for diagonal walls are
    in the backlog.

## Broadphase: uniform spatial hash

- `CollisionWorld::rebuild` replaces the colliders from the facade's list
  each tick, and rebuilds the hash. `rebuild_turned` does the same with
  each collider's rotation, which turns its polygon ("Polygons");
  `rebuild` gives every collider rotation 0.
  - Each collider has an index, its place in the list, and an id from the
    caller that lasts across rebuilds.
  - Colliders given one id are one body, such as an entity's `Collider`
    and the parts of its `Hull` (ADR-0117): a move skips every collider
    with the mover's id; the `ignore` of `segment`, the sweeps and
    `nearest` skips every collider with the ignored one's id, and an index
    the world has not got skips nothing; and a trigger never detects a
    collider with its own id. The overlap queries give each collider of a
    body that overlaps.
  - Beside each `Collider`, which a polygon's 16 points make 156 bytes
    long, the world keeps a record of 32 bytes: the layer, the mask, the
    kind, the offset, and the shape, a polygon by where its turned points
    are. Queries, casts, triggers and moves read that record, so their
    loops read no more for each candidate than before polygons came.
  - The buffers are kept, so a steady tick allocates nothing.
- Cell size: 64 px by default (`CollisionWorld::with_cell_size`). Use at
  least twice the typical collider size.
- Storage:
  - an open-addressing table, with keys the `(i32, i32)` cells. A slot is
    live when it belongs to the current build, so clearing is O(1).
  - entries pointing into one flat array, filled with a two-pass counting
    sort (count per cell, prefix sum, scatter). Each entry holds the
    collider's index, its first cell, and the bounds it was hashed with,
    so that `move_and_slide`'s gather can pass over a collider without
    looking it up. The hash also records the widest collider in it, which
    the gather's margin counts (ADR-0026).
- A query reports a collider only from the top-left cell where its cells
  and the query's overlap, so it reports each collider once, with no
  visited set.
- A collider over 1,024 cells, or one whose bounds are not finite, is kept
  aside, and every query visits it.
- A query whose region spans more cells than hold colliders walks the
  cells that do instead, row by row: a query never costs more than the
  colliders' cells, however large or sparse the world.
- `set_position(index, position)` moves a collider between rebuilds
  (ADR-0021).
  - Queries widen their region by the largest such move, up to a quarter
    of a cell.
  - A collider moved further than that is visited by every query until
    the next rebuild.
  - The facade calls it after each move, so that later movers see the new
    position.
- Queries visit colliders in the same order on every run:
  1. those kept aside, by index;
  2. those moved far, in the order they were moved;
  3. the rest by cell, row by row, then by index.
- `CollisionWorld::hash_cells(each)` gives each cell that holds colliders,
  its rect and how many, row by row, as the last rebuild left them, with
  no allocation: the facade's debug drawing (F4) outlines them (M7.12,
  ADR-0064). Colliders kept aside are in no cell.

## Movement: move-and-slide

```rust
pub fn move_and_slide(
    world: &CollisionWorld, self_index: u32, start: Vec2, delta: Vec2, out_contacts: &mut Vec<Contact>,
) -> Vec2 /* resolved position */;
```

1. Move along X, sweeping the collider against the tile grid and the solid
   colliders, and stop where it would start to overlap one. Then do the
   same along Y.
2. A solid stops an axis only if the motion goes toward its center
   (ADR-0021).
   - A mover that starts inside a solid can leave it toward the nearer
     side, but never goes deeper. A polygon's nearer side is the nearer
     end of the mover's path through it along the axis (ADR-0116).
   - An exact touch counts as ahead, so a mover clamped against a wall
     stays put when pushed into it, and leaves freely.
3. A solid that the mover overlaps across the axis by `EPSILON` or less
   does not stop it. So separating the axes does not snag on tile seams or
   corners.
   - A mover no more than `EPSILON` either side of its center, across its
     motion, treats a tile and its solid neighbors as one wall, so it
     cannot slip along the seam between them.
4. If `|delta|` exceeds half the smallest collider dimension, split the
   move into substeps, at most 16, each moving X then Y, so a diagonal
   follows its diagonal. Each axis is swept, so nothing tunnels through a
   thin wall however long the move.
5. A trigger mover is stopped by tiles only.
6. `out_contacts` gets each solid that stopped an axis, once per solid and
   normal: sweep by sweep, and within a sweep the tiles row by row, then
   the colliders, whose order is fixed but not specified.
7. The move asks the spatial hash once (ADR-0026):
   - It gathers the solid colliders on its mask whose bounds overlap the
     box round the collider at both ends of the move, grown by a margin of
     1 px plus 2^-16 of the largest coordinate rounding could involve: the
     box's own plus the widest collider in the hash. Colliders kept aside
     are all gathered.
   - Each sweep then scans the tiles under it, and offers those colliders.
     It takes its contacts from the same pass that finds where it stops.
   - More than 32 solids near the move fall back to a query per sweep, as
     does a mover of negative or not-a-number size. More than 16 that
     would each stop one sweep, anywhere along it, fall back to a second
     pass for its contacts.
   - The moves end where per-sweep queries put them, bit for bit, but for
     two cases:
     - the sign of a zero;
     - where rounding exceeds `EPSILON`: beyond about 2^17 px from the
       origin, or at a hashed solid whose half extent is 2^18 px or more
       (about 2^19 px wide), which cells over 512 px allow. There a
       sweep's own query, widened only by `EPSILON` and the drift, can
       miss a solid that its arithmetic stops at, and the gather finds it
       (backlog).
8. Projectiles use `sweep_aabb`/`sweep_circle` (ray against
   Minkowski-expanded shapes) instead, and report the first hit.

## Triggers

- `Triggers::update(&world)`, each tick, computes the overlapping
  `(trigger, other)` pairs, by id.
- It sorts them, then diffs them against the previous tick's sorted list.
  `entered()` and `exited()` give the pairs that began and ended, which
  the facade sends through ECS events as `TriggerEnter` and `TriggerExit`.
- Because pairs are by id, a pair that keeps overlapping is not reported
  again when the rebuild order changes. A collider that leaves the world
  ends its pairs.
- A trigger never detects a collider with its own id, and two colliders
  of one id in a trigger are one pair (ADR-0117): an entity's hull is
  never in its own trigger, and its parts enter and leave as one.
- `Triggers::update_with(&pool, &world)` gives the same pairs in the same
  order, with the triggers' searches split across a `JobPool`'s workers
  (`core.md`, "Jobs"; M16.2, ADR-0128). It takes the world in an `Arc`,
  and lets go of it before it returns. Fewer than 1,000 triggers, or a
  pool with no workers, are searched on the calling thread. A split loop
  returns values of one size, so each search returns up to 8 colliders and
  how many there were; a trigger that overlaps more is searched again on
  the calling thread.

## The facade's glue

The facade's systems drive the world each tick (ADR-0022):

- `nadir::steering` (first in `Movement`, M14.6, ADR-0126) writes the
  `Velocity` of each entity with a `Steering`, giving one to an entity
  that has none: the velocity its `desired` field wants, turned aside by
  `avoid` from its neighbors and the `Dangers` resource's zones. It reads
  the world as the last tick left it, as a game's `Gameplay` systems do.
  An entity steers from its `Collider`'s center, or else its position,
  with its own body left out of its neighbors. A neighbor whose entity
  has a `Steering` moves on at its `desired`, one with a `Velocity` at
  that, and one with neither stands still; one despawned since is left
  out. No prediction reads a `TimeScale` (M18.1): a slowed ship and its
  neighbors expect it to move at its whole velocity. Every entity's velocity
  is chosen before any is written, so their
  order does not matter, and from 128 entities the job pool's workers
  share the choices (M16.2; `ecs.md`, "The pool in the facade"). It does
  not run while the game is paused.
- `nadir::movement` (after `nadir::steering`) rebuilds the world, with
  `rebuild_turned`, from every entity with a `Transform` and a `Collider`,
  a `Hull` or both, with the entity's generation and index as the id of
  each of its colliders (ADR-0117):
  - in the `Collider` storage's order, each entity's `Collider`, then its
    `Hull`'s parts; then the entities with a `Hull` and no `Collider`, in
    the `Hull` storage's order. An entity's colliders have neighboring
    indices.
  - each turned by its entity's `Transform::rotation`, which turns a
    polygon about its center, the entity's position plus its offset; the
    offset does not turn, and a box stays aligned with the axes (ADR-0106,
    ADR-0115).

  It then moves each entity that has a `Velocity` and a `Collider`, by its
  velocity for a tick of its own time (`TimeScale`, M18.1, ADR-0139), with
  `move_and_slide`, in the collider storage's order, and calls
  `set_position` after each move for the `Collider` and the entity's
  parts, so the movers after it meet its hull where it went. A `Hull`'s
  parts never move their entity: one with a `Velocity` and no `Collider`
  moves freely, and its parts go with it. All of this runs on one thread,
  whatever the job pool, as each mover sees where the ones before it went.
- `nadir::triggers` (in `PostMovement`) first moves every collider to its
  entity's `Transform`, so that moves made after the engine's, by a game or
  by `nadir::parent_offsets`, reach the triggers. Then it sends the pairs
  that began and ended as `TriggerEnter` and `TriggerExit`, naming
  entities. An exit can name an entity despawned since. It uses
  `update_with`, so the job pool's workers share the searches of 1,000
  triggers or more.
- The `Collisions` resource gives the world to systems for queries, with
  `entity(index)`, `part(index)` and `index(entity)`. Until the next
  tick's movement, its colliders are the last tick's: check that an
  entity it gives is alive.
  - `part(index)` is 0 for an entity's `Collider` and `n` for the `n`th
    part of its `Hull`, `Hull::parts()[n - 1]`, so a hit names its entity
    and its part (ADR-0117).
  - `index(entity)` is the index of the entity's first collider, its
    `Collider`'s or else its `Hull`'s first part's. A cast or `nearest`
    that ignores it ignores every collider of the entity.
  - A hit's `point` is in world pixels; `(point - position).rotate(-rotation)`,
    with the entity's `Transform`, gives it in the entity's own frame,
    where a part with no offset has its points.
- Trigger events name entities, not parts: the parts of a hull in a
  trigger are one pair.
- `nadir::navigation` (in `PostMovement`, after `nadir::triggers`) forgets
  the paths of entities despawned, then searches the requests of the
  `Navigation` resource across its own grid, if the game gave it one, or
  else the collision grid, within its budget (M9.5, ADR-0069). A path a
  system asks for in `Gameplay` is searched that tick, so it is there in
  the next tick's `Gameplay` if the budget lasted, the oldest request
  first; a search it did not finish goes on in the next tick.
- **Groups** (M18.4, ADR-0144; `ecs.md`, "Groups"): the world is rebuilt from
  the entities of the groups that run alone, so a battle's ships never meet the
  campaign map's, and no query finds one of them.
  - A rebuild follows the change of a group before the game's first system of
    the tick (`nadir::groups`, in `Input`), at the tick's movement, and before
    its triggers. An entity that the game moves to or from a stopped group is out
    of the world, or back in it, from the next movement on.
  - Each group can have a tile grid of its own. `set_group_grid(group, grid)`
    gives it one, as its level does, and `set_grid` is the main group's. One is
    in use at a time, as `grid()`: that of the lowest-numbered group that
    runs and has one. The others keep theirs, with every cell that the game has
    changed. If two groups that run have one each, the log warns once: the other
    group has no walls until the first stops.
  - A trigger and what it detects wait while one of the two is alive in a stopped
    group. No `TriggerExit` comes as it stops, and no second `TriggerEnter` if
    they still overlap once both run. If they don't, or if the one that was
    stopped is despawned meanwhile, the `TriggerExit` comes then. A `TriggerEnter`
    waits the same way, for two that begin to overlap in a tick in which one of
    them stops after the movement: it comes once both run, if they overlap then.
  - `nadir::navigation` keeps the requests and the paths of a stopped group's
    entities, and searches none of the requests until the group runs. A
    background search that is under way ends at its tick, and its path waits
    with the entity.
- Contacts are not passed on yet.
- A child's solid collider is in its parent's way when the child's layer is
  in the parent's mask, since the parent moves while the child is still
  where the last tick left it.
- A box does not turn with its entity, and a circle needs no turning
  (M13.1, ADR-0106); a polygon turns with it (M13.4, ADR-0117). A
  collider's `offset` is not turned by the entity's rotation, so the
  parts of one outline give their points from the entity's position, with
  no offset, to turn together. A child of a turned parent is still placed
  where its turned offset puts it, so its collider goes there. Colliders
  keep the turn of the rebuild until the next: `nadir::triggers` moves
  them, but does not turn them again.
- Prefabs and saves read and write a polygon as `{"Polygon": {"points":
  [[x, y], ...]}}`, its points clockwise on screen. Reading refuses an
  array of more than 16 points before reading them, and points that
  `ConvexPolygon::new` refuses, naming what is wrong.
- Prefabs and levels give a `Hull` as `{"parts": [<collider>, ...]}`, each
  part as a `Collider` is written, at most 32 (`Hull::MAX_PARTS`): a
  longer array is refused before its parts are read, and a part's mistake
  is named by its index, `parts[1].shape`. A save leaves a `Hull` out, as
  it does a `Collider`; `Hull::new` panics on more than 32 parts.
- F4's collider overlay draws each `Collider` and each `Hull` part, a
  polygon's outline turned by its entity's rotation as the frame draws it.

## Queries

Methods on `CollisionWorld`:

| Query | What it gives |
| :- | :- |
| `point(p, mask, out)` | the colliders containing `p` |
| `aabb(rect, mask, out)` | the colliders overlapping `rect`; an empty rect overlaps nothing |
| `circle(center, radius, mask, out)` | the colliders overlapping the circle |
| `nearest(p, radius, mask, ignore)` | the collider nearest to `p` by distance to its shape (0 inside), within `radius`; of two as near, the lower index |
| `segment(start, end, mask, ignore)` | the first solid along the segment: a line of sight |
| `sweep_aabb(center, half, delta, mask, ignore)`, `sweep_circle(...)` | the first solid the moving shape meets, as a `SweepHit` (obstacle, `t` in 0 to 1, position, normal, the point where they touch, and a polygon's edge) |

- The overlap queries replace the contents of `out` with collider
  indices, in the order above. They meet a polygon by its turned outline
  ("Polygons").
- Casts:
  - Casts step through the tile grid at most one cell at a time, only
    over the part of the cast that crosses the grid, in at most twice the
    grid's width plus height, plus 2, steps. They stop after the first step
    whose span holds the earliest hit found so far. They test colliders
    under the whole cast.
  - Casts share `move_and_slide`'s tolerance (ADR-0021):
    - A cast running exactly along an axis grazes a solid it overlaps
      across the motion by `EPSILON` or less.
    - A cast passing within `EPSILON` of a circle's surface, or of a
      rounded corner's, grazes it.
    - So a cast along the wall a mover rests against passes, as the move
      would. One along the seam between two solid tiles, or within
      `EPSILON` of it, is stopped.
  - The circle maths works from the point of the cast nearest the center,
    so casts thousands of pixels long keep their precision, and motions
    too long to square still give unit normals.
  - A cast that starts inside a shape stops at once if it moves toward the
    shape's center, and passes through otherwise. A polygon's center, for
    this, is the middle of the cast's path through it ("Polygons").
  - Of two hits at the same time, a tile comes before a collider, then the
    first tile row by row, or the lower index.
  - A cast from an entity should pass its own collider as `ignore`.
  - A cast meets a polygon by its outline, as turned at the rebuild
    ("Polygons").
  - `SweepHit` is `#[non_exhaustive]` (ADR-0116): the casts make it, and
    a pattern names the fields it reads with `..` after them.

Used by AI vision, area-of-effect attacks, interaction prompts and mouse
picking.

## Pathfinding

As built in M9.5 (ADR-0069; `crates/collision/src/path.rs` and
`flow.rs`):

- **A\*** on the tile grid (`Pathfinder`):
  - 8-connected: a step to a cell beside costs `STRAIGHT_COST`, 1,000, one
    to a corner `DIAGONAL_COST`, 1,414, thousandths of a cell; the octile
    heuristic counts in the same units, so the paths are the shortest by
    that measure, with exact lengths.
  - Corners can't be cut through solid cells: a step to a corner needs
    both cells beside it open. Paths cross only cells in the grid and not
    solid.
  - `std::collections::BinaryHeap` of (estimate, heuristic, index), the
    nearer the goal first of two equal estimates, then the lower index, so
    every run finds the same path; and a reused node arena of three `u32`s
    a cell, stamped with each search's number so that nothing is cleared.
  - `find_cells(grid, start, goal, limit, out)` gives the cells and the
    length, or `None` if an end is not open or the goal cannot be reached
    within `limit` expansions. `expansions()` says how many it took.
  - Lengths are `u32`s of thousandths: a path longer than 4,294,967
    cells is not found.
  - Its memory is kept: once the arena and the heap have grown to fit the
    largest search yet, a search allocates nothing.
  - `find(grid, request, limit, out)` takes a `PathRequest`: from and to
    points, and the `clearance` of the agent's box. An end in a solid cell
    uses the open cell of the eight around it nearest the point. The path
    is smoothed by string-pulling with the grid's line of sight, over the
    centers of all its cells, each leg at most 16 cells long: `out` gets
    `from`, the centers of the cells where it turns (and one every 16 cells
    of a straight run, and each cell's own where the box sees past none),
    and `to`. Smoothing costs about 16 cells of line of sight a cell of
    the path.
  - `line_of_sight(grid, from, to, clearance)`: whether the box, moving in
    a straight line, comes no nearer than `EPSILON` to a solid cell, edges
    and corners included, walking the cells under its path column by
    column. Lines along a seam between two solid cells, or through the
    corner where two meet, are stopped. It is the same both ways: its
    arithmetic is in `f64` from the end nearer the grid, widened by a bound
    on its rounding, so that far from the grid it errs toward no sight.
- **Budget** (`PathQueue<K>`): requests by key, searched in the queue's
  order, at most `budget` expansions an update (1,024 by default, about
  0.2 ms) spread across them, a search not finished going on in the next
  update, and at most `limit` (65,536) in one search. The update that ends
  a search smooths its path too, which the budget does not count.
  - A new request for a key replaces the old one in its place in the
    queue; one being searched, if it asks for other ends, goes to the back
    to start again there, so that an agent asking again and again holds up
    no one but itself. The last path stays until the new one comes.
  - A search under way starts again when its grid changes: another size,
    or a cell set since it began (each `TileGrid` edit takes a new stamp).
  - `update_where(grid, ready)` passes over the keys that `ready` says no
    to, which keep their order and their last paths: an agent that sleeps
    holds up no one. Its search, if it was under way, goes on once it is
    ready, or starts again if another was searched meanwhile.
  - The facade's `Navigation` is one, keyed by entity, which searches a
    grid of its own when the game gives it one (`set_grid`).
- **In the background** (M16.3, ADR-0128): a game that inserts
  `Navigation::in_background(ticks)` has each request searched whole by a
  background job (`ecs.md`, "Background jobs") instead of by the queue.
  - The path comes `ticks` ticks after the tick that asked, at its start,
    before the game's first system. The queue's budget doesn't count; its
    `limit` does.
  - The search crosses the grid as it was when it began, which the
    searches share as a copy: a cell set since does not start it again,
    unlike the queue's.
  - A request for other ends while one is searched gives that search up
    and starts again from its own tick, so an agent that asks for new ends
    more often than every `ticks` ticks gets no path. The last path stays
    until the new one comes.
  - Each thread that searches keeps a `Pathfinder`, 12 bytes for each cell
    of the largest grid it searched.
- **Flow fields** (`FlowField`), for many agents heading to one goal:
  - a Dijkstra integration field from the goal's cell over A*'s steps;
  - a direction field from it: toward the neighbor that leads to the goal
    soonest, the first in A*'s order of two as soon;
  - `update(grid, goal, tick)` recomputes it when the goal moves to
    another cell, at most once every `EVERY`, 10, ticks, and at once for a
    grid of another size or place, or with a cell set since.
- What they see is a grid's tiles: colliders, such as a tree's trunk, are
  not in the way of a path. An agent walking one slides along a collider
  it meets at an angle, and stops at one it meets head-on. A game whose
  props stand in the way gives `Navigation`, and its flow fields, a grid
  with the props' cells solid, as the sandbox does. An agent wider than a
  cell does not fit every path A* finds.

## Polygons

Built in M13.2, M13.3 and M13.4 as described here: the shape, its checks,
its rotation and the overlap queries (ADR-0115), casts and moves against
polygons (ADR-0116), and outlines of several parts on one entity, turned
with it (ADR-0117). The reasoning is in `docs/space-fleet-games.md`, G2. Boxes and circles stay as they
are, and boxes stay axis-aligned when their entity turns (M13.1, "The
facade's glue"): movement keeps using them, and polygons are for exact
hits, as a hull's outline with a circle round it for the first, cheap
test.

```rust
pub enum Shape { Aabb { half: Vec2 }, Circle { radius: f32 }, Polygon(ConvexPolygon) }
pub struct ConvexPolygon { len: u8, points: [Vec2; 16] } // local space, fixed size, Copy
impl ConvexPolygon {
    pub const MAX_POINTS: usize = 16;
    pub fn new(points: &[Vec2]) -> Result<Self, ShapeError>;
    pub fn points(&self) -> &[Vec2]; // clockwise on screen
}
#[non_exhaustive]
pub enum ShapeError {
    TooFewPoints { count: usize },
    TooManyPoints { count: usize },
    NotFinite { index: usize },
    NoArea,
    NotConvex,
}
impl CollisionWorld {
    pub fn rebuild_turned(
        &mut self,
        colliders: impl IntoIterator<Item = (u64, Vec2, f32, Collider)>,
    );
}
```

- **The points.** `ConvexPolygon::new` checks, in this order, and
  refuses each with its own `ShapeError`:
  - fewer than 3 points (`TooFewPoints`), or more than 16
    (`TooManyPoints`);
  - a point that is not finite (`NotFinite`, with the first such index);
  - points all on one line, with no area between them (`NoArea`);
  - points that are not convex (`NotConvex`): a corner that turns the
    other way from the rest, or not at all, as at a repeated point or a
    point in the middle of an edge; or an outline that goes round more
    than once, as a star's or a bow tie's does.

  The last two are `nadir_core::math::convex_winding`'s since M17.3
  (ADR-0135), so that the cook and the atlas file's reader, which cannot
  depend on this crate, refuse the outlines it would. It works in `f64`,
  from the first point, where the products of the points' `f32` coordinates
  are exact and nothing overflows. Points given counterclockwise on screen
  are kept in the reverse order, so `points()` always runs clockwise on
  screen, with +Y down.
- **The size.** The points are kept in the shape, so a `Shape` is 136
  bytes and a `Collider` 156, boxes and circles too: before M13.2 a
  `Collider` was 32 bytes. Both stay `Copy`. The world's queries read a
  record of 32 bytes instead ("Broadphase"), but copying colliders, into
  the world at each rebuild and in the facade's component storage, costs
  more: M13.2's roadmap note has the timings.
- **The rotation.** `rebuild_turned` takes each collider's rotation, in
  radians, clockwise on screen, and turns a polygon about the collider's
  center, its entity's position plus its `offset`. The offset does not
  turn (ADR-0106), and boxes and circles ignore the rotation. Each
  polygon is turned once, at the rebuild, with `nadir_core::math::sin_cos`
  (ADR-0106), which gives the same bits on every system, into a buffer
  the world keeps: the box round the turned points, then the points. The
  hash stores that box. `set_position` moves a polygon without turning it
  again, and `collider(index)` gives the collider as it was given, not
  turned. A rotation that is not finite gives meaningless results, but
  nothing panics.
- **Overlaps.** `point`, `aabb`, `circle`, `nearest` and the triggers meet
  a polygon by its turned outline, with the separating axis test: two
  convex shapes don't overlap exactly when a line along one of their
  edges' normals, or a box's axis, separates them.
  - A polygon and a box or another polygon overlap when no such axis
    separates them; a polygon and a circle when the circle's center is
    inside the polygon or nearer its outline than the radius.
  - There is no tolerance, as for boxes and circles: shapes that only
    touch do not overlap, and a point on an edge is outside.
  - `nearest` measures to the outline, 0 inside.
  - Results come in the same order as for other shapes, by index.
- **The bounds.** `Shape::half_extents` of a polygon is half the square
  that holds it at every rotation: its farthest point from its center,
  grown by 2^-20 of itself, so that a point that rounding moves as it
  turns stays inside. `Collider::bounds` is that square.
- **Casts.** `segment` and the sweeps meet a polygon by its outline, as
  turned at the rebuild (ADR-0116). The cast's line is clipped against
  the polygon grown by the moving shape, its Minkowski sum (every point
  where the moving shape's center would make the two overlap):
  - It is cut by each edge moved out along its normal (the Cyrus–Beck
    algorithm). A box, a segment's being of no size, moves an edge out
    by its reach along the edge's normal, and adds its own four sides at
    the polygon's farthest points along the axes. A circle moves each
    edge out by its radius, with a round corner of the radius at each
    point: the grown polygon is convex, so a line that crosses an edge's
    line beyond the edge's end enters it only through that corner's arc.
  - It works along the cast's direction, in pixels, from the polygon's
    center, so long or far casts keep their precision.
  - As for other shapes, a cast grazes by `EPSILON`: a line along an
    edge, or along a box's side, misses unless it is more than `EPSILON`
    inside it; one through one round corner alone misses unless it
    passes more than `EPSILON` inside the corner's circle.
  - A cast that starts inside a polygon stops at once if the middle of
    its line's path through the grown polygon is ahead, and leaves
    otherwise: toward the nearer side along its motion.
- **The hit** gives `t`, the position and the normal as for other
  shapes, and:
  - `normal`: the edge's, a round corner's (from the corner to the
    circle's center), or, where a box's side meets the polygon's
    farthest point, the side's.
  - `point`, where the two touch: for a circle, its center less the
    normal times its radius. For a box, where the polygon's points
    farthest along the normal meet the box's corners farthest the other
    way, any within `EPSILON` of the farthest counting as farthest too:
    the one point or corner if either side has one, or else the middle
    of where an edge and a side meet along each other.
  - `edge`, as `ConvexPolygon::points` numbers the point it starts from:
    the edge the cast enters by. At a point, a round corner, or where a
    box's side meets the polygon's farthest point, it is the one of the
    two edges there whose outward normal is nearer the hit's normal, the
    one that starts there if they are as near.
  - For tiles, boxes and circles, `edge` is `None`, and `point` is the
    middle of the stretch where two sides touch, or the circle's point
    facing the other shape. A cast that starts inside what it meets and
    stops at once gives its position as `point`, and no edge.
- **Moves.** A polygon stops the boxes and circles that `move_and_slide`
  moves, axis by axis (ADR-0021, ADR-0116):
  - The check across the motion stays as for a box: a polygon whose box,
    as turned at the rebuild, the mover overlaps across the motion by
    `EPSILON` or less does not stop it.
  - Along the motion, the line through the mover's center is clipped as
    a cast's is, with no tolerance: the polygon stops the axis where the
    mover would start to overlap it. A push straight into a slanted edge
    stops; a diagonal push along one goes in steps, one each substep,
    and never sinks in.
  - A mover inside a polygon leaves toward the nearer end of its path
    through it along the axis, the middle of that path standing for the
    polygon's center. For a polygon, that is not always the way the
    overlap shrinks fastest, so an overlap can grow before it shrinks.
  - Tiles, boxes and circles stop moves exactly as before, bit for bit.
  - A polygon is never moved exactly by `move_and_slide`: one that moves
    is the square of its `half_extents`, so it stops early, in the
    corners of its square (ADR-0116).
- Left out: sweeps of a polygon that turns. Casts and moves meet a
  polygon as it was turned at the rebuild.
- **Outlines of several parts** (M13.4, ADR-0117). A concave outline,
  such as an L-shaped hull, is several convex parts on one entity, in the
  facade's `Hull` component beside its `Collider`: each part a collider of
  its own, with the entity's id. The world takes colliders of one id for
  one body ("Broadphase"), so a hull never stops its own entity's moves,
  never sets off its own triggers, and is skipped whole by a cast that
  ignores the entity. A hit gives the index of the part it met, which
  the facade turns into the entity and the part number ("The facade's
  glue"); an entity's parts have neighboring indices, so results by index
  give them in part order.
- Polygons share the other shapes' `EPSILON` in casts and moves, and the
  bounds on rounding far from the origin ("Far from the origin").

## Steering

Built in M14.6 (ADR-0126, from `docs/space-fleet-games.md`, G7): agents
that keep clear of each other and of danger zones as they move. A game's
AI picks the velocity each agent wants, and avoidance turns it aside from
what is in its way; the engine only avoids.

```rust
// Behaviors: each gives a desired velocity, in pixels a second.
pub fn seek(position: Vec2, target: Vec2, speed: f32) -> Vec2;
pub fn flee(position: Vec2, threat: Vec2, speed: f32) -> Vec2;
pub fn arrive(position: Vec2, target: Vec2, speed: f32, arrival: Arrival) -> Vec2;
pub fn orbit(position: Vec2, center: Vec2, radius: f32, speed: f32, turn: Turn) -> Vec2;
pub fn follow_path(position: Vec2, path: &[Vec2], next: &mut usize,
                   speed: f32, arrival: Arrival) -> Vec2;
pub fn pursue(position: Vec2, speed: f32, target_position: Vec2, target_velocity: Vec2) -> Vec2;
pub fn intercept_point(from: Vec2, speed: f32, target_position: Vec2,
                       target_velocity: Vec2) -> Option<Vec2>;

// Avoidance.
pub struct Agent { pub position: Vec2, pub velocity: Vec2, pub radius: f32,
                   pub horizon: f32, pub mask: LayerMask }
pub struct Neighbor { pub position: Vec2, pub velocity: Vec2, pub radius: f32 }
pub struct Danger { pub center: Vec2, pub radius: f32, pub velocity: Vec2,
                    pub weight: f32, pub layer: LayerMask }
pub fn neighbors(world: &CollisionWorld, agent: &Agent, desired: Vec2,
                 ignore: Option<u32>, out: &mut Vec<u32>);
pub fn avoid(agent: &Agent, desired: Vec2, neighbors: &[Neighbor], dangers: &[Danger]) -> Vec2;
```

- **Behaviors.** `arrive` slows in step with the distance left inside
  `Arrival::slowing`, and stands still within `Arrival::tolerance`: with a
  slowing radius of at least one tick's travel, it never passes its
  target. `orbit` goes round a ring, heading back onto it in step with how
  far off it is; `follow_path` heads for a path's points in turn, passing
  one once it is within the tolerance or has crossed the line through it
  square to its leg, and arrives at the last. `pursue` heads for the
  `intercept_point`, the place a target moving at a constant velocity
  will be when a shot or ship from `from` at `speed` gets there, the
  earliest such time, or `None` if it never can be caught.
- **Neighbors.** `neighbors` gives the solid colliders that a `circle`
  query finds within the agent's radius plus twice as far as it goes in
  its horizon (enough for one coming head on as fast), on a layer of the
  agent's mask, its own body left out: at most `MAX_NEIGHBORS` (8), the
  nearest first by the gap to the circle round each, ties to the lower
  index. `Neighbor::of` makes one of a collider: its shape's center, and
  the radius of the circle that holds it.
- **Avoidance by sampling.** `avoid` tries `DIRECTIONS` (16) velocities of
  the desired speed: the desired one, then turned by 1, -1, 2, -2, … 7,
  -7 and 8 sixteenths of a turn, positive clockwise on screen. Each
  scores `|v - desired| / speed + 0.5 × |v - velocity| / speed`, plus 0.15
  if it turns counterclockwise, plus `4 × (urgency + Σ weight × urgency
  of each danger)`. A meeting `t` seconds away, when the two circles first
  touch, each moving on at its velocity, has an urgency of
  `1 - t / horizon` within the horizon; the neighbors' is the earliest
  meeting's. The lowest score wins, the first tried of equal ones.
  - Free of meetings, `desired` always wins: turning costs more than it
    saves, so the others are not tried.
  - The second term keeps an agent on the side it chose while it passes;
    the third, keeping right, makes two agents that see each other alike
    pass on opposite sides.
  - A winner that turns away from a meeting is narrowed: halved 6 times
    toward the desired direction, keeping the smallest turn that meets
    nothing, so an agent skirts what is in its way.
- **Who moves how.** A caller gives each neighbor the velocity it is
  expected to keep. For one that steers too, that is the velocity it
  wants this tick, not the one it last chose, so neither of two agents
  reacts to the other's dodges: each takes the whole avoiding, and they
  pass a little wider than they need. Plain sampling, which moved a
  steering neighbor on at its last velocity, and reciprocal sampling,
  where each takes half, switched direction tick after tick in tests of
  head-on pairs (ADR-0126).
- **Dangers.** A `Danger` is a circle, which may move at its velocity,
  with a weight (1 counts as much as a neighbor) and a layer. An agent
  heeds the dangers on a layer of its mask whose weight is above 0.
- **Limits.** Only directions at the desired speed are tried: an agent
  never slows to let another by, and in a crowd converging on one place,
  where every direction meets someone, the least urgent wins and agents
  may overlap: by up to 8.6 px in the prototype's crowds of 6 to 12
  agents crossing a circle to its far side (ADR-0126), and by 6.2 px in
  `tests/steering.rs`'s crowd of 12. Tiles are not neighbors.
- **Determinism.** The functions use `+`, `-`, `*`, `/`, `sqrt` and
  comparisons, and turn by constants, so each gives the same bits on every
  system (ADR-0025, ADR-0106).
- **In the facade.** A `Steering` component (`desired`, `radius`, `mask`,
  `horizon`), the `Dangers` resource, and `nadir::steering` before
  `nadir::movement` ("The facade's glue"); F4's overlay "Steering" draws
  each agent's desired and chosen velocities and the danger zones.

## Graphs

Not built: M18.5 will build it (ADR-0104), from
`docs/space-fleet-games.md`, G6: routes across a map of places joined by
links, such as star systems, rooms or roads.

```rust
// Planned, not built.
pub struct Graph { /* nodes with a position; directed edges with a cost and a mask */ }
impl GraphPathfinder {
    pub fn find(&mut self, graph: &Graph, from: NodeId, to: NodeId, allowed: u32,
                limit: u32, out: &mut Vec<NodeId>) -> Option<u32>; // the path's cost
}
```

- Costs will be whole numbers, as the grid's are, so lengths are exact
  and every run finds the same path. The estimate will be the straight
  distance times the cheapest cost per unit of distance, which never
  overestimates; with no positions it is 0, which makes the search
  Dijkstra's.
- An edge whose mask has a bit outside `allowed` is closed; a cost
  callback can change an edge's cost or close it for one search.
- Ties break toward the lower index, and the node arena is reused, so a
  warm search allocates nothing. `PathQueue` will take either kind of
  search, so `Navigation` budgets graph searches too.

## Far from the origin

Not built: M19.6 will build it (ADR-0104), from
`docs/space-fleet-games.md`, G22. Today `CollisionWorld::candidates`
widens a query only by the drift, so a query can miss a collider by a
rounding step, and past about 2^17 px from the origin by more than
`EPSILON`. M19.6 will widen queries by a few `f32` steps of the moved
collider's coordinates and of the widest collider in the hash, and this
spec will say how far from the origin queries stay exact. Past that, a
game gives each mode its own scale, such as a campaign map whose units
aren't a battle's pixels, rather than one world.

## Invariants

- A collider that starts overlapping no solid ends `move_and_slide`
  overlapping none by more than `EPSILON` (0.01 px), give or take one f32
  step at its position. That step is under 0.002 px within ±16,384 px of
  the origin, and under 0.008 px within ±65,536 px; a test checks both.
- No function returns NaN for finite input. Zero-length deltas are a no-op.
- A cast meets no polygon it would go into by more than twice `EPSILON`
  before its hit, and hits a polygon where the two first touch, give or
  take that; its `point` is on both outlines, and its `edge` holds the
  point.
- A `ConvexPolygon` holds 3 to 16 finite points, clockwise on screen,
  with every corner turning the same way and the outline going round
  once; `new` refuses anything else with the first `ShapeError` in its
  order.
- A turned polygon is inside its collider's `bounds`, the square of its
  `half_extents`, at every rotation.
- Colliders of one id are one body: no move, cast that ignores one of
  them, or trigger meets another of them.
- Results don't depend on hash-map iteration order.
- Steering: two agents head on or crossing, starting apart, never
  overlap, whether they move between ticks or at them, and both arrive;
  `arrive` never passes its target while its slowing radius is at least a
  tick's travel; `avoid` keeps the desired speed; `neighbors` gives the
  nearest solids on the mask, its own body left out, at most 8.

## Tests

- **Property tests**, in `crates/collision/tests/`:
  - random solids plus random moves (`slide.rs`): no penetration, no NaN,
    position changes only along unobstructed components. Also:
    - the move goes all the way when nothing is under its swept box;
    - an axis that falls short has a contact, flush against what stopped
      it;
    - layers, masks and trigger movers are honored.
  - the queries and casts against brute force, with colliders moved since
    the rebuild (`queries.rs`). Casts are checked by sampling overlaps
    along them, apart from the ray maths.
  - trigger enter/exit pairing (`triggers.rs`): each tick's `entered` and
    `exited` equal the brute-force diff, as colliders move, leave and
    arrive in a shuffled order. Every enter eventually has an exit when
    the shapes separate.
  - the triggers' searches split across a pool (`src/trigger.rs`): over 12
    ticks of 1,000 moving triggers among as many solids, `update_with`
    gives `update`'s pairs with 0, 1 and 4 workers, some triggers
    overlapping more colliders than a split loop returns; triggers over
    7, 8, 9 and 24 colliders keep every pair; and 999 triggers are not
    split.
  - polygons (`polygons.rs`): the overlap queries, `nearest` and the
    triggers against an `f64` check that samples a grid of up to 41 × 41
    points over where each pair's boxes meet, for random convex polygons
    of 3 to 16 points among boxes and circles, turned by 0, by sixteenths
    of a turn, by up to ±1000 radians or by up to two turns either way,
    some moved since the rebuild, in hash cells of 4, 16 and 64 px, half
    the cases near the origin and half 16,000 or 60,000 px from it. A
    collider that a sample shows inside both shapes by more than a margin
    must be found, and one that no sample shows within a grid step and
    the margin of both must not be. The margin is 10^-3 px, plus an `f32`
    step at the case's coordinates (2^-23 of them), as a query may be off
    by a rounding step there. A seven-point hull turned through a full
    turn, a degree at a time, near the origin and 60,000 px from it, meets
    a box, a circle and another polygon as the sampling says, and each at
    some angles but not all.
  - casts among polygons (`polygons.rs`): 3,600 segments, box and circle
    sweeps among turned polygons, slivers 0.02 to 0.5 px across, boxes
    and circles, against an `f64` oracle that finds when the shapes first
    touch apart from the crate's clipping: the times a corner of one
    crosses an edge of the other, or a center crosses an edge moved out
    or a round corner. No solid the cast would go into by more than
    twice `EPSILON` is met before the hit, or missed; the hit is when
    they first touch; its normal parts the two shapes, and is the
    oracle's where the outline there has one; its point is on both
    outlines; and its edge holds the point, and faces the normal at
    least as nearly as the other edge at a point. Some casts are 3,000
    px long, and some are 16,000 or 60,000 px from the origin.
  - moves among polygons (`polygons.rs`): 1,500 random moves of boxes
    and circles, as `slide.rs` checks them: no end more than `EPSILON`
    inside a polygon, the whole move when nothing is in the way, and a
    contact flush against what stopped each axis.
- **Scenarios** (`slide.rs`, `queries.rs`, and unit tests in `src/`):
  - sliding along a wall of tiles never stops at seams: 1 px and 16 px
    tiles, box and circle movers, sizes, offsets and origins that round;
  - a 45° approach into an inside corner settles without jitter, against
    both walls;
  - a fast projectile doesn't tunnel through a 1-px wall: collider and
    tiles, sweeps, segment and `move_and_slide`; nor through a polygon
    0.05 px across, turned through a full turn, from 4,000 px away;
  - each edge of a turned octagon, and each of its corners from either
    side, gives its own normal, point and edge; so does a box's side
    meeting its farthest point each way;
  - a cast or a move that starts inside a polygon leaves toward the
    nearer side, and stops at once going the other way; one that grazes
    a polygon's edge or corner by `EPSILON` or less passes;
  - a diagonal follows its substeps, counted from the smallest
    dimension, past a corner;
  - a mover leaves what it touches or starts in, but goes no deeper, and
    two movers on the same spot can part;
  - the tolerance across the motion is `EPSILON`, for moves and casts:
    0.008 px passes, 0.015 px stops;
  - contacts are only what stopped the move;
  - thin movers on a seam, and past the ends of a wall;
  - a line along a seam inside a wall is stopped, and one along its face
    passes, both ways, at cell sizes and origins that round;
  - casts along a collider's edge or past its corner graze it, and circle
    casts along what they rest against pass;
  - long casts, and motions too long to square, meet what they pass
    through;
  - the query order: kept aside, moved far, by cell; and the tie rules;
  - extreme values: a rect as wide as f32 allows keeps the colliders'
    precision; a collider over the whole f32 range neither overflows nor
    hangs the hash; the last cell there is has a rect; a cast from inside
    with a motion too long to square still finds its way;
  - far from the origin, the overlap bound holds to within one f32 step;
  - the gather's limits (ADR-0026):
    - a solid too big for the hash stops a mover;
    - a move with 31 to 41 solids near it meets the one that stops it,
      last in the hash's order;
    - a sweep stopped by 15 to 20 solids at once has each for a contact;
    - a solid that would stop a sweep exactly `EPSILON` further on is a
      contact, both ways.
- Polygons, unit tests in `src/polygon.rs`, `src/world.rs`,
  `src/trigger.rs` and `src/tests.rs`: each refusal of
  `ConvexPolygon::new` with its exact error, and 3 to 16 points
  accepted; counterclockwise points kept clockwise; touching is not
  overlapping, against boxes, circles and polygons; the turn about the
  center, with the offset not turned, in the hash's cells and the
  queries; `rebuild` as `rebuild_turned` by nothing; a turned blade
  detected by its outline; casts and moves meeting a triangle's outline
  exactly, at an edge, a point and a round corner, with the point and
  the edge each gives, turned and not; and a polygon moving as its
  square.
- Bodies of several colliders (`src/tests.rs`, `src/trigger.rs`, ADR-0117):
  a move passes through colliders with its own id and stops at others,
  with the gather and with a query per sweep; casts and `nearest` that
  ignore any collider of a body skip all of it, and an index the world
  has not got skips nothing; the overlap queries give each collider of a
  body; a trigger never detects its own body, and two parts in it are one
  pair.
- The facade's hulls (`crates/engine/src/glue.rs`, ADR-0117): a hit on an
  L-shaped hull, turned, names its entity and part, its edge, and its
  point, which the inverse of the entity's transform puts on the part's
  own outline, in the notch too; a polygon `Collider` turns with its
  entity; an entity's own hull never stops it and goes where it went for
  the movers after it, and for a game's system before the triggers; a
  hull with no `Collider` moves freely; a cast that ignores an entity
  skips its whole hull; a hull in a trigger is one pair; a prefab's
  polygon `Collider` and `Hull` spawn and collide, turned.
  `crates/engine/src/reflected.rs` reads and writes a `Hull` and names
  each mistake, and `debug_ui.rs` checks F4's turned outlines.
- The shortcuts change no move (`src/tests.rs`, ADR-0026).
  - The test makes 15,000 random moves among tiles, crowds, turned
    polygons, colliders moved since the rebuild or to no number, negative
    sizes, zero-width
    walls at ±0, and colliders too big for the hash, up to 4e20 px across.
  - With first-pass contacts, the gather gives the contacts of a second
    pass, in order.
  - Against a query per sweep, it ends at the same bits, a zero of either
    sign counting as one, with the same contacts.
  - Colliders in the hash, and movers other than those giants, stay within
    ±131,072 px.
  - It counts that moves fell back and sweeps took a second pass.
  - Giants stop moves as the sweeps have them, whether kept aside or
    hashed: in cells of 1e8 px, or in one saturated cell of 1e-6 px.
  - A solid whose edge rounds onto the gather's region still stops a move.
- A steady tick keeps every buffer's capacity, and a lighter tick after a
  heavier one keeps the heavier one's (`src/tests.rs`); so does a steady
  tick of 1,000 colliders, most of them polygons turned at each rebuild,
  half of those triggers. The facade's
  allocation counter counts 0 allocations in a steady tick of 5,000
  colliding entities, with triggers, entities spawned and despawned, and
  200 turned entities with a hull of two triangles (`steady_ticks` in
  `crates/engine/src/glue.rs`, feature `dev`), and in
  ticks of casts and moves among 600 turned polygons
  (`crates/engine/tests/allocations.rs`).
- **A\*** (`tests/paths.rs`, M9.5), against an oracle written apart from
  the crate, a Dijkstra that scans for its nearest cell:
  - optimal-length tests on small handcrafted grids, and on 300 random
    ones, whose paths are steps a search may take;
  - no corner cutting;
  - an unreachable goal returns `None` within budget: once every cell it
    can reach is expanded, or at the limit;
  - the queue spends its budget across requests, the oldest first, a
    search spread over updates costing what it costs alone; a new request
    replaces the old in its place, one being searched for other ends goes
    to the back, and the old path stays till the new one comes; an agent
    asking again and again holds up no one; the same request carries the
    search on; a search starts again when a cell it expanded is set solid;
    a cancel or a freed slot gives no key another's path; a budget of 0
    finishes nothing; the keys that are not ready are passed over and keep
    their order, and a search put off goes on, or starts again if another was
    searched meanwhile (M18.4);
  - ends in solid cells and the nearest open neighbor, by each cell's
    nearest point, the first of two as near;
  - smoothing: each leg in sight for the box, the cells' own steps at
    either end when it sees past none, a point every 16 cells of a run;
  - the line of sight against seams, corners and faces within `EPSILON`,
    a clearance below 0 or not a number, the same both ways, and ends as
    far as 3e38 px;
  - flow fields' costs are the oracle's, and each step goes down the field
    by its own cost; the goal followed at most once every 10 ticks, and a
    grid moved or edited at once; a point off the field has no way.
  - A steady tick of requests keeps every buffer of the queue
    (`src/path.rs`).
- **Steering** (`tests/steering.rs`, M14.6, ADR-0126):
  - 2,000 random head-on pairs and 1,000 random crossings, of 4 to 16 px
    at 40 to 200 px/s with horizons of 0.5 to 2 s, driven tick by tick as
    the facade drives them: the closest the two circles come, within a
    tick too, is never under their radii less 10^-3 px; each agent
    changes direction by more than about 11.5° at most 10 times (7 when
    the tests were written); and both arrive. The same for an agent
    passing a rock and a cart that crosses its way.
  - `arrive` over 500 random cases, never further from its target, never
    past it, and stopped within its tolerance; `orbit` settling on its
    ring each way round; `follow_path` passing every corner within a tick
    of travel and arriving at the last; `pursue` meeting a slower target
    where and when `intercept_point` said; `intercept_point` against an
    `f64` oracle in 20,000 cases.
  - Dangers turn an agent aside by their weight and layer, a moving one
    too, and one of weight 3 wins over a neighbor; only the first 8
    neighbors count; `neighbors` against a search of every collider,
    with ties by index; no function gives NaN for finite input.
  - A crowd of 12 swapping places across a ring, through a collision
    world rebuilt each tick, ends at the same bits on every run, pinned by
    a hash, and every agent arrives.
  - The facade (`crates/engine/src/steering/tests.rs`): two ships pass
    head on through `App::update` and arrive; a neighbor that steers is
    predicted by its `desired`, one that does not by its `Velocity`, and
    one despawned not at all; its own colliders, a hull's tail too, are
    not its neighbors; dangers; a desired velocity of zero stops
    an entity; nothing steers while paused; the same world hashes every
    run; and a steady tick of 40 steering ships allocates nothing
    (feature `dev`). `debug_ui.rs` checks F4's arrows and circles.
  - With workers (M16.2): 300 ships among drifting, still and despawned
    neighbors, hulls and danger zones choose the same velocities, to the
    bit, with 0, 1 and 4 workers, and 127 ships are not shared.
    `crates/engine/tests/threads.rs` runs 5,000 ships, a quarter of them
    triggers, for 600 ticks: the world hashes and the trigger events, in
    order, are the same with 0, 1 and 4 workers.
- **Benchmarks** (`cargo xtask bench collision`):
  - `collision_hash_5k`: rebuild plus 5k overlap queries;
  - `collision_polygons_5k`: the same for 5,000 convex polygons of 3 to 8
    points, each turned anywhere in a full turn, rebuilt with
    `rebuild_turned`;
  - `collision_slide_5k`: 5,000 `move_and_slide` calls, a crowd among 16 px
    tiles, one in five solid; about one move in four is stopped (ADR-0021);
  - `facade_tick_5k` (`cargo xtask bench facade`): the same crowd as
    entities, a tenth of them triggers, through a whole tick of the facade,
    after 60 ticks have jammed it: most moves are stopped (ADR-0022);
  - `facade_steer_5k` (`cargo xtask bench facade`, M16.2): a whole tick of
    the facade for 5,000 ships that steer round each other and 4 danger
    zones, as crowded as `steering_1k`'s; and `facade_tick_5k_pool` and
    `facade_steer_5k_pool`, the two ticks with a worker for each core but
    one; `facade_tick_5k_search` (M16.3) is `facade_tick_5k_pool`'s tick
    while a worker runs `astar_256`'s search in the background;
  - `astar_256` (`cargo xtask bench astar`, M9.5): A* from corner to
    corner of 256 × 256 cells, 30% solid, smoothed for a 10 × 6 box: about
    22,000 expansions, 5.3 ms on an i7-11800H, of which the smoothing is
    1.1 ms.
  - `steering_1k` (`cargo xtask bench steering`, M14.6): a tick of
    steering for 1,000 agents of 6 to 9 px heading across a square of
    2,048 px at 60 to 120 px/s, among 4 danger zones, about 400 of them
    turning aside: 3.1 to 3.4 ms on an i7-11800H, of which the `circle`
    queries are about 1.4 ms.
