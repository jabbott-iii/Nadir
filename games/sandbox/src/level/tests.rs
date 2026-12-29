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

//! The field played as a level, through the game's ticks: its gems, its
//! gate, its save points and the enemies' catches.

use std::fs;
use std::mem;
use std::path::PathBuf;
use std::time::Duration;

use nadir::render::UiDraw;
use nadir::scene::{SaveData, SavedEntity, Value};

use super::*;
use crate::enemies::NavGrid;
use crate::tests::{TICK, hold, player, position, put, sandbox};
use crate::{Gait, Sprites, at_feet};

/// Runs `count` ticks, a frame each, with no input.
fn ticks(app: &mut App, count: u64) {
    for _ in 0..count {
        app.update(TICK, &[]);
    }
}

/// The field, as [`sandbox`] sets it up, with its slots in a folder of its
/// own for the test `test`, emptied first: the app and the folder.
fn with_saves(test: &str) -> (App, PathBuf) {
    let folder = std::env::temp_dir().join(format!("nadir-sandbox-{test}-{}", std::process::id()));
    // A folder an earlier run of the test left, if any.
    let _ = fs::remove_dir_all(&folder);
    let app = sandbox();
    app.world().resource_mut::<Saves>().set_folder(&folder);
    (app, folder)
}

/// A disk that other programs keep busy, as the game sees one: while it is,
/// it holds back the outcomes of the saves. `nadir_engine`'s own tests keep a
/// real write waiting.
struct BusyDisk {
    busy: bool,
    held: Vec<SaveEvent>,
}

/// `app` with a [`BusyDisk`].
pub(crate) fn on_a_busy_disk(app: App) -> App {
    let disk = BusyDisk {
        busy: true,
        held: Vec::new(),
    };
    app.insert_resource(disk)
        .add_fixed_system(FixedStage::Input, "busy_disk", |world, _| {
            let mut disk = world.resource_mut::<BusyDisk>();
            let mut events = world.resource_mut::<Events<SaveEvent>>();
            if !disk.busy {
                for event in disk.held.drain(..) {
                    events.send(event);
                }
                return;
            }
            let sent = mem::replace(&mut *events, Events::new());
            for event in sent.tick_events() {
                match event {
                    SaveEvent::Saved { .. } | SaveEvent::SaveFailed { .. } => {
                        disk.held.push(event.clone());
                    }
                    _ => events.send(event.clone()),
                }
            }
        })
}

/// The disk of `app` writes what it was given: the next tick hears of it.
fn write_all(app: &App) {
    app.world().resource_mut::<BusyDisk>().busy = false;
}

/// The disk of `app` is busy again.
fn be_busy(app: &App) {
    app.world().resource_mut::<BusyDisk>().busy = true;
}

/// The disk of `app` fails to write what it was given, which the next tick
/// hears of.
pub(crate) fn fail_all(app: &App) {
    let mut disk = app.world().resource_mut::<BusyDisk>();
    disk.busy = false;
    for event in &mut disk.held {
        let SaveEvent::Saved { slot } = event else {
            panic!("no save has failed yet: {event:?}");
        };
        *event = SaveEvent::SaveFailed {
            slot: mem::take(slot),
            reason: "the disk is full".to_string(),
        };
    }
}

/// What the play knows of its saves: whether the slot holds one of its own,
/// whether it waits to hear of one, and what the line at the bottom says.
fn saves_of(app: &App) -> (bool, bool, &'static str) {
    let play = app.world().resource::<Play>();
    (play.saved, play.saving, play.message)
}

/// Where the feet of the level's gem in `cell` are.
fn gem_at(cell: IVec2) -> Vec2 {
    Vec2::new(
        (cell.x as f32 + 0.5) * 16.0,
        (cell.y + 1) as f32 * 16.0 - 2.0,
    )
}

/// Where the feet of the level's save point in `cell` are.
fn save_point_at(cell: IVec2) -> Vec2 {
    Vec2::new((cell.x as f32 + 0.5) * 16.0, (cell.y + 1) as f32 * 16.0)
}

