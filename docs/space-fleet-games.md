# Space Fleet Games on Nadir: Feature Fit and Engine Gaps

December 10, 2026. Written against Nadir at commit `e743602` (version 0.5), from two studies
dated December 7, 2026: "Star Sonata Engine Feature Breakdown" and "Starsector Engine Feature
Breakdown". This note is a dated study, not a status record: what it calls built is what
`docs/roadmap.md` ticked at that commit, and the roadmap's ticks are the status. Nothing here is
scheduled. Each engine gap becomes a roadmap task, with a decision record where it changes a
design, only when the user schedules it.

Note (2026-12-11): the user has since scheduled every gap and both libraries. The roadmap plans
them in M13 to M15 and M17 to M19, with a small space fleet game, `games/fleet`, that pulls them
in, and plans mods, made of Lunite files, in M21, after scripting (ADR-0104, ADR-0105). This note
stays the study it was; the roadmap's tasks and the specs are the plan.

## Summary

The two studies describe two games in one genre, and this note plans a single-player game of
each on Nadir:

- **Game A** follows the first study. You fly one ship by hand in real-time top-down combat,
  command robot ships, and run an economy and a territory war across galaxies joined by
  wormholes. The original is an online game; this note plans a single-player version.
- **Game B** follows the second study. You fly one ship and command a fleet in real-time
  battles. Between battles you move the fleet across a pausable campaign map with terrain,
  sensors, an economy, colonies, and dialog. Combat readiness, a percentage that each battle
  lowers, ties the fleet's state on the map to how its ships fight.

Both fit Nadir: they are top-down, 2D, single-player, and desktop-only, and they move ships with
custom integrators rather than a physics engine. Most of each game is game code. Where they need
the engine, they need the same things, so Part 3 describes each gap for any top-down game, not
for these two alone.

The gaps that matter most, roughly in the order the work depends on them:

1. Rotation in `Transform` and children that turn with their parent (G1), then rotated polygon
   hit shapes (G2).
2. A game UI toolkit (G16), the largest gap.
3. Effects: blend modes per sprite (G8), particles (G9), and strips and vector shapes (G10).
4. Time control for games (G3), and game-defined modes with entity groups that can sleep (G4).
5. Culling sprites outside the view (G12), and a camera that can zoom out (G11).
6. Data checks in the cook (G17) and, for Game B's audience, mods (G19).

Take the mechanics, not the content. Give each game its own setting, names, items, art, and
maps: the studies' place names, factions, ships, and items belong to the original games.

This note has five parts:

- Part 1: what Nadir sets, which both games design around.
- Part 2: each game's features, what Nadir gives each one, and the gaps each one needs.
- Part 3: the engine gaps, in detail.
- Part 4: two shared gameplay libraries that are candidates, not engine features.
- Part 5: the order to build the gaps in, the risks, and the facts, assumptions, and unknowns.

## Part 1: what Nadir sets

These facts hold at `e743602`, and stay true unless a decision record changes them:

- **Entity budget.** `docs/00-overview.md` sets 5,000 active entities with collision in 4 ms a
  tick or less, and 10,000 sprites at 60 fps in 30 draw calls or fewer, on a minimum-spec
  machine that isn't named yet (task M11.6 names it and measures every budget). Every ship,
  drone, fighter, missile, and projectile on screen counts.
- **One simulation thread.** ADR-0006 (Nadir's own entity component system, or ECS, run on one
  thread in a fixed order) rules out a thread per galaxy or per map. Anything the player isn't
  looking at must cost little. ADR-0128 plans a job pool, background jobs and a parallel schedule
  a game may choose (M16), which spread one tick's work over the cores, still in one world.
- **A fixed 60 Hz tick and determinism.** The clock never reads the time, and `Pcg32` random
  number streams come from one world seed and match on every OS. Replays play recorded input
  and check a hash of the world (ADR-0025). Any input from the real clock, such as the hours
  since the last save, must be stored in the save, or a replay gives a different world.
- **One level at a time.** `load_level` removes the last level's entities and its level-scoped
  assets before it loads the next, and the `Loading` state runs no ticks while it loads
  (ADR-0067). Entities the game spawned itself are not the level's, so they stay, and keep
  running.
- **No physics engine, no 3D, no networking.** ADR-0011 chose kinematic collision with no
  rigid-body physics, which is what both studies recommend for ship movement. Networking is a
  non-goal, so Game A becomes single-player; Game B is single-player already.
- **Conventions.** World space is +X right and +Y down; angles are radians, and positive
  rotation is clockwise on screen. The second study's source game measures angles
  counterclockwise from +X, so formulas taken from it flip the sign of every angle.
- **Collision shapes.** Axis-aligned boxes and circles, which don't rotate. Within ±65,536 px of
  the origin a position's rounding step stays under 0.008 px, which the collision tests check.
- **Camera.** Only the pixel-perfect mode is built. It draws the world at the virtual
  resolution, scales it up by a whole number, and rounds the zoom to a whole number of at least
  1 (ADR-0018). So the camera can't show more than the virtual resolution's area of the world.
- **Scripts and mods.** Scripts in Lunite's language (the user's own language, derived from
  Lua 5.5), with memory and time caps, are planned for M20 (ADR-0075, ADR-0079); until then,
  gameplay is Rust. A release build reads only its pack file (ADR-0041), and mods wait for a
  decision record of their own, as the roadmap's backlog says.
- **Sound.** The cook encodes music as QOA and effects as its own sound files, so the second
  study's note about Ogg files doesn't apply. When its 48 voices are full, the mixer steals one
  that is fading out already, or else the lowest-priority, then oldest, voice of no higher
  priority than the new one; each sound also has a cap on its own voices (4 by default). That
  suits a battle full of weapon sounds.
- **Saves.** The second study recommends saves that store ids instead of object references,
  leave out what can be rebuilt, and carry a version with migrations. Nadir's saves work this
  way already: `SaveId` names an entity, only components registered as saved are written, and
  migration functions upgrade older versions (ADR-0068, ADR-0078).

## Part 2: the two games on Nadir

Each table lists a feature, what Nadir gives it at `e743602`, what the game writes, and the
gaps from Part 3 it needs.

### Game A: what a single-player version changes

| Online feature in the first study | Single-player version | What it removes |
| :- | :- | :- |
| One global server for every player | One process and one save file | Servers, and splitting galaxies across processes |
| Detection decides what the server sends, so a map hack has nothing to reveal | Detection is fog of war: the game hides, and won't target, what the player hasn't detected | Anti-cheat; detection becomes a drawing and targeting rule |
| Prediction of your own ship, lag compensation, projectiles run by the server | None: the simulation runs on the player's machine | All networking |
| Atomic, logged transfers through a central transaction layer and database | One game function that every transfer of credits or items goes through, plus atomic saves (built) | The database. Duplication bugs can still come from game logic, but a save can't be left half-written |
| An economy that runs while players are offline | Galaxies the player isn't in keep running as data, at a coarse rate | Background servers |
| Fights with hundreds of players | Battles against AI fleets, sized to the entity budget | Server load from players |
| Teams, territory contests, and an Emperor title | AI factions that claim, hold, and lose galaxies | Team services, chat, and alerts |
| A universe reset every 3–4 months | An optional new cycle (New Game+): regenerate the map, carry chosen progress over | A live operations pipeline |
| Subscriptions, a store, character slots, squad loot, chat, leaderboards | Dropped | All of it |

### Game A: features

