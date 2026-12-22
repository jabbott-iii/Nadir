# nadir-collision

Kinematic collision, spatial queries, pathfinding and steering for
top-down 2D games: box, circle and convex polygon colliders, a grid of
solid tiles, a spatial hash, move-and-slide, casts, overlap queries,
triggers, A*, flow fields, steering behaviors and local avoidance.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine
for top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games use it through
[nadir_engine](https://crates.io/crates/nadir_engine), which re-exports it
as `nadir::collision`, fills its world from the entities' colliders each
tick and moves them with it; depend on it directly to use it on its own.

## Status

Version 0.5: the API will change before 1.0.

Built:

- box and circle colliders, solid or trigger, on 32 layers;
- convex polygon colliders of 3 to 16 points, turned by a rotation given
  at each rebuild, which the overlap queries, triggers, casts and
  move-and-slide meet by their turned outline;
- bodies of several colliders, given one id, such as a concave hull's
  convex parts: a move, a cast that ignores one of them, or a trigger
  never meets another of them;
- a tile grid of solid cells;
- a uniform spatial hash, rebuilt each tick, whose buffers are kept;
- move-and-slide, which stops at solids and slides along walls without
  snagging on the seams between tiles, and does not tunnel through thin
  walls;
- casts (a segment, a moving box, a moving circle), which give where they
  touch what they hit and, for a polygon, its edge; and overlap queries (a
  point, a box, a circle, the nearest collider);
- triggers: which pairs began and stopped overlapping, tick by tick, the
  searches of 1,000 triggers or more split across a job pool's workers if
  you give it one;
- A* on the tile grid, 8-connected with no corner cut, its path smoothed
  for an agent's box, and a queue that searches many agents' requests a
  budget of expansions a tick;
- flow fields: the way to one goal from every cell, for a crowd;
- steering: seek, flee, arrive, orbit, follow a path and pursue, each a
  pure function giving a desired velocity; the intercept point for
  leading a moving target; and local avoidance, which turns a desired
  velocity aside from at most eight neighbors and from danger zones by
  trying 16 directions round it, with the same bits on every system.

Not yet:

- tiles other than full cells, such as half cells and diagonal walls.

Movement is kinematic: there is no rigid-body physics. Move-and-slide
moves boxes and circles: a polygon it moves moves as the square that
holds it at every rotation. Casts and moves meet a polygon as it was
turned at the rebuild, and nothing sweeps a polygon as it turns.

## Usage

```toml
[dependencies]
nadir-collision = "0.5"
nadir-core = "0.5"
```

Positions, sizes and cells are nadir-core's `Vec2`, `IVec2` and `Rect`, so
add it too. Units are pixels, with +X right and +Y down.

A box walks into a wall of tiles, stops against it, and slides on along
it:

```rust
use nadir_collision::{Collider, CollisionWorld, Obstacle, Shape, TileGrid, move_and_slide};
use nadir_core::{IVec2, Vec2};

// 8 × 8 cells of 16 px, with a wall down column 4, from x = 64 to 80.
let mut grid = TileGrid::new(8, 8, 16.0, Vec2::ZERO);
for y in 0..8 {
    grid.set_solid(IVec2::new(4, y), true);
}
let mut world = CollisionWorld::new();
world.set_grid(grid);

// One collider, with an id of yours and its entity's position. Its box is
// 8 px wide, and sits on the entity's feet.
let player = Collider {
    offset: Vec2::new(0.0, -4.0),
    ..Collider::solid(Shape::Aabb { half: Vec2::splat(4.0) })
};
let start = Vec2::new(40.0, 60.0);
world.rebuild([(7, start, player)]);

// 30 px right and 2 down: the wall stops the X, not the Y.
let mut contacts = Vec::new();
let end = move_and_slide(&world, 0, start, Vec2::new(30.0, 2.0), &mut contacts);
assert_eq!(end, Vec2::new(60.0, 62.0));
assert_eq!(contacts[0].obstacle, Obstacle::Tile(IVec2::new(4, 3)));
```

A line of sight is a cast of a segment; it gives the first solid in the
way:

```rust
use nadir_collision::{CollisionWorld, LayerMask, Obstacle, TileGrid};
use nadir_core::{IVec2, Vec2};

let mut grid = TileGrid::new(8, 8, 16.0, Vec2::ZERO);
grid.set_solid(IVec2::new(4, 3), true);
let mut world = CollisionWorld::new();
world.set_grid(grid);

let hit = world
    .segment(Vec2::new(8.0, 56.0), Vec2::new(120.0, 56.0), LayerMask::ALL, None)
    .expect("the tile is in the way");
assert_eq!(hit.obstacle, Obstacle::Tile(IVec2::new(4, 3)));
assert_eq!(hit.normal, Vec2::new(-1.0, 0.0));
assert_eq!(hit.point, Vec2::new(64.0, 56.0));
```

Steering gives a desired velocity, which avoidance turns aside from what
is in the way:

```rust
use nadir_collision::{Agent, Arrival, Neighbor, arrive, avoid};
use nadir_core::Vec2;

// A ship of 8 px heads for (200, 0) at 100 px/s, and another comes head on.
let ship = Agent::new(Vec2::ZERO, 8.0);
let goal = Vec2::new(200.0, 0.0);
let desired = arrive(ship.position, goal, 100.0, Arrival::new(20.0, 0.5));
let other = Neighbor {
    position: Vec2::new(60.0, 0.0),
    velocity: Vec2::new(-100.0, 0.0),
    radius: 8.0,
};
let velocity = avoid(&ship, desired, &[other], &[]);
// It keeps right, down the screen, at the speed it wanted.
assert!(velocity.y > 0.0);
assert!((velocity.length() - 100.0).abs() < 1e-3);
```

## Documentation

- API reference: https://docs.rs/nadir-collision
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/collision.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