/// The gems' feet, in the level's order.
fn gems(app: &App) -> Vec<Vec2> {
    let world = app.world();
    let transforms = world.read::<Transform>();
    let mut feet: Vec<Vec2> = world
        .read::<Gem>()
        .entities()
        .iter()
        .map(|&gem| transforms.get(gem).expect("a gem's Transform").position)
        .collect();
    feet.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).expect("no NaN"));
    feet
}

/// Every gem of the level but the one in `cell`, sorted as [`gems`].
fn gems_but(cell: IVec2) -> Vec<Vec2> {
    let mut feet: Vec<Vec2> = map::GEMS
        .iter()
        .filter(|&&gem| gem != cell)
        .map(|&gem| gem_at(gem))
        .collect();
    feet.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).expect("no NaN"));
    feet
}

/// The gate.
fn gate(app: &App) -> Entity {
    let gates = app.world().read::<Gate>();
    assert_eq!(gates.len(), 1, "one gate");
    gates.entities()[0]
}

/// Where the feet of the guard that walks the path of row 12 start: the
/// middle of the cell (8, 12), 3 pixels down.
const GUARD_START: Vec2 = Vec2::new(136.0, 203.0);

/// The guard that walks the path of row 12: the one nearest
/// [`GUARD_START`].
fn first_guard(app: &App) -> Entity {
    let guards = app.world().read::<Guard>();
    guards
        .entities()
        .iter()
        .copied()
        .min_by(|&a, &b| {
            let near = |guard| position(app, guard).distance(GUARD_START);
            near(a).total_cmp(&near(b))
        })
        .expect("guards")
}

/// The texts the last frame's UI drew, in order.
fn texts(app: &App) -> Vec<String> {
    let out = app.world().resource::<RenderFrame>();
    out.ui
        .iter()
        .filter_map(|(draw, _)| match draw {
            UiDraw::Text(_, text) => Some(text.to_string()),
            _ => None,
        })
        .collect()
}

/// The save events of the last tick.
fn save_events(app: &App) -> Vec<SaveEvent> {
    let events = app.world().resource::<Events<SaveEvent>>();
    events.tick_events().to_vec()
}

fn state(app: &App) -> GameState {
    app.world().resource::<StateMachine>().state().clone()
}

/// Runs frames until the game is back in the field after a catch, or a
/// new game: in the game, with no load waiting, and the person free. In
/// the game, each frame runs a tick; once it leaves for a loading, none,
/// so that the field is as it entered. Returns how many ticks it ran.
fn back_in_the_field(app: &mut App) -> u64 {
    let mut ticked = 0;
    for _ in 0..CAUGHT_TICKS + 10 {
        let in_game = app.world().resource::<StateMachine>().is(StateKind::InGame);
        if in_game {
            app.update(TICK, &[]);
            ticked += 1;
        } else {
            app.update(Duration::ZERO, &[]);
        }
        let world = app.world();
        if world.resource::<StateMachine>().is(StateKind::InGame)
            && world.resource::<Saves>().loading().is_none()
            && world.resource::<Play>().catch == Catch::Free
            && !world.read::<Player>().is_empty()
        {
            return ticked;
        }
    }
    panic!("not back in the field: {}", state(app));
}

/// Puts the person beside the guard of row 12, 12 pixels to its east, and
/// runs the tick that catches them.
fn caught_by_the_guard(app: &mut App) {
    let guard = first_guard(app);
    put(app, position(app, guard) + Vec2::new(12.0, 0.0));
    app.update(TICK, &[]);
    let play = app.world().resource::<Play>();
    assert!(
        matches!(play.catch, Catch::Caught { .. }),
        "{:?}",
        play.catch
    );
    assert_eq!(play.message, CAUGHT);
}