| Feature | Nadir gives | The game writes | Gaps |
| :- | :- | :- | :- |
| Stats and modifiers | Reflection, which saves components and shows them in the inspector (F2, development builds); cooked data files; `App::add_debug_window` for a stat-sources window | Modifier records, stacking rules, caps, inheritance from player to bots, recalculation of changed stats | L1 |
| Flight | `Velocity`, moved by the engine with sliding; a fixed tick; drawing interpolated between ticks | Thrust divided by weight, turn rate, speed cap, damping, heading | G1 |
| Weapons and damage | `sweep_circle` and `sweep_aabb` for projectiles, `segment` for beams, `circle` for splash, layers and masks for sides, ECS events, prefabs, sounds placed at entities | Weapons as data, one damage pipeline, a hit log, status effects, energy, the death sequence | G8, G9, G10 |
| Detection, radar, cloaks | `circle` queries on the collision world's spatial hash (a grid that sorts colliders by position, so nearby ones are found quickly); `segment` for line of sight | Ranges from stats, a detection pass a few times a second, fog of war | G12, G15 |
| AI on one control interface | An ECS in which the player's input, the AI, and bot orders can all write one component; `Navigation`, A* and flow fields on a tile grid (ADR-0069) | A control component (thrust, turn, fire, target), behaviors, spawners | G7, G21 |
| Items, loadouts, progression | Prefabs, data files, seeded `Pcg32` streams for drops, saved components | Skills as data, one requirement checker, item templates and instances, loot tables | G16, G17 |
| Galaxies, jumps, saves | Levels, the `Loading` state, saves with `SaveId` | The galaxy graph with link requirements, routes, jumps that bring the fleet along | G5, G6 |
| Fleets: bots, drones, fighters | Prefabs, `Parent` for formations, `screen_to_world` for mouse orders | Ownership, fleet caps, follow and attack orders, fighter bays | G1, G7, G16 |
| Bot orders and trade routes | Saved components and the tick count | An order list run as data, with a point budget per bot, and travel on the graph for bots out of view | G5, G6, G16 |
| Industry, colonies, economy | Saved resources, replays and the world hash to check it, `App::update` without a window for long tests, per-system profiler scopes (F3) | The economy as data, not entities; production jobs ordered by finishing tick; one ledger function; a market index | G3, G5 |
| Factions and territory | Nothing specific | A state machine per galaxy on a slow tick: unowned, contested, owned, lapsing | G5 |
| World events, dungeons, missions | Trigger events, LDtk levels (LDtk is the level editor), music areas, ECS events | Sieges with adaptive spawn rates, dungeon chains, lockouts, objectives as data | G5, G16 |
| Generated galaxies, new cycles | Seeded `Pcg32`, save migrations | A generator with rule checks, a new cycle that keeps chosen progress | G3, G4 |

Three choices follow from Part 1:

- **Projectiles without colliders.** Give a projectile a sprite but no collider, and test its
  hits with sweeps in a game system: it then counts against the 10,000 sprites, not the 5,000
  colliding entities.
- **Bot orders as data, not scripts.** A short list (go to, buy, sell, wait until, repeat) that
  a game system runs needs no scripting milestone, can't hang the game, replays the same way
  every run, and saves as a component.
- **The economy as data.** A galaxy the player returns to catches up in one step, computed from
  the ticks it was away, rather than by running every tick it missed.

### Game B: features

| Feature | Nadir gives | The game writes | Gaps |
| :- | :- | :- | :- |
| Hulls: a collision radius, a polygon outline, weapon slots with size, type, arc, facing, and position, built-in weapons, station modules | Circle colliders; `Parent` with an offset; `Sprite::rotation` | Hull and slot data, slot arcs, modules with their own hit points | G1, G2, G18 |
| Collision in three steps: circle, exact polygon, shield arc | The spatial hash over circles; `wrap_angle` and `angle_delta` in `nadir-core` for arcs | The shield arc test | G2 |
| Fast projectiles that never pass through a target | Swept casts, tested against 1 px walls | Nothing more | G2 (sweeps against polygons) |
| Projectiles, beams, missiles, fighters, asteroids, electric arcs | The ECS and prefabs | Each kind's systems | G9, G10 |
| An armor grid: hits spread over 21 cells around the impact | `Affine2` and `Mat3` in `nadir-core`, to turn a world point into a hull's own coordinates | The grid per ship and the damage spread | G1, G2 (the hit point) |
| Flux (a shared heat budget), shields, venting, overload, phase cloaks | Nothing specific | A state machine per ship; shields as rotating arcs | G8, G10 |
| Hull modifications, skills, damage-type multipliers | Reflection, data files | A stat-modifier system with balance numbers in tables | L1, G17 |
| Combat readiness and fleet members | Saves and `SaveId` | A saved record per fleet member that becomes combat entities when a battle starts, and is updated when it ends | G4 |
| AI picked by priority, commands like player input, autofire that leads the target, steering plus a separate avoidance layer, debug overlays | `Navigation` on a grid; debug windows and console commands for games | Fleet orders, ship tactics, autofire | G7, G19, G21 |
| Render plugins in declared layers; a campaign map of more than ten layers; lighting, normal maps, and post-processing | 256 sprite layers, tile layers, sort keys | Its own layer plan | G8 to G15 |
| A hand-built core of systems plus generated space; the first two months simulated before play | LDtk, seeded `Pcg32`, `App::update` without drawing | The generator | G3, G22 |
| Circular orbits | Nothing specific | An orbit system | G1 |
| Terrain zones that change speed and sensor range; storms simulated only near the player | Trigger colliders and `circle` queries | Zone effects, a simulation bubble around the player | G2, G3, G4 |
| Sensors: detection per pair of fleets; unseen, blip, and identified states | `circle` queries | Sensor rules and visibility states | G12, G15 |
| Fleet AI and scripts that run every frame; an event and intel framework | The planned `Script` component, with its hook each tick (M20.2) | Assignment queues (patrol, travel, raid, trade), intel | G5 |
| Markets with abstract supply levels, colonies, accessibility | Data files, saves | The economy | G17 |
| Encounters: intercept, dialog, deploy, salvage; battles between AI fleets resolved by a calculator | The engine's game states | The battle calculator and the encounter flow | G4, G16 |
| Dialog run by rules in a spreadsheet, with commands and a memory whose entries expire | Data files; game functions callable from scripts (M20.3) | The rule engine | L2, G5, G17 |
| Mods: folders laid out like the game's, a manifest, scripts compiled at startup, plugins picked by priority, a reload key | A virtual file system with loose files and a pack | Nothing until the engine has mods | G19, G20 |
| Refit screens with drag and drop, a codex, map markers and notes | The menu kit | The screens | G15, G16 |
| A combat simulator, a console, hot reload, data checks, a hull editor | The console, hot reload in development builds, the inspector | A simulator mode | G17, G18, G21 |

## Part 3: engine gaps in detail

Each gap lists what Nadir has today, why games need it, a proposed design, the tests that would
prove it, what the user decides first, and a size on the overview's scale: S is under 1,000
lines, M is 1,000–3,000, L is 3,000–6,000, and XL is more. Sizes are rough estimates. The API
sketches are proposals, not built code.

Every design here keeps Nadir's rules:

- no crate from outside the workspace (`AGENTS.md`, rule 1)
- `unsafe` only in `nadir-sys`, `nadir-platform`, and `nadir-gfx` (rule 3)
- each crate depends only on what the dependency matrix in `docs/01-architecture.md` allows
- no heap allocation in a steady frame of rendering, ECS iteration, audio, or collision
- a fixed 60 Hz simulation that replays the same way every run
- every parser of outside data fuzzed, with size limits
- every new shader written in GLSL now and in MSL (Metal's shading language) for M10, with the
  parity test that checks the two agree

| ID | Gap | Crates | Game A | Game B | Size |
| :- | :- | :- | :- | :- | :- |
| G1 | Rotation in `Transform` and `Parent` | facade | yes | yes | S–M |
| G2 | Rotated polygon hit shapes | collision, facade | — | yes | L |
| G3 | Time control for games | facade, audio | yes | yes | M |
| G4 | Game-defined modes and sleeping entity groups | scene, facade | yes | yes | M |
| G5 | Saved timers | facade | yes | yes | S |
| G6 | Pathfinding on a graph | collision | yes | yes | S |
| G7 | Steering and local avoidance | collision, facade | yes | yes | M |
| G8 | Blend modes per sprite | render, facade | yes | yes | S |
| G9 | Particles | render, facade, cook | yes | yes | M |
| G10 | Strips and vector shapes | render, facade | yes | yes | M |
| G11 | A camera that zooms freely | render, gfx, cook | yes | yes | M |
| G12 | Culling sprites outside the view | facade | yes | yes | S |
| G13 | Post-processing | render | optional | yes | M |
| G14 | 2D lighting and normal maps | render, cook | optional | optional | L |
| G15 | World views inside the UI | render, facade | yes | yes | M |
| G16 | A game UI toolkit | facade or a new crate, render, input | yes | yes | L |
| G17 | Data tables: CSV, schemas, references | codec, cook | yes | yes | M |
| G18 | Shapes and points authored with sprites | cook, codec | optional | yes | M |
| G19 | Mods | assets, cook, scene, facade | optional | yes | L |
| G20 | Saves that survive content changes | scene, codec | yes | yes | S–M |
| G21 | Debug drawing for games | facade, debug | yes | yes | S |
| G22 | Larger worlds | collision | optional | optional | S |

### Simulation

#### G1. Rotation in `Transform`, and children that turn with their parent

- **Today.** `Transform` holds a position only, and `PrevTransform` copies it before each tick
  so drawing can interpolate between ticks. `Sprite` has a `rotation`, which the game sets.
  `Parent { entity, offset }` puts a child at its parent's position plus the offset
  (`nadir::parent_offsets`), with no rotation. `nadir-core` already has `Affine2`, `Mat3`,
  `Vec2::rotate`, `wrap_angle`, and `angle_delta`.
- **Why games need it.** Anything that turns carries parts that turn with it: turrets and
  modules on a hull, engines and their flames, a weapon in a hand, a moon on its orbit. Without
  rotation in the engine, each game keeps a heading component, copies it to each sprite, and
  rotates child offsets itself. Worse, the engine interpolates positions between ticks but not
  angles, so a turning ship's angle steps 60 times a second while its position moves smoothly,
  which shows as jitter on a monitor faster than 60 Hz. G2's polygons, G7's steering, G9's
  emitters, and G14's normal maps all need the rotation too.
- **Design.**

  ```rust
  // Proposed, not built.
  pub struct Transform { pub position: Vec2, pub rotation: f32 } // radians, clockwise
  pub struct Parent {
      pub entity: Entity,
      pub offset: Vec2,    // in the parent's frame: turns with the parent
      pub rotation: f32,   // added to the parent's rotation
  }
  ```

  - `PrevTransform` gains the rotation. The extract stage interpolates the angle along the
    shorter way round, `prev + angle_delta(prev, current) * alpha`, so a turn across ±π doesn't
    spin the long way.
  - The sprite drawn turns by the entity's rotation plus the sprite's own, which becomes an
    offset (a decision below).
  - `nadir::parent_offsets` puts a child at the parent's position plus the offset turned by the
    parent's rotation, and gives it the parent's rotation plus its own, along chains as deep as
    today's.
  - Circles don't change; boxes stay axis-aligned, which the docs must say; G2's polygons turn.
  - `Transform` is saved. Reflection gives a missing field its default, so a version 1 save
    loads with every rotation 0. The meaning of the saved data still changes, so a decision
    record says so, and the version 1 fixture test proves the load.
  - The world hash covers the rotation, so a replay recorded before the change no longer
    matches its stored hash. The decision record lists each replay and hash file that the change
    updates, and why.
  - Teleporting still means writing both `Transform` and `PrevTransform`, now with the angle.
  - `Transform` and `Parent` are public in `nadir_engine`, which crates.io gets, so this is a
    breaking change, which the version 0.5 series allows with a decision record.
- **Tests.** An angle interpolated across ±π takes the short way. A child at offset (10, 0) of a
  parent turned by π/2 sits at (0, 10), since +Y is down and rotation is clockwise. A chain of
  three parents. The version 1 save fixture loads with rotation 0. A replay of rotating entities
  matches its live run. A steady tick still allocates nothing.
- **Decide first.** Whether `Sprite::rotation` stays absolute or becomes an offset from the
  entity's; whether `Transform` gets a scale too (neither study needs one, so the recommendation
  is no).
- **Size.** S–M, in the facade.

#### G2. Rotated polygon hit shapes

- **Today.** `Shape` is `Aabb` or `Circle`, and neither rotates. Overlap queries, `segment`,
  and the sweeps test against them; `move_and_slide` moves boxes and circles one axis at a time.
- **Why games need it.** A circle round a long ship takes hits in empty space beside it, and a
  box can't turn with it. Hull outlines (Game B's source requires one polygon per hull, with a
  circle round it), station arms, asteroids, terrain zones, sword swings, and odd-shaped
  triggers all need a shape that fits and turns.
- **Design.** Keep movement on circles and boxes, and add polygons for hits, as Game B's source
  does: a circle for moving and for the first, cheap test, and the polygon for the exact one.

  ```rust
  // Proposed, not built.
  pub enum Shape { Aabb { half: Vec2 }, Circle { radius: f32 }, Polygon(ConvexPolygon) }
  pub struct ConvexPolygon { len: u8, points: [Vec2; 16] } // local space, fixed size
  impl ConvexPolygon {
      // Refuses fewer than 3 points, more than 16, a shape not convex, or one with no area.
      pub fn new(points: &[Vec2]) -> Result<Self, ShapeError>;
  }
  ```

  - A concave outline becomes several convex parts on one entity, each a collider of its own
    with the same id and a part number, so a hit reports the entity and the part.
  - At each rebuild the hash stores the box round each polygon as rotated by its entity's
    `Transform` (G1). The polygon itself is turned once per rebuild into a reused buffer, not
    once per query.
  - Overlap queries use the separating axis test: two convex shapes don't overlap if and only if
    a line along one of their edges' normals separates them.
  - `segment` and the sweeps hit a polygon by casting against its edges, and a circle against
    the polygon grown by the circle's radius (its edges moved out, with circles at its corners).
    A hit reports `t`, the point, the normal, and the edge, so G1's inverse transform turns the
    point into the hull's own coordinates for an armor grid.
  - Polygons stop boxes and circles that `move_and_slide` moves. A polygon that moves while it
    turns needs sweeps that rotate, which this gap leaves out: say so in the spec.
  - The same tolerance (`EPSILON`), the same fixed order of results (by index, then part), and
    the same bounds on rounding far from the origin as today.
- **Tests.** Property tests against a brute-force check that samples points; every rotation
  through a full turn; refused polygons, one per reason, with the exact error; thin polygons
  that a fast sweep can't pass through; a steady tick that allocates nothing; a benchmark of
  5,000 polygons in the style of `collision_hash_5k`.
- **Decide first.** The most vertices a part may have (16 proposed); whether polygons may move
  under `move_and_slide` later; how a hit names its part.
- **Size.** L, in `nadir-collision` and the facade's `Collider`.

#### G3. Time control for games

