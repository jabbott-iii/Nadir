// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Levels in groups (ADR-0144): one beside the main group's, what an unloaded
//! group takes with it, the levels that systems ask for between ticks, and
//! what of them is drawn.

use nadir_assets::FinalizeCtx;
use nadir_core::Rect;
use nadir_core::time::Tick;
use nadir_ecs::FixedStage;

use super::*;
use crate::{Parent, TickStats};

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The group of the tests' battle, beside the main one.
const BATTLE: Group = Group(1);

/// The group that the prefab of the arena's buoy gives it.
const BUOYS: Group = Group(9);

const MEADOW_COLOR: Color = Color::rgb(10, 20, 30);
const ARENA_COLOR: Color = Color::rgb(40, 50, 60);

/// An app with the meadow in the main group and the arena in the battle's.
fn meadow_and_arena() -> App {
    let mut app = app(true);
    app.load_level("meadow").expect("the meadow");
    app.load_level_into("arena", BATTLE).expect("the arena");
    app
}

/// The name of the level of `group`, if it has one.
fn level_in(app: &App, group: Group) -> Option<String> {
    let current = app.world().resource::<CurrentLevel>();
    let level = current.in_group(group);
    level.map(|level| level.name().to_string())
}

/// The entities of the level of `group`, which has one.
fn entities_in(app: &App, group: Group) -> Vec<Entity> {
    let current = app.world().resource::<CurrentLevel>();
    let level = current.in_group(group).expect("its level");
    level.entities().to_vec()
}

fn alive(app: &App, entities: &[Entity]) -> Vec<bool> {
    let world = app.world();
    entities.iter().map(|&it| world.is_alive(it)).collect()
}

/// The cells that are solid in the grid in use.
fn walls(app: &App) -> Vec<IVec2> {
    let collisions = app.world().resource::<Collisions>();
    let grid = collisions.grid();
    let cells = (0..3).flat_map(|y| (0..4).map(move |x| IVec2::new(x, y)));
    cells.filter(|&cell| grid.is_solid(cell)).collect()
}

fn meadow_walls() -> [IVec2; 2] {
    [IVec2::new(0, 0), IVec2::new(3, 2)]
}

fn arena_walls() -> [IVec2; 1] {
    [IVec2::new(1, 0)]
}

/// Whether the asset server holds a file at `path`, as an atlas or a level.
fn is_held(app: &App, path: &str) -> bool {
    let server = app.world().resource::<AssetServer>();
    let level = server.assets::<Level>().and_then(|it| it.handle(path));
    let atlas = server.assets::<Atlas>().and_then(|it| it.handle(path));
    level.is_some() || atlas.is_some()
}

#[test]
fn a_level_loads_into_a_group_beside_the_main_one() {
    let app = meadow_and_arena();
    let world = app.world();
    let current = world.resource::<CurrentLevel>();
    let arena = current.in_group(BATTLE).expect("the arena");
    assert_eq!((arena.name(), arena.background()), ("arena", ARENA_COLOR));
    // The resource's own methods tell of the main group's.
    assert_eq!(current.name(), Some("meadow"));
    assert_eq!(current.background(), Some(MEADOW_COLOR));
    let meadow = current.in_group(Group::MAIN).expect("the meadow");
    assert_eq!(meadow.name(), "meadow");
    assert_eq!(current.entities(), meadow.entities());
    assert_eq!(current.tile_layers(), meadow.tile_layers());
    assert!(current.in_group(BUOYS).is_none());

    // A tall tile, a stone and a buoy, each at its place. They are in the
    // battle's group, but the buoy, whose prefab says otherwise.
    let (own, transforms) = (world.read::<Group>(), world.read::<Transform>());
    let placed = |level: &LoadedLevel| -> Vec<(Option<Group>, Vec2)> {
        let entities = level.entities().iter();
        let at = |entity| transforms.get(entity).expect("a place").position;
        let placed = entities.map(|&entity| (own.get(entity).copied(), at(entity)));
        placed.collect()
    };
    assert_eq!(
        placed(arena),
        [
            (Some(BATTLE), Vec2::new(8.0, 32.0)),
            (Some(BATTLE), Vec2::new(24.0, 24.0)),
            (Some(BUOYS), Vec2::new(8.0, 8.0)),
        ]
    );
    // Those of the main group's level need none.
    assert!(placed(meadow).iter().all(|(group, _)| group.is_none()));
    assert_eq!(placed(meadow).len(), 3);
    let colliders = world.read::<Collider>();
    let stone = colliders.get(arena.entities()[1]).expect("its collider");
    assert_eq!(stone.0.offset, Vec2::new(2.0, 0.0));

    let layers = world.resource::<TileLayers>();
    let &[ground] = arena.tile_layers() else {
        panic!("one layer: {:?}", arena.tile_layers());
    };
    let ground = layers.get(ground.tiles).expect("the arena's layer");
    assert_eq!(ground.size(), UVec2::new(2, 2));
    assert_eq!(ground.get(IVec2::new(1, 0)), Some(Tile::new(0)));
    assert_eq!(layers.len(), 2);
}