#[test]
fn the_field_has_eight_gems_two_save_points_and_a_closed_gate() {
    let app = sandbox();
    let world = app.world();
    let mut all: Vec<Vec2> = map::GEMS.iter().map(|&cell| gem_at(cell)).collect();
    all.sort_by(|a, b| (a.y, a.x).partial_cmp(&(b.y, b.x)).expect("no NaN"));
    assert_eq!(gems(&app), all);
    let transforms = world.read::<Transform>();
    let points: Vec<Vec2> = world
        .read::<SavePoint>()
        .entities()
        .iter()
        .map(|&point| transforms.get(point).expect("a Transform").position)
        .collect();
    let expected: Vec<Vec2> = map::SAVE_POINTS
        .iter()
        .map(|&cell| save_point_at(cell))
        .collect();
    assert_eq!(points, expected);
    // The gate: a wall of the world's, the two cells wide of its gap in the
    // south wall, closed.
    let gate = gate(&app);
    assert_eq!(
        transforms.get(gate).map(|it| it.position),
        Some(Vec2::new(544.0, 768.0))
    );
    assert_eq!(
        world.read::<Collider>().get(gate),
        Some(&at_feet(Vec2::new(16.0, 8.0), map::WORLD, map::WORLD))
    );
    let closed = world.resource::<Clips>().find("sprites/gate/closed");
    assert_eq!(
        world.read::<Animator>().get(gate).map(Animator::clip),
        closed
    );
    // A new game says what to do.
    let play = world.resource::<Play>();
    assert_eq!((play.message, play.message_ticks), (START, MESSAGE_TICKS));
    assert_eq!((play.saved, play.catch), (false, Catch::Free));
}

#[test]
fn the_person_is_their_prefab_with_a_save_id_as_they_were_made_by_hand() {
    let app = sandbox();
    let person = player(&app);
    let world = app.world();
    let sprites = world.resource::<Sprites>();
    let gait = world.resource::<Gait>();
    let mut sprite = sprites.person[0].sprite;
    sprite.layer = 1;
    assert_eq!(world.read::<Sprite>().get(person), Some(&sprite));
    assert_eq!(
        world.read::<Animator>().get(person),
        Some(&Animator::new(gait.stand))
    );
    assert_eq!(
        world.read::<Transform>().get(person),
        Some(&Transform::at(PLAYER_START))
    );
    assert_eq!(
        world.read::<Velocity>().get(person),
        Some(&Velocity::default())
    );
    assert_eq!(world.read::<Facing>().get(person), Some(&Facing::Right));
    assert_eq!(
        world.read::<Collider>().get(person),
        Some(&at_feet(Vec2::new(5.0, 3.0), map::PEOPLE, map::WORLD))
    );
    // A save id of the world's, the first it gave out, which no entity of
    // the level has.
    assert_eq!(world.read::<SaveId>().get(person), Some(&SaveId(1)));
}

#[test]
fn every_gem_and_save_point_and_the_gate_can_be_walked_to_from_the_start() {
    let app = sandbox();
    let world = app.world();
    // The enemies' grid: the walls, the water, and the cells of the trees,
    // the rocks and the closed gate solid.
    let grid = &world.resource::<NavGrid>().grid;
    let size = IVec2::new(grid.width() as i32, grid.height() as i32);
    let index = |cell: IVec2| (cell.y * size.x + cell.x) as usize;
    let start = grid.cell_at(PLAYER_START - Vec2::new(0.0, 1.0));
    let mut reached = vec![false; (size.x * size.y) as usize];
    reached[index(start)] = true;
    let mut queue = vec![start];
    while let Some(cell) = queue.pop() {
        for step in [IVec2::X, IVec2::Y, -IVec2::X, -IVec2::Y] {
            let next = cell + step;
            let inside = next.x >= 0 && next.y >= 0 && next.x < size.x && next.y < size.y;
            if inside && !grid.is_solid(next) && !reached[index(next)] {
                reached[index(next)] = true;
                queue.push(next);
            }
        }
    }
    for cell in map::GEMS.iter().chain(&map::SAVE_POINTS) {
        assert!(reached[index(*cell)], "{cell:?} cannot be walked to");
    }
    for cell in map::GATE {
        assert!(grid.is_solid(cell), "the closed gate at {cell:?}");
        assert!(reached[index(cell - IVec2::Y)], "above the gate {cell:?}");
    }
}