- **Today.** `FixedClock` is told each frame's length and gives 60 Hz ticks, with a frame over
  250 ms clamped, so a frame runs at most 15 ticks. Pausing, stepping, and scaling time exist
  only in development builds (F5–F7 and the console's `timescale`), which change the time the
  clock is given. Games get no API for it. The `Paused` state stops the engine's movement,
  triggers, and pathfinding. The mixer has no pause, so sound plays on while the development
  keys pause time.
- **Why games need it.** A campaign map has speed buttons (Game B). A new game can simulate its
  first months before handing over control (Game B), and an economy can catch up (Game A).
  Effects can slow one ship down without slowing the rest (Game B's time-dilation systems). Any
  strategy or simulation game needs at least the speed buttons.
- **Design.**

  ```rust
  // As built: the first two in M18.1, and the rest in M18.2.
  pub struct SimSpeed(pub f32);   // resource: 0 pauses the clock, 1 is real time
  pub struct TimeScale(pub f32);  // component: this entity's time, as a factor
  impl App { pub fn fast_forward(&mut self, ticks: u64, budget_per_frame: Duration); }
  impl FastForward {              // resource: the same for a running game, and how far it is
      pub fn start(&mut self, ticks: u64, budget_per_frame: Duration);
      pub fn progress(&self) -> f32;
  }
  ```

  - `SimSpeed` scales the frame length before `FixedClock::begin_frame`, at the hook the
    development time keys use, which would become a layer over it. Ticks stay 1/60 s, so a
    replay, which records input per tick, still matches. A cap on ticks per frame (32
    proposed) keeps a slow machine responsive, and a `SimLag` resource tells the game when it
    can't keep up, so it can show it. As built in M18.1, the speed scales the ticks of play
    alone: menus tick in real time and frames keep their real length, so a pause menu works at
    a speed of 0 (ADR-0139).
  - `TimeScale` multiplies the time step for one entity in the engine's own systems: movement
    scales the distance moved, and animation scales its step. Game systems read it too. As
    built in M18.1, saves keep it, and prefabs can give it (ADR-0139).
  - `App::fast_forward` runs ticks with no frame stages and no drawing, spread over frames
    within a budget, during a state of the game's choosing, so a loading screen can show
    progress. A fast-forward of N ticks must give the same world hash as N ticks played live.
    As built in M18.2, a running game starts one through the resource `FastForward`, as only
    tests and tools can call `App`. Its ticks run in the state the game plays in as it begins,
    and it ends where the game stops. Each of its frames runs the frame stages once, after its
    ticks, and is drawn, so the loading screen is a frame system (ADR-0142).
  - A pause can pause sound: the mixer pauses the effect buses and lets music and the UI bus
    play on, as the game chooses. As built in M18.2, the resource `PausedBuses` holds that
    choice, and the engine pauses its buses whenever the world stands still, and during a
    fast-forward (ADR-0142).
- **Tests.** A speed of 2 runs twice the ticks for the same frames, and 0 runs none. The cap
  holds and `SimLag` reports it. A `TimeScale` of 0.5 halves the distance moved. A fast-forward
  matches a live run's hash. A replay across speed changes matches. A pause holds the effect
  buses.
- **Decide first.** Whether the development keys sit on `SimSpeed`, and the cap on ticks per
  frame: decided on 2026-12-27, they do, as a layer that never changes it, and 32 (ADR-0139).
  Which buses a pause holds: decided on 2026-12-31, those of the effects and the ambience,
  unless the game chooses others (ADR-0142).
- **Size.** M, in the facade and `nadir-audio`.

#### G4. Game-defined modes and sleeping entity groups

- **Today.** `GameState` is a fixed enum, `Boot`, `Loading(level)`, `MainMenu`, `InGame`, and
  `Paused`, which a game can't extend. A level load replaces the last level's entities; the
  game's own entities keep running whatever is on screen.
- **Why games need it.** Game B moves between its campaign map and a battle; both games open
  dialog, map, trade, and docked screens; Game A fights inside a galaxy. Any game with modes,
  such as a world map and a battle, an outdoor map and an interior, or a shop, needs states of
  its own. It also needs a way to keep one mode's entities, frozen and hidden, while another
  mode runs.
- **Design.**

  ```rust
  // Built in M18.3.
  impl App { pub fn add_mode<M: Mode>(self, first: M) -> Self; }  // M: the game's own enum
  pub struct Modes<M> { /* the mode, a queued change */ }          // resource
  // Built in M18.4.
  pub struct Group(pub u16);                                       // component
  pub struct Groups { /* the groups stopped, and those hidden */ } // resource
  pub struct EntityGroups<'w> { /* whose group runs, is drawn */ } // for a game's systems
  ```

  - **Modes.** A second state machine with the game's own enum, under the same rules as
    `GameState`: a change is queued and made between ticks; systems run on entering, on
    leaving, or only while in a mode; transitions are logged. It runs inside `InGame`, so
    the engine's states keep their meaning. Run conditions stay plain functions,
    `fn(&World) -> bool`, one per mode. As built in M18.3, the game is in a mode while it
    plays, in `InGame` and `Paused`. Each play starts in the first mode, unless the game asks
    for another along with its level, or goes on from a save. A change of mode ends a
    fast-forward (ADR-0143).
  - **Groups.** A group can stop simulating, stop drawing, or both. The engine's systems skip a
    stopped group's entities: movement, triggers, pathfinding, animation, sprite extraction, and
    sound emitters. A stopped group's colliders leave the collision world until it wakes, so
    battle ships never meet campaign ones. A game's systems filter by group with a query helper.
  - **Additive levels.** `load_level_into(name, group)` spawns a level's entities into a group
    without removing the current level, and `unload_group` removes them. As built in M18.4, each
    group's level keeps its tile layers and its collision grid, and one grid is in use at a time:
    that of the lowest-numbered group that runs and has one (ADR-0144).
  - Groups and modes are saved, so a save made in a battle loads into the battle.
  - A second `World` per mode would also work, but every engine system and resource takes one
    world, so groups change less.
- **Tests.** A sleeping group's entity doesn't move, isn't drawn, triggers nothing, and wakes
  with its state intact. Enter and leave systems run in order. A replay across mode changes
  matches. Unloading a group removes only its entities.
- **Decide first.** Groups or a second world; how many groups; tile layers and grids per group:
  decided on 2027-01-01, groups in one world, a `u16`, and one grid in use at a time. The timers
  of a stopped group stand still with it, decided then too (ADR-0144). How modes act with a
  fast-forward, a pause and a new game: decided on 2026-12-31 (ADR-0143).
- **Size.** M, in `nadir-scene` (the generic state machine) and the facade.

#### G5. Saved timers

- **Today.** Games count ticks themselves, and nothing saved schedules work.
- **Why games need it.** Factories finish, sieges start a week after a nest appears, ownership
  settles every ten minutes, lockouts reset, and memory entries expire after a set number of
  days (Game B's dialog memory). Cooldowns, respawns, and day and night cycles need the same.
- **Design.** A `Timers` resource: a binary heap of `(due_tick, sequence, key)`, where the key
  is a reflected value of the game's (a kind and an entity's `SaveId`). `schedule_in(ticks,
  key)`, `schedule_every(period, key)`, and `cancel(key)`. An engine system first in `Gameplay`
  turns due timers into `TimerFired` events. Timers run on ticks, so they pause with the game
  and speed up with `SimSpeed` (G3). They are saved, and name entities by `SaveId`, so they
  survive a load. A repeating timer is due at its last due tick plus its period, so it never
  drifts.
- **Tests.** Firing order (due tick, then sequence); cancellation; no drift over 10^6 periods; a
  save and load in the middle of a wait fires at the same tick; a timer for a despawned entity
  is dropped; 100,000 timers in a benchmark; no allocation once warm.
- **Size.** S, in the facade.

### Navigation and AI

#### G6. Pathfinding on a graph

- **Today.** `Pathfinder` (A*) and `FlowField` work on a `TileGrid` only, behind a budgeted
  queue (`PathQueue`).
- **Why games need it.** Routes across a map of galaxies or star systems, with requirements on
  links: a warp level, one-way links (Game A), or currents that make travel cheaper (Game B).
  Road networks, rooms in a dungeon, and transit lines need it too.
- **Design.** In `nadir-collision`, which depends on `nadir-core` alone:

  ```rust
  // Proposed, not built.
  pub struct Graph { /* nodes with a position, directed edges with a cost and a mask */ }
  impl GraphPathfinder {
      pub fn find(&mut self, graph: &Graph, from: NodeId, to: NodeId, allowed: u32,
                  limit: u32, out: &mut Vec<NodeId>) -> Option<u32>; // the path's cost
  }
  ```

  Costs are whole numbers, like the grid's, so lengths are exact and every run finds the same
  path. The estimate is the straight-line distance times the cheapest cost per unit of
  distance, which never overestimates; with no positions it is 0, which makes the search
  Dijkstra's. An edge whose mask has a bit outside `allowed` is closed. A cost callback can
  change an edge's cost or close it per search. Ties break toward the lower index, as the grid's
  do, and the node arena is reused, so a warm search allocates nothing. `PathQueue` generalizes
  over the kind of search, so `Navigation` can budget graph searches too.
- **Tests.** Against a Dijkstra oracle on random graphs; one-way edges; masks; an unreachable
  goal within the limit; equal costs resolved the same way every run; no allocation when warm.
- **Size.** S.

#### G7. Steering and local avoidance

- **Today.** Agents follow paths and flow fields, and slide along what they meet; nothing makes
  moving agents avoid each other.
- **Why games need it.** Open space has few walls, so ships must hold formation, circle a
  target, and keep clear of each other and of incoming fire. Game B's source splits this in two:
  the AI picks where it wants to go, and an avoidance layer weighs that against nearby dangers.
  Its developers debugged it with an overlay of desired against actual heading, and arcs of
  danger. A town's crowd or a horde in any top-down game needs the same.
- **Design.** Pure functions in `nadir-collision`, over its queries:
  - Behaviors that each give a desired velocity: seek, arrive (slowing inside a radius), flee,
    orbit, follow a path from `Navigation`, and pursue. Pursue leads a moving target with
    `intercept_point(from, speed, target_position, target_velocity)`, the same calculation
    autofire uses to lead its shots.
  - Avoidance by sampling: try 16 directions round the desired one. Score each by the time
    until it would meet a neighbor, with neighbors found by a `circle` query and moved on at
    their velocities, and by danger zones the game registers, each with a weight. Take the best,
    breaking ties the same way every run. Reciprocal velocity obstacles (each agent takes half
    the work of avoiding the other) are more exact but need a small linear-programming solver,
    so sampling comes first. As built in M14.6, a neighbor that steers is moved on at the
    velocity it wants, not the one it last chose, and a small cost on turning counterclockwise
    makes two agents pass on opposite sides (ADR-0126: tests of pairs and crowds showed plain
    and reciprocal sampling switching direction tick after tick).
  - In the facade, a `Steering` component and an engine system before movement that writes
    `Velocity` for the entities that opt in, with its overlays in F4 (G21).
  - At most eight neighbors per agent, to bound the cost.
- **Tests.** Two agents head-on pass without overlapping; arrive stops within its tolerance
  without overshooting; the intercept point hits a target at constant velocity; the same input
  gives the same result; 1,000 agents in a benchmark.
- **Size.** M.

### Rendering

#### G8. Blend modes per sprite

- **Today.** `nadir-gfx` has `Opaque`, `Alpha`, `PremultipliedAlpha`, `Additive`, and
  `Multiply` blend modes, but `nadir-render` draws every sprite, glyph, and UI quad with `Alpha`.
  Neighboring sprites with the same texture and pipeline share one draw.
- **Why games need it.** Additive blending makes lasers, engine glows, explosions, shields, and
  muzzle flashes add light; multiply blending makes shadows and darkening. Alpha blending can't
  fake either.
- **Design.** `Sprite::blend: SpriteBlend { Alpha, Additive, Multiply }`, `Alpha` by default.
  One sprite pipeline per mode, all from the same shaders, so no new shader source is needed and
  only the Metal pipeline states differ. The sort order stays layer then depth; a batch breaks
  where the mode changes, as it does where the texture changes, so effects belong in a layer of
  their own. Blending happens in linear space (sRGB framebuffers), so additive light sums
  correctly. Particles (G9), strips (G10), and the UI take the same field. As built in M13.5,
  multiply needed one shader change: ADR-0118 (a multiply texel mixes toward white by its alpha,
  in a branch that a define turns on in the sprite and text shaders) explains why.
- **Tests.** A golden scene of each mode over dark and light backgrounds; batch counts when modes
  alternate; the pipeline parity test.
- **Size.** S.

#### G9. Particles

- **Today.** None. An effect is entities with sprites and animators, each paying for ECS storage,
  interpolation, and extraction.
- **Why games need it.** Engine trails, explosions, sparks, smoke, debris, shield hits, weather,
  and dust, in any action game.
- **Design.**
  - Particles are cosmetic: no entity each, not saved, not in the world hash, and never read by
    gameplay. They run in the `Animate` frame stage with the frame's time step, on a random
    stream of their own, so gameplay's random numbers don't change with the frame rate.
  - A `particles` module in `nadir-render`, which knows nothing of entities: a pool per emitter
    with a fixed capacity, stored as arrays of positions, velocities, ages, sizes, rotations,
    and colors.
  - An `EmitterDef` from cooked data (`data/particles/*.jsonc`, reloaded while `cargo dev`
    runs): the rate and bursts; ranges for lifetime, speed, and spread; drag and acceleration;
    size and color over a particle's life as curves of up to eight keys; the atlas clip; the
    blend mode (G8); and the layer.
  - In the facade, a `ParticleEmitter` component that follows its entity and its rotation (G1),
    and `Particles::burst(def, position, direction)` for one-off effects such as a hit.
  - Extraction packs particles into the sprite instances directly. A whole emitter sorts as one,
    by its layer and depth, so an emitter on one atlas page is one draw.
  - A global cap of 20,000 particles alive at once, with a budget of its own beside the
    10,000 sprites: moved and packed in 2 ms or less a frame (ADR-0122). A full pool refuses new
    particles and counts them in the frame's stats. As built in M14.2, the pools, the emitter
    file and the cook's check are in place, and drawing the pools' runs moved to M14.3
    (ADR-0122). As built in M14.3, the renderer draws the runs, and the facade has the
    component, the bursts, culling by a pool's box, and the counts in F1; each pool reserves
    its emitter's capacity under the cap (ADR-0123: pools share the cap by reserving their
    capacity, and a sprite with no tags is a clip of its first frame).
- **Tests.** A pool allocates nothing after warm-up; an emitter makes exactly its rate at a fixed
  time step; curves evaluate exactly at their keys; malformed definitions fail with their file
  and field, never a panic; a golden scene; a benchmark of 20,000 particles updated and packed.
- **Decide first.** The cap, and whether particles count in the 10,000-sprite budget or have one
  of their own: decided on 2026-12-15, 20,000 and a budget of their own (ADR-0122).
- **Size.** M.

#### G10. Strips and vector shapes

- **Today.** Sprites (quads that rotate), tile chunks, and text. `DebugDrawList` (lines,
  rectangles, circles) is in the render spec but not built; F4's overlays draw each line as a
  thin rotated sprite.
- **Why games need it.** Trails behind ships and missiles, beams that scroll a texture, jagged
  electric arcs, shield arcs, range circles, sensor rings, selection boxes, routes and borders
  on a map, and charts in the UI. A straight beam can be a stretched sprite today; the rest
  can't.
- **Design.**
  - A strip in `RenderFrame`: points, each with a width, a color, and a `u` coordinate along the
    texture. The renderer makes two vertices per point, with mitered joins up to a miter limit,
    textured with an atlas region stretched or repeated along `u`, in any blend mode (G8). A run
    of strips with one texture and mode is one draw. A new `strip` program, in GLSL now and in
    MSL with M10.3's parity test.
  - Helpers built on strips: line, polyline, circle, arc (a center, a radius, two angles, a
    width), rectangle outline, convex polygon fill, ring, and sector, the last for a shield
    bubble.
  - The world list and the UI list (`UiList`) both take strips, the UI's inside its views and
    clips.
  - A `Trail` component in the facade keeps an entity's last N positions, one per tick, in a ring
    buffer, and draws them as a strip that narrows and fades. As built in M14.5, the strip runs
    from where the entity is drawn between ticks, and its end lies between its two oldest
    places, so it shrinks smoothly; trails are added in code and never saved (ADR-0125: debug
    drawing goes in the UI as strips a window pixel wide, and trails are not saved).
  - A strip sorts by layer and depth, like a sprite.
- **Tests.** Golden scenes of joins, thin lines at zoom 1, and arcs; no allocation once warm;
  repeated points, zero widths, and NaN drawn as nothing, without a panic.
- **Decide first.** Whether pixel-perfect mode snaps a strip's points to whole virtual pixels.
- **Size.** M.

#### G11. A camera that zooms freely

- **Today.** Pixel-perfect mode only: the zoom is a whole number of at least 1, so the view can't
  show more than the virtual resolution's area. The render spec plans a smooth-camera mode (an
  offset blit for slow pans) and a native-resolution mode (any zoom), and neither is built.
  `nadir-gfx` has nearest and linear samplers, and leaves mipmaps (smaller copies of a texture
  for drawing it small) out of its scope, since pixel art doesn't want them; its spec says
  smooth-scaled assets may get them later. The engine has
  no camera limits.