#[test]
fn a_level_s_grid_is_in_use_while_no_group_before_its_own_has_one_that_runs() {
    let mut app = meadow_and_arena();
    assert_eq!(walls(&app), meadow_walls());
    app.world().resource_mut::<Groups>().stop(Group::MAIN);
    app.update(TICK, &[]);
    assert_eq!(walls(&app), arena_walls());
    // One that loads while the map sleeps is in use at once, and its group's
    // next level, which has none, leaves an empty one.
    app.load_level_into("pond", BATTLE).expect("the pond");
    assert_eq!(walls(&app), []);
    app.load_level_into("arena", BATTLE).expect("the arena");
    assert_eq!(walls(&app), arena_walls());
    app.unload_group(BATTLE);
    assert_eq!(walls(&app), []);
    app.world().resource_mut::<Groups>().start(Group::MAIN);
    app.update(TICK, &[]);
    assert_eq!(walls(&app), meadow_walls());
}

#[test]
fn a_group_s_next_level_replaces_its_last_one_alone() {
    let mut app = meadow_and_arena();
    let (meadow, arena) = (entities_in(&app, Group::MAIN), entities_in(&app, BATTLE));
    let burn = app.world().resource::<Clips>().find("tiles/flame/burn");
    assert!(burn.is_some() && is_held(&app, "levels/arena.klvl"));

    app.load_level_into("pond", BATTLE).expect("the pond");
    assert_eq!(level_in(&app, BATTLE).as_deref(), Some("pond"));
    assert_eq!(level_in(&app, Group::MAIN).as_deref(), Some("meadow"));
    // The buoy went with the level that spawned it, though in another group.
    assert_eq!(alive(&app, &arena), [false; 3]);
    assert_eq!(alive(&app, &meadow), [true; 3]);
    assert_eq!(app.world().resource::<TileLayers>().len(), 1);
    // The arena's file goes; the atlas and its clips are the meadow's too.
    assert!(!is_held(&app, "levels/arena.klvl") && is_held(&app, "levels/pond.klvl"));
    assert!(is_held(&app, "levels/meadow.klvl") && is_held(&app, "atlas/tiles.kbj"));
    let clip = app.world().resource::<Clips>().find("tiles/flame/burn");
    assert_eq!(clip, burn);

    // And the other way round: the battle's level stays as the map's goes.
    app.load_level_into("arena", BATTLE).expect("the arena");
    let arena = entities_in(&app, BATTLE);
    assert!(unload_level(app.world_mut()));
    assert_eq!(level_in(&app, Group::MAIN), None);
    assert_eq!(alive(&app, &meadow), [false; 3]);
    assert_eq!(alive(&app, &arena), [true; 3]);
    assert!(!is_held(&app, "levels/meadow.klvl") && is_held(&app, "atlas/tiles.kbj"));
    assert!(app.world().resource::<Clips>().find("tiles/flame/burn") == burn);
    app.unload_group(BATTLE);
    assert!(app.world().resource::<Clips>().is_empty());
    assert!(!is_held(&app, "atlas/tiles.kbj"));
}

#[test]
fn a_level_is_in_one_group_at_a_time() {
    let mut app = meadow_and_arena();
    let meadow = entities_in(&app, Group::MAIN);
    assert_eq!(
        app.load_level_into("arena", Group(2)),
        Err(LevelError::InUse {
            name: "arena".to_string(),
            group: BATTLE,
        })
    );
    assert_eq!(level_in(&app, BATTLE).as_deref(), Some("arena"));
    assert_eq!(level_in(&app, Group(2)), None);
    // The main group's level goes before one that is in use is refused, as
    // before any that can't be loaded.
    let refused = app.load_level("arena").expect_err("it is the battle's");
    assert_eq!(
        refused.to_string(),
        "the level `arena` is in the group 1 already, and can be in one group at a time"
    );
    assert_eq!(level_in(&app, Group::MAIN), None);
    assert_eq!(alive(&app, &meadow), [false; 3]);

    // Its own group loads it again, as a battle that is fought again does.
    let before = entities_in(&app, BATTLE);
    app.load_level_into("arena", BATTLE).expect("the arena");
    assert_eq!(alive(&app, &before), [false; 3]);
    // Once it is gone there, another group can have it.
    app.load_level_into("pond", BATTLE).expect("the pond");
    app.load_level("arena").expect("the arena");
    assert_eq!(level_in(&app, Group::MAIN).as_deref(), Some("arena"));
}