#[test]
fn a_gem_the_person_walks_onto_is_found_and_the_count_goes_down() {
    let mut app = sandbox();
    app.update(TICK, &[]);
    assert_eq!(texts(&app), ["Gems left: 8", "Gems left: 8", START, START]);
    // Walked onto from 20 pixels to its west: ten ticks to its edge.
    let gem = map::GEMS[0];
    put(&mut app, gem_at(gem) - Vec2::new(20.0, 0.0));
    hold(&mut app, Key::D, 10);
    assert_eq!(gems(&app), gems_but(gem));
    assert_eq!(texts(&app)[..2], ["Gems left: 7", "Gems left: 7"]);
    // The count is over its shadow, a pixel down and right, darker.
    let out = app.world().resource::<RenderFrame>();
    let draws: Vec<TextDraw> = out
        .ui
        .iter()
        .filter_map(|(draw, _)| match draw {
            UiDraw::Text(draw, _) => Some(*draw),
            _ => None,
        })
        .collect();
    assert_eq!(
        (draws[0].position, draws[0].color),
        (COUNT_AT + Vec2::ONE, SHADOW)
    );
    assert_eq!(
        (draws[1].position, draws[1].color),
        (COUNT_AT, Color::WHITE)
    );
}

#[test]
fn a_guard_or_the_pack_walking_over_a_gem_leaves_it() {
    let mut app = sandbox();
    let guard = first_guard(&app);
    let gem = map::GEMS[5];
    app.world_mut()
        .write::<Transform>()
        .insert(guard, Transform::at(gem_at(gem)));
    ticks(&mut app, 2);
    assert_eq!(gems(&app).len(), 8);
}

#[test]
fn the_gate_is_a_wall_until_the_last_gem_opens_it_and_its_gateway_wins() {
    let mut app = sandbox();
    let person = player(&app);
    let gate = gate(&app);
    // On the path above the gate, held down: stopped at its top, the
    // bottom of the field's row 46.
    let above = Vec2::new(544.0, 740.0);
    put(&mut app, above);
    hold(&mut app, Key::S, 20);
    assert_eq!(position(&app, person), Vec2::new(544.0, 752.0));
    // Every gem gone but one, then that one found: the gate opens.
    let last = map::GEMS[0];
    let others: Vec<Entity> = {
        let world = app.world();
        let transforms = world.read::<Transform>();
        world
            .read::<Gem>()
            .entities()
            .iter()
            .copied()
            .filter(|&gem| transforms.get(gem).map(|it| it.position) != Some(gem_at(last)))
            .collect()
    };
    assert_eq!(others.len(), 7);
    for gem in others {
        app.world_mut().despawn(gem);
    }
    ticks(&mut app, 1);
    assert_eq!(
        app.world().read::<Collider>().get(gate),
        Some(&at_feet(Vec2::new(16.0, 8.0), map::WORLD, map::WORLD)),
        "closed while a gem is left"
    );
    put(&mut app, gem_at(last));
    ticks(&mut app, 1);
    assert!(gems(&app).is_empty());
    let world = app.world();
    let open = nadir::collision::Collider {
        kind: ColliderKind::Trigger,
        layer: LayerMask::NONE,
        mask: map::PEOPLE,
        ..at_feet(Vec2::new(16.0, 8.0), map::WORLD, map::WORLD).0
    };
    assert_eq!(world.read::<Collider>().get(gate), Some(&Collider(open)));
    let clip = world.read::<Animator>().get(gate).map(Animator::clip);
    assert_eq!(clip, Some(world.resource::<Play>().opening));
    assert_eq!(world.resource::<Play>().message, FOUND_ALL);
    ticks(&mut app, 1);
    assert_eq!(
        texts(&app),
        ["The gate is open", "The gate is open", FOUND_ALL, FOUND_ALL]
    );
    // Through it: into its gateway, the game is won.
    put(&mut app, above);
    hold(&mut app, Key::S, 10);
    assert_eq!(state(&app), GameState::MainMenu);
    assert_eq!(
        app.world().resource::<crate::menus::Menus>().page,
        crate::menus::Page::Won
    );
}