- **Why games need it.** A battle zooms out to show a whole fleet, and Game B's campaign map
  zooms far out and back in. Painted ships that turn freely look better filtered linearly than
  snapped to a pixel grid. Today neither game can zoom out at all.
- **Design.**
  - Build the native-resolution mode as specified: the world drawn at the window's size, any
    positive zoom (the game sets limits), unrotated sprites not snapped.
  - A filter per atlas group, set in the cook's sidecar (`"filter": "linear"`), so pixel art
    stays sharp beside painted art.
  - Mipmaps for groups that are drawn small: the cook builds two or three smaller levels, and
    pads each region in the atlas by at least 2^levels pixels, so small levels don't bleed into
    neighboring regions. A game that swaps to an icon when zoomed far out, as Game B's map does
    for fleets, needs fewer levels.
  - Camera helpers: limits, smooth follow, and zoom to fit a rectangle.
  - `screen_to_world` and `world_to_screen` agree in every mode.
- **Tests.** A golden scene per mode at fractional zooms; mapping round trips in each mode;
  mipmap padding with no bleeding in a golden scene at one-quarter scale.
- **Decide first.** Which mode is the default; how many mip levels; Metal's share of the work
  (M10).
- **Size.** M, in `nadir-render`, `nadir-gfx`, and the cook.