#[test]
fn a_level_that_cannot_load_into_a_group_leaves_the_others_as_they_are() {
    let mut app = meadow_and_arena();
    let meadow = entities_in(&app, Group::MAIN);
    for name in ["haunted", "nowhere", "../pond"] {
        app.load_level_into(name, BATTLE).expect_err(name);
        assert_eq!(level_in(&app, BATTLE), None, "{name}");
        assert_eq!(level_in(&app, Group::MAIN).as_deref(), Some("meadow"));
        assert_eq!(alive(&app, &meadow), [true; 3]);
        assert_eq!(app.world().entity_count(), 3);
        assert_eq!(app.world().resource::<TileLayers>().len(), 1);
        assert_eq!(walls(&app), meadow_walls());
        assert!(!is_held(&app, "levels/haunted.klvl"));
    }
}

// -- unloading a group -------------------------------------------------------------

/// A child of `parent`, at no offset.
fn child_of(parent: Entity) -> Parent {
    Parent {
        entity: parent,
        offset: Vec2::ZERO,
        rotation: 0.0,
    }
}

#[test]
fn unloading_a_group_removes_its_entities_and_its_level_and_no_others() {
    let mut app = meadow_and_arena();
    let (meadow, arena) = (entities_in(&app, Group::MAIN), entities_in(&app, BATTLE));
    let world = app.world_mut();
    // A ship with a turret, which has no group of its own, and a beacon on
    // it that is in another group; a fleet on the map, and a pod on it that
    // is in the battle.
    let ship = world.spawn().with(BATTLE).id();
    let turret = world.spawn().with(child_of(ship)).id();
    let beacon = world.spawn().with(child_of(ship)).with(Group(2)).id();
    let fleet = world.spawn().id();
    let pod = world.spawn().with(child_of(fleet)).with(BATTLE).id();
    // A flag on the arena's tall tile, which goes first.
    let flag = world.spawn().with(child_of(arena[0])).id();
    {
        // The arena's stone joins the map, and the meadow's the battle.
        let mut groups = world.write::<Group>();
        groups.insert(arena[1], Group::MAIN);
        groups.insert(meadow[1], BATTLE);
    }
    // What the game loaded for the battle alone, and for good.
    {
        let mut server = world.resource_mut::<AssetServer>();
        server.load_in::<Level>("levels/pond.klvl", Scope::Group(1));
        server.load_in::<Level>("levels/haunted.klvl", Scope::Global);
    }
    world.resource_mut::<Groups>().stop(BATTLE);

    app.unload_group(BATTLE);
    assert_eq!(
        alive(&app, &[ship, turret, beacon, fleet, pod, flag]),
        [false, false, true, true, false, false]
    );
    // What a level spawned goes with it, whatever its group: the stone that
    // joined the map, and the buoy. The meadow's stone went with the battle.
    assert_eq!(alive(&app, &arena), [false; 3]);
    assert_eq!(alive(&app, &meadow), [true, false, true]);
    assert_eq!(app.world().entity_count(), 4);
    assert_eq!(level_in(&app, BATTLE), None);
    assert_eq!(level_in(&app, Group::MAIN).as_deref(), Some("meadow"));
    assert_eq!(app.world().resource::<TileLayers>().len(), 1);
    assert!(!is_held(&app, "levels/arena.klvl") && !is_held(&app, "levels/pond.klvl"));
    assert!(is_held(&app, "levels/meadow.klvl") && is_held(&app, "levels/haunted.klvl"));
    // The group is stopped still, for what joins it next.
    assert!(!app.world().resource::<Groups>().is_running(BATTLE));

    // A group with nothing in it, and one with no level.
    app.unload_group(Group(7));
    assert_eq!(app.world().entity_count(), 4);
    {
        let mut server = app.world().resource_mut::<AssetServer>();
        server.load_in::<Level>("levels/pond.klvl", Scope::Group(2));
    }
    assert!(is_held(&app, "levels/pond.klvl"));
    app.unload_group(Group(2));
    assert_eq!(alive(&app, &[beacon, fleet]), [false, true]);
    assert!(!is_held(&app, "levels/pond.klvl"));
    // The main group: all that has no group, and its level.
    app.unload_group(Group::MAIN);
    assert_eq!(app.world().entity_count(), 0);
    assert_eq!(level_in(&app, Group::MAIN), None);
}