#[test]
fn a_save_point_saves_the_field_into_its_slot_once_as_the_person_steps_on() {
    let (mut app, folder) = with_saves("save-point");
    let point = save_point_at(map::SAVE_POINTS[0]);
    put(&mut app, point - Vec2::new(0.0, 20.0));
    // Down onto it, and across it: its trigger is 12 pixels high, from 2
    // above its cell's bottom.
    let key = |pressed| nadir::Event::Key {
        key: Key::S,
        pressed,
        repeat: false,
    };
    let mut heard = Vec::new();
    app.update(TICK, &[key(true)]);
    heard.extend(save_events(&app));
    for _ in 0..12 {
        app.update(TICK, &[]);
        heard.extend(save_events(&app));
    }
    app.update(TICK, &[key(false)]);
    heard.extend(save_events(&app));
    for _ in 0..30 {
        app.update(TICK, &[]);
        heard.extend(save_events(&app));
    }
    assert_eq!(
        heard,
        [SaveEvent::Saved {
            slot: SLOT.to_string()
        }]
    );
    assert!(folder.join("field.ksav").is_file());
    let play = app.world().resource::<Play>();
    assert!(play.saved);
    assert_eq!(play.message, SAVED);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_fails_is_said_and_does_not_count_as_this_play_s() {
    // With no folder, as a test's or a capture's slots have, a save fails.
    let mut app = sandbox();
    put(&mut app, save_point_at(map::SAVE_POINTS[1]));
    ticks(&mut app, 2);
    assert!(matches!(
        save_events(&app).as_slice(),
        [SaveEvent::SaveFailed { .. }]
    ));
    let play = app.world().resource::<Play>();
    assert!(!play.saved);
    assert_eq!(play.message, NOT_SAVED);
}

#[test]
fn caught_the_person_stands_still_then_starts_afresh_without_a_save() {
    let mut app = sandbox();
    let gem = map::GEMS[0];
    put(&mut app, gem_at(gem));
    ticks(&mut app, 1);
    assert_eq!(gems(&app), gems_but(gem));
    caught_by_the_guard(&mut app);
    let person = player(&app);
    let held = position(&app, person);
    // Caught, they cannot walk away.
    hold(&mut app, Key::D, 30);
    assert_eq!(position(&app, person), held);
    assert_eq!(state(&app), GameState::InGame);
    // A second after the catch, in the 30 ticks held and 30 more: the
    // field starts afresh, every gem back, the guard at its start.
    assert_eq!(back_in_the_field(&mut app), CAUGHT_TICKS - 31);
    let person = player(&app);
    assert_eq!(position(&app, person), PLAYER_START);
    assert_eq!(gems(&app).len(), 8);
    let play = app.world().resource::<Play>();
    assert_eq!((play.message, play.saved), (BACK_TO_START, false));
    assert_eq!(position(&app, first_guard(&app)), GUARD_START);
}

#[test]
fn caught_the_person_goes_back_to_the_last_save_point_with_the_gems_then_found() {
    let (mut app, folder) = with_saves("catch-load");
    // A gem found, then a save, then another gem found.
    let (first, second) = (map::GEMS[0], map::GEMS[1]);
    put(&mut app, gem_at(first));
    ticks(&mut app, 1);
    let point = save_point_at(map::SAVE_POINTS[0]);
    put(&mut app, point);
    ticks(&mut app, 2);
    assert_eq!(app.world().resource::<Play>().message, SAVED);
    put(&mut app, gem_at(second));
    ticks(&mut app, 1);
    assert_eq!(gems(&app).len(), 6);
    // Caught: a second later, back at the save point, with the second gem
    // to find again; the guards back on their rounds.
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), point);
    assert_eq!(gems(&app), gems_but(first));
    assert_eq!(position(&app, first_guard(&app)), GUARD_START);
    // The load's outcome comes in the next tick, and the save point the
    // person stands on again saves nothing.
    let mut heard = Vec::new();
    for _ in 0..10 {
        app.update(TICK, &[]);
        heard.extend(save_events(&app));
    }
    assert_eq!(
        heard,
        [SaveEvent::Loaded {
            slot: SLOT.to_string(),
            from_backup: None
        }]
    );
    assert_eq!(saves_of(&app), (true, false, BACK_TO_SAVE));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_new_game_is_not_taken_back_to_an_old_game_s_save() {
    let (mut app, folder) = with_saves("new-game");
    put(&mut app, save_point_at(map::SAVE_POINTS[0]));
    ticks(&mut app, 2);
    assert!(folder.join("field.ksav").is_file());
    // A new game, as the main menu's New game starts it.
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::Loading(LevelId::new(crate::FIELD_LEVEL)));
    back_in_the_field(&mut app);
    assert!(!app.world().resource::<Play>().saved);
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), PLAYER_START);
    assert_eq!(app.world().resource::<Play>().message, BACK_TO_START);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_play_that_went_on_from_the_slot_is_taken_back_to_it() {
    let (mut app, folder) = with_saves("went-on");
    let at = save_point_at(map::SAVE_POINTS[0]);
    put(&mut app, at);
    ticks(&mut app, 2);
    drop(app);
    // The game is started again, and the main menu's Continue loads the slot.
    let mut app = sandbox();
    app.world().resource_mut::<Saves>().set_folder(&folder);
    app.world().resource_mut::<Saves>().load(SLOT);
    ticks(&mut app, 1);
    back_in_the_field(&mut app);
    ticks(&mut app, 1);
    assert_eq!((saves_of(&app).0, saves_of(&app).1), (true, false));
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), at);
    assert_eq!(app.world().resource::<Play>().message, BACK_TO_SAVE);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_catch_whose_save_will_not_load_starts_the_field_afresh() {
    let (mut app, folder) = with_saves("catch-fails");
    put(&mut app, save_point_at(map::SAVE_POINTS[0]));
    ticks(&mut app, 2);
    assert!(app.world().resource::<Play>().saved);
    // The save and its backup gone before the catch takes the person back.
    for entry in fs::read_dir(&folder).expect("the saves' folder") {
        fs::remove_file(entry.expect("an entry").path()).expect("removed");
    }
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    // The load failed in the game, and the field started afresh.
    let person = player(&app);
    assert_eq!(position(&app, person), PLAYER_START);
    let play = app.world().resource::<Play>();
    assert_eq!((play.message, play.saved), (NOT_LOADED, false));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn caught_while_the_save_is_being_written_the_person_goes_back_to_it() {
    let (app, folder) = with_saves("catch-while-saving");
    let mut app = on_a_busy_disk(app);
    let point = save_point_at(map::SAVE_POINTS[0]);
    put(&mut app, point);
    ticks(&mut app, 2);
    // Nothing says that it is saved before it is.
    assert_eq!(saves_of(&app), (false, true, START));
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), point);
    assert_eq!(saves_of(&app), (false, true, BACK_TO_SAVE));
    // Written at last, it is this play's, and is said to be saved.
    write_all(&app);
    ticks(&mut app, 2);
    assert_eq!(saves_of(&app), (true, false, SAVED));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_written_while_the_game_is_paused_is_said_as_it_goes_on() {
    let (app, folder) = with_saves("saved-while-paused");
    let mut app = on_a_busy_disk(app);
    put(&mut app, save_point_at(map::SAVE_POINTS[0]));
    ticks(&mut app, 2);
    let go = |app: &mut App, to: GameState| {
        app.world().resource_mut::<StateMachine>().set(to.clone());
        ticks(app, 1);
        assert_eq!(state(app), to);
    };
    go(&mut app, GameState::Paused);
    write_all(&app);
    ticks(&mut app, 2);
    assert_eq!(saves_of(&app), (true, false, SAVED));
    go(&mut app, GameState::InGame);
    ticks(&mut app, 1);
    assert_eq!(texts(&app)[2..], [SAVED, SAVED]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_written_once_a_new_game_has_begun_is_not_the_new_game_s() {
    let (app, folder) = with_saves("saved-late");
    let mut app = on_a_busy_disk(app);
    put(&mut app, save_point_at(map::SAVE_POINTS[0]));
    ticks(&mut app, 2);
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::Loading(LevelId::new(crate::FIELD_LEVEL)));
    back_in_the_field(&mut app);
    write_all(&app);
    ticks(&mut app, 2);
    assert_eq!(saves_of(&app), (false, false, START));
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), PLAYER_START);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_fails_after_the_game_went_on_from_it_is_not_gone_back_to() {
    // It fails while the field loads, in which no tick runs, so that the
    // first one hears of the load and of the failure; or it fails later.
    for later in [false, true] {
        let (app, folder) = with_saves("failed-late");
        let mut app = on_a_busy_disk(app);
        put(&mut app, save_point_at(map::SAVE_POINTS[0]));
        ticks(&mut app, 2);
        // As the main menu's Continue loads it.
        app.world().resource_mut::<Saves>().load(SLOT);
        ticks(&mut app, 1);
        assert_eq!(
            state(&app),
            GameState::Loading(LevelId::new(crate::FIELD_LEVEL))
        );
        if later {
            back_in_the_field(&mut app);
            ticks(&mut app, 1);
            assert!(saves_of(&app).1, "it waits to hear of the save");
            fail_all(&app);
        } else {
            fail_all(&app);
            back_in_the_field(&mut app);
        }
        ticks(&mut app, 1);
        assert_eq!(saves_of(&app), (false, false, NOT_SAVED), "{later}");
        caught_by_the_guard(&mut app);
        back_in_the_field(&mut app);
        let person = player(&app);
        assert_eq!(position(&app, person), PLAYER_START, "{later}");
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_save_gone_on_from_after_a_new_game_began_is_waited_for_too() {
    let (app, folder) = with_saves("new-game-then-continue");
    let mut app = on_a_busy_disk(app);
    put(&mut app, save_point_at(map::SAVE_POINTS[0]));
    ticks(&mut app, 2);
    // The main menu's New game, then its Continue.
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::Loading(LevelId::new(crate::FIELD_LEVEL)));
    back_in_the_field(&mut app);
    assert_eq!((saves_of(&app).0, saves_of(&app).1), (false, false));
    app.world().resource_mut::<Saves>().load(SLOT);
    ticks(&mut app, 1);
    back_in_the_field(&mut app);
    assert_eq!((saves_of(&app).0, saves_of(&app).1), (false, true));
    // Not written after all, it is not gone back to.
    fail_all(&app);
    ticks(&mut app, 1);
    assert_eq!(saves_of(&app), (false, false, NOT_SAVED));
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), PLAYER_START);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_fails_after_the_person_went_back_to_it_leaves_the_play_its_earlier_one() {
    let (app, folder) = with_saves("failed-after-a-catch");
    let mut app = on_a_busy_disk(app);
    let [first, second] = map::SAVE_POINTS.map(save_point_at);
    put(&mut app, first);
    ticks(&mut app, 2);
    write_all(&app);
    ticks(&mut app, 1);
    assert_eq!(saves_of(&app), (true, false, SAVED));
    let slot = app.world().resource::<Saves>().path(SLOT).expect("a file");
    let kept = fs::read(&slot).expect("the first save");

    // Caught while the second is being written, the person goes back to it.
    be_busy(&app);
    put(&mut app, second);
    ticks(&mut app, 2);
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), second);
    ticks(&mut app, 1);
    // Its write fails, and leaves the slot the first.
    fail_all(&app);
    fs::write(&slot, kept).expect("written");
    ticks(&mut app, 1);
    assert_eq!(saves_of(&app), (true, false, NOT_SAVED));
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), first);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_will_not_load_is_not_the_new_start_s() {
    // Written before the catch, or after its load failed.
    for before in [true, false] {
        let (app, folder) = with_saves("load-fails-late");
        let mut app = on_a_busy_disk(app);
        put(&mut app, save_point_at(map::SAVE_POINTS[0]));
        ticks(&mut app, 2);
        if before {
            write_all(&app);
            ticks(&mut app, 1);
        }
        assert_eq!((saves_of(&app).0, saves_of(&app).1), (before, !before));
        // Its level will load, but it cannot be restored: no prefab has the
        // name.
        let slot = app.world().resource::<Saves>().path(SLOT).expect("a file");
        let mut save = SaveData::new(2);
        let level = Value::String(crate::FIELD_LEVEL.to_string());
        save.globals.push(("SavedLevel".to_string(), level));
        save.entities.push(SavedEntity::new(1));
        save.entities[0].prefab = Some("nobody".to_string());
        nadir::scene::write_file(&slot, &save, "0.0.0").expect("written");
        caught_by_the_guard(&mut app);
        back_in_the_field(&mut app);
        ticks(&mut app, 1);
        assert_eq!(saves_of(&app), (false, false, NOT_LOADED), "{before}");
        write_all(&app);
        ticks(&mut app, 1);
        assert_eq!(saves_of(&app), (false, false, NOT_LOADED), "{before}");
        caught_by_the_guard(&mut app);
        back_in_the_field(&mut app);
        assert_eq!(app.world().resource::<Play>().message, BACK_TO_START);
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_later_save_that_fails_leaves_the_play_its_earlier_one() {
    let (mut app, folder) = with_saves("failed-second");
    let first = save_point_at(map::SAVE_POINTS[0]);
    put(&mut app, first);
    ticks(&mut app, 2);
    assert_eq!(saves_of(&app), (true, false, SAVED));
    // The slot is out of reach of the second, and back for the catch.
    let mut saves = app.world().resource_mut::<Saves>();
    let kept = saves.folder().map(PathBuf::from).expect("a folder");
    fs::write(folder.join("file"), b"no folder").expect("written");
    saves.set_folder(folder.join("file"));
    drop(saves);
    put(&mut app, save_point_at(map::SAVE_POINTS[1]));
    ticks(&mut app, 2);
    assert_eq!(saves_of(&app), (true, false, NOT_SAVED));
    app.world().resource_mut::<Saves>().set_folder(kept);
    caught_by_the_guard(&mut app);
    back_in_the_field(&mut app);
    let person = player(&app);
    assert_eq!(position(&app, person), first);
    assert_eq!(saves_of(&app), (true, false, BACK_TO_SAVE));
    let _ = fs::remove_dir_all(&folder);
}

/// A steady frame of the field, its HUD drawn, allocates nothing: frames
/// with no tick, so that only the frame's systems run.
#[cfg(feature = "dev")]
#[test]
fn a_steady_frame_of_the_field_and_its_hud_allocates_nothing() {
    let mut app = sandbox();
    crate::tests::without_reports(&app);
    ticks(&mut app, 2);
    for _ in 0..3 {
        app.update(Duration::ZERO, &[]);
    }
    let start = nadir::thread_alloc_counts();
    for _ in 0..100 {
        app.update(Duration::ZERO, &[]);
    }
    let allocated = nadir::thread_alloc_counts().since(start);
    assert_eq!(allocated, nadir::AllocCounts::default());
    assert_eq!(texts(&app)[..2], ["Gems left: 8", "Gems left: 8"]);
}