#### G12. Culling sprites outside the view

- **Today.** `nadir::extract_sprites` pushes every entity's sprite every frame, and the renderer
  sorts and packs them all; only tile chunks are culled to the view. The GPU then clips what's
  off screen, after the work is done.
- **Why games need it.** A galaxy or a campaign map with thousands of entities, most of them off
  screen. Sorting costs O(n log n) per frame, and the sprite budget counts what's submitted, not
  what's seen.
- **Design.** In extraction, skip a sprite whose bounds miss the camera's view grown by the shake
  and a margin. The bounds come from its size, pivot, and rotation (the box round the turned
  quad). Texts, particles (G9), and strips (G10) get the same test. A linear test costs a few
  nanoseconds per sprite. A spatial index for sprites that never move can wait for the
  backlog's ECS change detection, if profiling asks for it.
- **Tests.** A sprite one pixel outside isn't submitted, and one overlapping the edge is; rotated
  bounds; culled counts in the frame's stats; every golden scene unchanged.
- **Size.** S.

#### G13. Post-processing

- **Today.** The render spec lists `RenderFrame::post`, a fade, a tint, and a color-grading
  table, and it isn't built. The world draws into the virtual image, which is blitted to the
  window, and the UI is drawn after.
- **Why games need it.** Bloom for lasers and suns, fades for jumps and loading, flashes when hit,
  distortion for shockwaves and warp (Game B), color grading per region, and vignettes.
- **Design.** An ordered chain of full-screen passes between the world pass and the blit,
  alternating between two render targets at the world's resolution:
  - the planned fade, tint, and color grade
  - bloom: keep the bright pixels, shrink them through a few smaller targets, blur, and add the
    result back
  - distortion: sprites drawn into a separate two-channel target as offsets, which the composite
    pass reads to shift where it samples the world
  - Each pass is a fixed program the engine owns; games set its numbers in `PostSettings`. A
    pass that is off costs nothing. Game-written shaders are left for a later decision,
    because each one would need an MSL twin.
- **Tests.** A golden scene per pass; no pass drawn when all are off; render targets reused; each
  pass's GPU time in the profiler (M7.8 added GPU timings per pass).
- **Size.** M.

#### G14. 2D lighting and normal maps