#[test]
fn a_level_loaded_between_ticks_has_the_grid_that_the_groups_ask_for_by_then() {
    let mut app = app(true);
    app.load_level("meadow").expect("the meadow");
    app.update(TICK, &[]);
    assert_eq!(walls(&app), meadow_walls());
    app.world().resource_mut::<Groups>().sleep(Group::MAIN);
    app.load_level_into("arena", BATTLE).expect("the arena");
    assert_eq!(walls(&app), arena_walls(), "before the next tick");
    app.world().resource_mut::<Groups>().wake(Group::MAIN);
    app.unload_group(BATTLE);
    assert_eq!(walls(&app), meadow_walls());
    // The ticks go on with it.
    app.update(TICK, &[]);
    assert_eq!(walls(&app), meadow_walls());
}

/// The groups of the colliders that the last tick's first game system found.
struct Found(Vec<Group>);

#[test]
fn a_battle_s_first_tick_finds_no_collider_of_the_map_that_sleeps() {
    let mut app = app(true)
        .insert_resource(Found(Vec::new()))
        .add_fixed_system(FixedStage::Input, "look", |world: &World, _: &Tick| {
            let collisions = world.resource::<Collisions>();
            let groups = EntityGroups::new(world);
            let mut found = Vec::new();
            let around = Rect::new(Vec2::splat(-100.0), Vec2::splat(100.0));
            collisions.world().aabb(around, LayerMask::ALL, &mut found);
            let found = found.iter().map(|&index| collisions.entity(index));
            let mut found: Vec<Group> = found.map(|entity| groups.group(entity)).collect();
            found.sort_unstable();
            found.dedup();
            world.resource_mut::<Found>().0 = found;
        });
    app.load_level("meadow").expect("the meadow");
    app.update(TICK * 2, &[]);
    assert_eq!(app.world().resource::<Found>().0, [Group::MAIN]);
    // The arena's load puts its grid in use before a tick has seen the map
    // asleep.
    app.world().resource_mut::<Groups>().sleep(Group::MAIN);
    app.load_level_into("arena", BATTLE).expect("the arena");
    let rock = Collider::solid(Shape::Circle { radius: 4.0 });
    let rock = app.world_mut().spawn().with(rock).with(BATTLE);
    rock.with(Transform::default()).id();
    app.update(TICK, &[]);
    assert_eq!(app.world().resource::<Found>().0, [BATTLE]);
}

#[test]
fn a_level_loaded_asleep_has_its_grid_in_the_tick_after_its_group_wakes() {
    let mut app = app(true);
    app.world().resource_mut::<Groups>().sleep(BATTLE);
    app.load_level_into("arena", BATTLE).expect("the arena");
    assert_eq!(walls(&app), []);
    // No tick has seen the group asleep.
    app.world().resource_mut::<Groups>().wake(BATTLE);
    app.update(TICK, &[]);
    assert_eq!(walls(&app), arena_walls());
}

#[test]
fn a_battle_over_before_a_tick_has_seen_it_leaves_the_map_its_grid() {
    let mut app = app(true);
    app.load_level("meadow").expect("the meadow");
    app.update(TICK, &[]);
    app.world().resource_mut::<Groups>().sleep(Group::MAIN);
    app.load_level_into("arena", BATTLE).expect("the arena");
    assert_eq!(walls(&app), arena_walls());
    // A grid that the game gives the sleeping map waits for it.
    let own = TileGrid::new(1, 1, 16.0, Vec2::ZERO);
    app.world()
        .resource_mut::<Collisions>()
        .set_grid(own.clone());
    assert_eq!(walls(&app), arena_walls());
    app.world().resource_mut::<Groups>().wake(Group::MAIN);
    app.update(TICK, &[]);
    let collisions = app.world().resource::<Collisions>();
    assert_eq!(
        (collisions.grid().width(), collisions.grid().height()),
        (1, 1)
    );
}