- **Today.** A backlog item, "2D lighting pass", triggered when "art direction asks for it".
- **Why games need it.** A sun lighting ships from one side, explosions lighting nearby hulls,
  and dark nebulae. Much of Game B's modded look comes from a lighting mod that shades sprites
  with normal maps (images that store which way each pixel's surface faces), generating
  them when a sprite has none.
- **Design.** Normal maps packed as a second set of atlas pages with the same layout as the
  color pages: from `<name>.normal.png` beside the color image, or generated in the cook from
  the alpha channel and kept in its incremental cache. A list of lights in `RenderFrame`: point
  lights with a position, radius, color, and intensity, and directional lights for suns. The
  sprite shader shades with a few lights per batch, chosen by distance, and turns each normal
  by the sprite's rotation (G1). Shading with every light at once (forward) is enough for a few
  lights; a separate buffer that collects light (deferred) suits many, at more cost.
- **Tests.** Golden scenes of a lit, rotated sprite; generated normals of a known shape; the
  cost per light in the GPU timings.
- **Decide first.** Whether the art asks for it at all; forward or deferred; how many lights a
  batch may have.
- **Size.** L.

#### G15. World views inside the UI

- **Today.** One camera per frame. `nadir-gfx` has render targets, which `App::offscreen` and the
  virtual image use, but the UI draws only sprites and texts.
- **Why games need it.** Minimaps and radars (both games), a map screen beside the battle, and a
  ship turning on a pedestal in a refit screen (Game B).
- **Design.** Extra views in `RenderFrame`, each with a camera, a size, and a mask of the sprite
  layers it draws (only icons, for example). Each draws into a pooled render target before the
  UI pass, and the UI shows it as an image in a rectangle. Each view is one more world pass, so
  the number is capped (four proposed). A map that is mostly icons and lines is cheaper drawn
  as UI shapes (G10); a second camera is for previews and for minimaps of the real world.
- **Tests.** A golden scene with a view in a panel; views share pooled targets; a view masked to
  one layer draws only that layer.
- **Size.** M.

### UI

#### G16. A game UI toolkit

- **Today.** The menu kit (M9.2, ADR-0076) is immediate-mode: tick systems read it from the
  game's actions, and frame systems draw it. It has titles, text, buttons, binding rows,
  toggles, and sliders in one column, with focus moving by keys and pads, and a pointer that
  focuses, clicks, and drags sliders. The UI pass (M7.3) draws in views, each with a scale and a
  clip. `Input` has a text input mode. Fonts are bitmap fonts; a TrueType rasterizer is in the
  backlog. The debug UI's windows exist only in development builds and aren't styled for
  players.
- **Why games need it.** Cargo grids, refit screens with drag and drop, trade lists, a codex with
  scrolling text, tooltips on everything, map screens, mission logs, dialog windows with
  options, fleet panels, and bars over ships. Any game with depth needs most of these, and it is
  the largest piece of both games that Nadir lacks.
- **Design.** Grow the menu kit's immediate-mode model, which ADR-0076 chose, rather than add a
  retained tree of widgets:
  - **Layout.** Rows, columns, fixed-cell grids, and overlays, with padding, spacing, minimum and
    maximum sizes, and anchors to the screen's edges or to a world position, through
    `world_to_screen`, for labels over ships. Each widget's size from the last frame is kept by
    its id, so layout stays one pass a frame.
  - **Widgets.** Panels framed by nine-slice sprites (corners kept, edges and middle
    stretched), labels that wrap, rich text with colors and inline icons, images, buttons,
    toggles, sliders, progress bars, lists with selection, scroll areas (clipped with
    `UiView::clipped`, moved by the wheel, a drag, or a pad), tabs, text fields on the text
    input mode, tooltips, modal dialogs, context menus, and drag and drop.
  - **Drag and drop.** A payload of a game type; each target accepts or refuses it. A pad picks
    up with confirm, moves focus, and drops with confirm.
  - **Focus.** Moving focus to the nearest widget in the pressed direction, with a scope per
    window, as the kit does in its column today.
  - **Ids.** A hash of the label path, with explicit ids for list rows so they stay the same
    from frame to frame.
  - **Style.** A `UiStyle` from cooked data: fonts, colors, frames, spacing, reloaded while
    `cargo dev` runs.
  - **Determinism.** Replays don't record the pointer, so a click that changes the game must
    reach it as an action or an event that a replay records, as the menu kit's input already
    does.
  - **Budget.** A screen of 500 widgets in about 0.5 ms (to measure), with no allocation once
    warm.
- **Tests.** Layout tests with exact rectangles; focus moves; drag and drop by pointer and by
  pad; scroll limits; a golden scene of a reference screen; the allocation counter.
- **Decide first.** Whether it stays in the facade's `menu` module or becomes a crate of its own
  at layer 3, over `nadir-render` and `nadir-input` (a decision record either way); whether the
  debug UI shares its code.
- **Size.** L, which splits well: layout and containers (M), widgets (M), drag and drop with
  tooltips (S), and styles (S).

### Content and data

#### G17. Data tables: CSV, schemas, and references

- **Today.** The cook turns each `data/**/*.jsonc` into KBJ (Nadir's binary JSON) and checks
  that it parses; "what the value means is checked where the game loads it". There's no CSV
  reader.
- **Why games need it.** Both games are mostly data: thousands of items, weapons, hulls, skills,
  and missions. Game B keeps its balance numbers in spreadsheets and its logic in code, and
  designers edit spreadsheets. A weapon that names a projectile that doesn't exist should fail
  the cook, not the game 40 minutes into a session.
- **Design.**
  - **CSV.** A reader in `nadir-codec` for the cook only, as PNG and LDtk are: RFC 4180 (quoted
    fields, doubled quotes, LF or CRLF), UTF-8, and a header row; limits on rows, columns, and
    cell size; and a fuzz target with seeds. A cook job turns `data/<path>.csv` into a KBJ array
    of records keyed by the header.
  - **Schemas.** A `<table>.schema.jsonc` beside each table type gives each field's type (number,
    integer, boolean, string, enum, list, or a reference to another table's id), its range,
    whether it's required, and its default. The cook checks every table, the uniqueness of its
    ids, and every reference, and reports the file, row or line, and column. Schemas need none of
    the game's types, so the cook keeps its place in the dependency matrix.
  - **Meaning.** A test in the game loads every table through the game's own loaders: the schema
    catches typing mistakes fast, and the test catches what only the game knows.
  - **The cache.** A table's check depends on the tables it references, so the cook's
    incremental cache must check it again when one of those changes.
- **Tests.** The RFC's examples; the fuzz target; one test per schema error, with its exact
  message; a broken reference; the cache checking again after a referenced table changes.
- **Size.** M.

#### G18. Shapes and points authored with sprites

- **Today.** A sprite's sidecar file (`<stem>.sprite.jsonc`) gives its frames, pivot, and
  trimming. The Aseprite reader doesn't read slices (named rectangles that Aseprite exports). No
  sprite carries hit shapes or attachment points.
- **Why games need it.** Hull outlines for G2, weapon slots with their arcs and facings, engine
  positions, and muzzle points; Game B's study asks for a hull editor. Every character in an
  action game needs the same: hands, hit boxes, and spots for effects.
- **Design.**
  - The sidecar gains `"points"` (a name, a position, and an optional angle) and `"shapes"`
    (named polygons and circles), in a frame's pixels from the pivot, for each frame or for the
    whole sheet.
  - The Aseprite reader reads slices as named boxes and points.
  - The cook can trace a shape from a sprite's alpha channel: marching squares follow the
    outline, Douglas–Peucker simplification drops points within a tolerance, and a convex
    decomposition splits the result into G2's parts. The result goes in the incremental cache,
    and a shape in the sidecar replaces it.
  - The shapes and points go into the atlas file, whose version goes up, with new fixtures.
  - An editor view for shapes and points fits the studio planned for M12, which already manages
    assets.
- **Tests.** Traced squares, L shapes, and rings give the expected parts within the tolerance;
  every part is convex, and together they cover the outline; a malformed sidecar fails with its
  place; the atlas file's version bump with its fixtures.
- **Size.** M.

### Mods and saves

#### G19. Mods

- **Today.** A release build reads only `game.kpak`, or the loose files where there's no pack
  (ADR-0041). Mods wait for a decision record of their own: ADR-0087 made Cargobay (the user's
  own IDE) the place to write them, and left their design open. The planned scripts (M20) run
  without access to files, the OS, or the clock, under memory and time caps (ADR-0075), which is
  what a mod's scripts need.
- **Why games need it.** Game B's audience is built on mods, and its study warns that mod support
  is painful to add late. Any game that wants a long life gains from them.
- **Design** (a proposal for that decision record):
  - **Mounts.** The file system as a stack: the base pack first, then each enabled mod, as a pack
    built by the same cook or, in development, a loose folder, in load order. A read takes the
    highest source that has the path.
  - **Merging data.** Tables (G17) merge by id. A mod's record changes the fields it names; with
    `"$replace": true` it replaces the record, and with `"$remove": true` it removes it. New ids
    are added. A mod can replace a prefab by name or extend it, since prefabs already have
    `extends`.
  - **Manifest.** `mod.jsonc`: an id, a name, a version, the game versions it supports, its
    dependencies with version ranges, order hints, a kind (content, utility, or total
    conversion), and a script entry point. The order is a topological sort, ties broken by id; a
    missing dependency or a cycle fails with a message that names the mods.
  - **Scripts.** Each mod's scripts are Lunite modules under the same caps, each with its own
    environment. Hooks run in an order the engine defines, as Game B's source does: on load, on
    new game, after generation, and on game load.
  - **Priority registries.** A `Registry<K, V>` where providers register with a priority and the
    highest wins, as Game B's AI picks do, for scripts and for Rust.
  - **Saves.** A save records its mods and their versions (G20).
  - **Security.** A mod is outside input. Every parser it reaches is fuzzed with size caps
    already, its paths can't leave its folder (asset paths have no `..`), it loads no native
    code, and its scripts run under caps.
- **Tests.** Override order; each merge rule (change, replace, remove, add); dependency errors;
  damaged mod packs (the pack reader is fuzzed already); a save whose mod is gone.
- **Decide first.** All of it, in the decision record ADR-0087 calls for, including whether mods
  become a goal in the overview. Once mods exist, the data formats become a public API.
- **Size.** L, across `nadir-assets`, the cook, `nadir-scene`, the facade, and the script crate.

#### G20. Saves that survive content changes

- **Today.** Saves store `SaveId`s, only the components registered as saved, and a version that
  migrations upgrade. A load is all or nothing: "an unknown component or resource is an error",
  and a game fixes up an old save's data before restoring it.
- **Why games need it.** A patch can remove an item type, and a player can remove a mod in the
  middle of a campaign. Scripts and mods need somewhere to keep state per entity (Game B's
  entities carry a map of custom data). A save should say what content made it.
- **Design.**
  - The save records the game's version (as now) and its mods with their versions (G19).
  - A policy for components and resources the game no longer knows: `Error` (today's, the
    default), `KeepAside`, which keeps their raw values beside the entity and writes them back
    at the next save, so removing a mod and adding it back loses nothing, or `Drop`, which logs
    each type once.
  - A reflected `CustomData` component that maps string keys to values, for scripts and mods;
    M20.3's planned script state should share its shape.
  - Rebuilding what isn't saved stays where M9.7 put it: systems that run on entering `InGame`,
    which `Saves::loading` tells that a load is coming.
- **Tests.** The version 1 fixture still loads; each policy with an unknown component; a
  `KeepAside` round trip keeps the bytes; `CustomData` round trips; a save loaded without one of
  its mods warns.
- **Size.** S–M, with a migration if the save's layout changes.

### Tools and limits

#### G21. Debug drawing for games

- **Today.** F4's overlays (colliders, triggers, grids, paths, the hash, chunks, the camera) are
  the engine's, with "no public API". Games can add debug windows (`App::add_debug_window`) and
  console commands (`App::add_console_command`), but can't draw in the world.
- **Why games need it.** Tuning AI means seeing desired against actual heading, danger arcs,
  targets, sensor ranges, and what each ship has detected; Game B's developers built that
  overlay to debug steering. Economies show flows on the map.
- **Design.** A `DebugDraw` resource in development builds only, compiled out of release builds
  (which `cargo xtask release-no-dev` checks): lines, arrows, circles, arcs, rectangles, and
  text, each with a color and a lifetime of one frame or N ticks, in world or screen space, in
  front of every sprite. `App::add_debug_overlay(name)` adds a checkbox to F4, and a system
  draws only while its box is ticked. It draws with G10's strips, or with today's thin sprites
  until G10 lands. As built in M14.5, F4's overlays and the game's marks draw their lines as
  strips in the UI, a pixel of the window wide at any zoom, over the game's HUD and under the
  debug windows (ADR-0125).
- **Tests.** Nothing drawn while the box is off; lifetimes; no allocation in a steady frame; not
  in a release build's dependency tree.
- **Size.** S.

#### G22. Larger worlds

- **Today.** Collision's tests hold within ±65,536 px. Past about 2^17 px (131,072 px), a query
  can miss a collider by more than collision's 0.01 px tolerance, a backlog item whose fix is
  described. Positions are `f32`, whose step at 1,000,000 px is 0.0625 px, enough to show as
  jitter in slow movement.
- **Why games need it.** A large sector map (Game B) or wide galaxies (Game A).
- **Design.** Four options, from least to most change:
  1. Keep each level within ±65,536 px and give each mode its own scale: a campaign map's units
     needn't be a battle's pixels. This needs no engine change.
  2. Fix the backlog item: widen queries by a few `f32` steps of the moved collider's
     coordinates and of the widest collider in the hash.
  3. Move the origin with the camera, which touches saves, replays, and interpolation.
  4. Positions in `f64`, which touches almost everything.

  The recommendation is the first two.
- **Size.** S for the first two.

## Part 4: shared gameplay libraries (candidates)

Both studies need these, and many games of other genres would too, but they are rules of play
rather than engine services. Nadir's rule is that the game pulls features in, so the
recommendation is to write each one in the first game, shaped so that it doesn't depend on that
game, and move it into the engine only when a second game uses it.

### L1. Stats and modifiers

- **Who needs it.** Game A's stat engine, which both studies call the core that every other
  system reads; Game B's hull modifications, skills, and market conditions; any game with role
  play elements.
- **Shape.** A `StatBlock` per entity: a base value per stat plus modifiers, each with a source
  id, an operation (flat, percent added, multiplier, or a custom stacking group with its own
  rule), a value, conditions as tag masks, and an expiry tick through G5. A fixed order of
  evaluation and caps per stat. A list of contributions per stat, for tooltips and for
  debugging (Game A's `/showstatsources`). Marks on changed stats, so only those are
  recalculated. Reflected, so it saves and shows in the inspector.
- **Where.** A crate that depends on `nadir-core` alone, or a module in the game. As built in
  M17.5, it is the crate `nadir-stats`, with the component `Stats` in the facade (ADR-0137).
- **Size.** M.

### L2. Rules, dialog, and scoped memory

- **Who needs it.** Game B runs nearly every interaction outside its two maps on a rule table: a
  trigger and conditions pick the best-matching rule, which runs commands, and memory at several
  scopes (global, faction, entity, person) whose entries expire. Quest and dialog systems in any
  narrative game have the same shape.
- **Shape.** Rule tables from G17's CSV or JSONC; matching by trigger, then by the most specific
  conditions; commands as Rust functions registered by name, or as script functions (M20.3 lets
  Rust add functions to scripts); memory scopes with expiry through G5; tables reloaded while
  `cargo dev` runs.
- **Where.** On top of M20 and G17.
- **Size.** M.

## Part 5: order, risks, and limits of this note

### Build order

Engine work, grouped so that each group unblocks the next:

| Group | Gaps | What it unblocks |
| :- | :- | :- |
| 1. Combat foundations | G1, G2, G8, G12, G21 | Ships that turn, exact hits, glowing effects, large scenes, and AI tuning |
| 2. Effects and AI | G9, G10, G7, G6 | Trails, explosions, shields, beams, steering, and routes |
| 3. Screens and data | G16, G17, G18, G15 | Refit, trade, codex, and map screens; checked data; authored hulls |
| 4. Campaign and time | G3, G4, G5, G11 | Speed buttons, campaign and battle modes, schedules, zooming out |
| 5. Polish and community | G13, G14, G19, G20, G22 | Bloom and distortion, lighting, mods, and saves that survive them |

Both games can start before any gap closes: Game A's stat engine, economy, and galaxy graph,
and Game B's flux and armor rules, are game code that unit tests can check with no window.

### Risks

- **The UI toolkit's size.** G16 is the largest piece of work here, and both games' screens wait
  on it.
- **Polygons in collision.** The collision spec holds many exact rules about tolerance, order,
  and precision far from the origin, and G2 must keep every one of them.
- **Metal doubles shader work.** Every new program in G8 to G15 needs an MSL twin and a parity
  test once M10 lands, so effects cost more than their GLSL alone.
- **Mods freeze formats.** Once mods exist, data tables, prefabs, and the script API become
  public, and changing them breaks other people's work.
- **Budgets are unmeasured.** Projectiles, particles, and AI ships against 5,000 entities and
  10,000 sprites stay guesses until M11.6 names the minimum-spec machine.
- **Game risks the engine can't remove.** Game B's study names combat AI quality and the balance
  of armor and flux; Game A's names the amount of content. Both are game work.

### Facts, assumptions, and unknowns

- **Facts.** What Nadir has comes from `docs/` and the code at `e743602`. The games' rules come
  from the two studies, which mark their engine recommendations as inferences, not as the
  original games' code.
- **Assumptions.** Both games are top-down 2D with sprite art; each loads one map or battle at a
  time; fleets are tens of ships a side, not hundreds; sizes are rough estimates on the
  overview's scale.
- **Unknowns.** Whether 5,000 entities fit in 4 ms on the minimum-spec machine (M11.6); when
  scripts arrive, since M20 waits for a Lunite release; whether rotated pixel art looks good
  enough, or the games need painted art and G11's linear filtering, which only an art test can
  show; and the second study's own unknowns, such as how its source game merges modded tables.