#[test]
fn a_texture_that_failed_is_found_in_the_level_of_any_group() {
    let ground = "atlas/tiles/ground.tiles.qoi";
    let mut files = files();
    files.remove(ground);
    let server = AssetServer::with_source(Memory(files), OnFailure::Nothing);
    let mut app = App::new(Config::default())
        .insert_resource(server)
        .collision_layers(&["World"]);
    let failed = |app: &App| {
        let mut server = app.world().resource_mut::<AssetServer>();
        server.finish_all_loads(&mut FinalizeCtx::new());
        drop(server);
        failed_texture(app.world())
    };
    app.load_level("pond").expect("the pond");
    assert_eq!(failed(&app), None, "the pond has no texture");
    app.load_level_into("arena", BATTLE).expect("the arena");
    let error = LevelError::Load {
        path: ground.to_string(),
        error: AssetError::NotFound,
    };
    assert_eq!(failed(&app), Some(("arena".to_string(), error)));
}

// -- asked for by systems ----------------------------------------------------------

/// What the next tick asks of the groups.
struct Ask(Option<fn(&mut Groups)>);

/// The levels of the main group and of the battle's, as each tick found them.
#[derive(Default)]
struct Seen(Vec<[Option<String>; 2]>);

/// An app with the meadow, whose ticks note the levels that they find, and
/// whose next one asks for what `ask` does.
fn that_asks(ask: fn(&mut Groups)) -> App {
    let mut app = app(true)
        .insert_resource(Ask(Some(ask)))
        .insert_resource(Seen::default())
        .add_fixed_system(FixedStage::Input, "see", |world: &World, _: &Tick| {
            let current = world.resource::<CurrentLevel>();
            let name = |group| {
                let level = current.in_group(group);
                level.map(|level: &LoadedLevel| level.name().to_string())
            };
            let found = [name(Group::MAIN), name(BATTLE)];
            world.resource_mut::<Seen>().0.push(found);
        })
        .add_fixed_system(FixedStage::Gameplay, "ask", |world: &World, _: &Tick| {
            let ask = world.resource_mut::<Ask>().0.take();
            if let Some(ask) = ask {
                ask(&mut world.resource_mut::<Groups>());
            }
        });
    app.load_level("meadow").expect("the meadow");
    app
}

/// The levels that a tick found, as [`Seen`] has them.
fn found(main: Option<&str>, battle: Option<&str>) -> [Option<String>; 2] {
    [main, battle].map(|name| name.map(str::to_string))
}

#[test]
fn a_level_that_a_tick_asks_for_is_there_in_the_next_one() {
    for frames in [&[3][..], &[1, 1, 1], &[1, 0, 2]] {
        let mut app = that_asks(|groups| groups.load_level_into("arena", BATTLE));
        for &ticks in frames {
            app.update(TICK * ticks, &[]);
            assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
        }
        let with = found(Some("meadow"), Some("arena"));
        assert_eq!(
            app.world().resource::<Seen>().0,
            [found(Some("meadow"), None), with.clone(), with],
            "{frames:?}"
        );
    }
}

#[test]
fn what_a_tick_asks_for_is_made_in_its_order() {
    type Case = (fn(&mut Groups), Option<&'static str>, Option<&'static str>);
    let cases: [Case; 4] = [
        (
            |groups| {
                groups.load_level_into("arena", BATTLE);
                groups.unload(BATTLE);
            },
            Some("meadow"),
            None,
        ),
        (
            |groups| {
                groups.unload(BATTLE);
                groups.load_level_into("arena", BATTLE);
                groups.load_level_into("pond", BATTLE);
            },
            Some("meadow"),
            Some("pond"),
        ),
        (
            // The arena can be the map's once the battle has another.
            |groups| {
                groups.load_level_into("arena", BATTLE);
                groups.load_level_into("pond", BATTLE);
                groups.load_level_into("arena", Group::MAIN);
            },
            Some("arena"),
            Some("pond"),
        ),
        (|groups| groups.unload(Group::MAIN), None, None),
    ];
    for (index, (ask, main, battle)) in cases.into_iter().enumerate() {
        let mut app = that_asks(ask);
        app.update(TICK * 2, &[]);
        assert_eq!(app.states().take_failure(), None, "case {index}");
        let seen = &app.world().resource::<Seen>().0;
        assert_eq!(seen[1], found(main, battle), "case {index}");
    }
}

#[test]
fn a_level_asked_for_that_cannot_load_ends_the_run_and_the_rest_is_made() {
    let mut app = that_asks(|groups| {
        groups.load_level_into("nowhere", BATTLE);
        groups.load_level_into("haunted", Group(2));
        groups.load_level_into("arena", Group(3));
    });
    app.update(TICK * 2, &[]);
    assert_eq!(level_in(&app, BATTLE), None);
    assert_eq!(level_in(&app, Group(3)).as_deref(), Some("arena"));
    // The first is what `App::run` ends with.
    let failure = app.states().take_failure().expect("the failure");
    assert_eq!(
        failure,
        Error::Level {
            name: "nowhere".to_string(),
            error: Box::new(LevelError::Load {
                path: "levels/nowhere.klvl".to_string(),
                error: AssetError::NotFound,
            }),
        }
    );
    app.update(TICK, &[]);
    assert_eq!(app.states().take_failure(), None, "once");
}

// -- drawing -----------------------------------------------------------------------

/// The cells across of each tile layer that the last frame draws, which tell
/// the meadow's, 4, from the arena's, 2; and its clear color.
fn drawn(app: &App) -> (Vec<u32>, Color) {
    let world = app.world();
    let frame = world.resource::<RenderFrame>();
    let layers = world.resource::<TileLayers>();
    let across = |draw: &TileLayerDraw| layers.get(draw.tiles).expect("a layer").size().x;
    (frame.tile_layers.iter().map(across).collect(), frame.clear)
}

#[test]
fn a_hidden_group_s_level_is_not_drawn_nor_is_its_background() {
    /// The game's own color, and one that it sets later.
    const OWN: Color = Color::rgb(7, 8, 9);
    const LATER: Color = Color::rgb(70, 80, 90);
    let set_clear = |app: &App, color| app.world().resource_mut::<RenderFrame>().clear = color;
    let groups = |app: &App, tell: fn(&mut Groups)| tell(&mut app.world().resource_mut::<Groups>());
    let mut app = app(true);
    set_clear(&app, OWN);
    app.load_level_into("arena", BATTLE).expect("the arena");
    app.load_level("meadow").expect("the meadow");

    // The lowest-numbered group's first, whichever loaded first.
    let next = |app: &mut App| {
        app.update(TICK, &[]);
        drawn(app)
    };
    assert_eq!(next(&mut app), (vec![4, 2], MEADOW_COLOR));
    groups(&app, |groups| groups.hide(Group::MAIN));
    assert_eq!(next(&mut app), (vec![2], ARENA_COLOR));
    // Nothing is left to draw: the game's own color is back.
    groups(&app, |groups| groups.hide(BATTLE));
    assert_eq!(next(&mut app), (vec![], OWN));
    assert_eq!(next(&mut app), (vec![], OWN));
    groups(&app, |groups| groups.show(Group::MAIN));
    assert_eq!(next(&mut app), (vec![4], MEADOW_COLOR));
    // A color that the game sets as it hides the last level stays.
    groups(&app, |groups| groups.hide(Group::MAIN));
    set_clear(&app, LATER);
    assert_eq!(next(&mut app), (vec![], LATER));
    assert_eq!(next(&mut app), (vec![], LATER));
    // It is the game's own from then on, whatever level covers it meanwhile.
    groups(&app, |groups| groups.show(BATTLE));
    assert_eq!(next(&mut app), (vec![2], ARENA_COLOR));
    app.unload_group(BATTLE);
    assert_eq!(app.world().resource::<RenderFrame>().clear, LATER);
    assert_eq!(next(&mut app), (vec![], LATER));
    // A stopped group's level is drawn.
    groups(&app, |groups| groups.show(Group::MAIN));
    groups(&app, |groups| groups.stop(Group::MAIN));
    assert_eq!(next(&mut app), (vec![4], MEADOW_COLOR));
}

/// Nor do a steady frame's other systems allocate for them: this is the whole
/// frame, as in the test of a group asleep without a level.
#[cfg(feature = "dev")]
#[test]
fn a_steady_frame_of_two_levels_one_of_them_asleep_allocates_nothing() {
    use nadir_platform::{AllocCounts, thread_alloc_counts};

    let mut app = meadow_and_arena();
    app.world().resource_mut::<Groups>().sleep(Group::MAIN);
    for _ in 0..3 {
        app.update(TICK, &[]);
    }
    let before = thread_alloc_counts();
    app.update(TICK, &[]);
    let allocated = thread_alloc_counts().since(before);
    assert_eq!(allocated, AllocCounts::default());
    assert_eq!(drawn(&app), (vec![2], ARENA_COLOR));
}
