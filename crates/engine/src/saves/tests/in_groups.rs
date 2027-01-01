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

//! Saves of a game in groups (ADR-0144): one made in a battle that loads into
//! it while the map sleeps, one from before the game had groups, and those
//! whose groups' levels can't be loaded.

use nadir_collision::TileGrid;
use nadir_core::IVec2;

use super::*;

/// The group of the tests' battle, beside the main one.
const BATTLE: Group = Group(1);

/// The group that the prefab of the arena's buoy gives it.
const BUOYS: Group = Group(9);

/// The ids of the arena's stone and of its buoy.
const STONE: u64 = MIN_ID + 7;
const BUOY: u64 = MIN_ID + 8;

/// A [`game`] on the meadow, which has begun to play.
fn on_the_map(test: &str) -> (App, PathBuf) {
    let (mut app, folder) = game(test);
    play(&mut app);
    (app, folder)
}

/// Puts the map to sleep and loads the arena into [`BATTLE`], with a raider in
/// it, whose id it returns.
fn begin_battle(app: &mut App) -> u64 {
    app.world().resource_mut::<Groups>().sleep(Group::MAIN);
    app.load_level_into("arena", BATTLE).expect("the arena");
    let id = app.world().resource_mut::<SaveIds>().assign();
    app.world_mut()
        .spawn()
        .with(id)
        .with(BATTLE)
        .with(Transform::at(Vec2::new(20.0, 4.0)))
        .with(Health { current: 3 });
    id.0
}

/// Wakes the map, and unloads the battle.
fn end_battle(app: &mut App) {
    app.world().resource_mut::<Groups>().wake(Group::MAIN);
    app.unload_group(BATTLE);
}

/// Saves the slot `slot1` after the next tick, and runs the one that hears of
/// it.
fn save(app: &mut App) {
    saves(app).save("slot1");
    app.update(TICK * 2, &[]);
    let heard = heard(app);
    assert!(
        matches!(heard.first(), Some(("tick", SaveEvent::Saved { .. }))),
        "{heard:?}"
    );
}

/// The place, and the group, of the entity of `id`, if there is one.
fn place_of(app: &App, id: u64) -> Option<(Vec2, Group)> {
    let entity = of_id(app, id)?;
    let world = app.world();
    let places = world.read::<Transform>();
    let at = places.get(entity).expect("a place").position;
    Some((at, crate::EntityGroups::new(world).group(entity)))
}

/// Puts the entity of `id` at `at`.
fn push(app: &App, id: u64, at: Vec2) {
    let entity = of_id(app, id).expect("it is there");
    let mut places = app.world().write::<Transform>();
    places.get_mut(entity).expect("a place").position = at;
}

/// The name of the level of each group that has one.
fn levels(app: &App) -> Vec<(Group, String)> {
    let current = app.world().resource::<CurrentLevel>();
    let levels = current.all().iter();
    levels
        .map(|level| (level.group(), level.name().to_string()))
        .collect()
}

fn named(levels: &[(Group, &str)]) -> Vec<(Group, String)> {
    let levels = levels.iter();
    levels
        .map(|(group, name)| (*group, name.to_string()))
        .collect()
}

/// Whether each of `groups` runs, and whether it is drawn.
fn state<const N: usize>(app: &App, groups: [Group; N]) -> [(bool, bool); N] {
    let all = app.world().resource::<Groups>();
    groups.map(|group| (all.is_running(group), all.is_shown(group)))
}

/// Whether the grid in use is the arena's: the meadow's has (1, 0) open.
fn on_the_arena_s_grid(app: &App) -> bool {
    let collisions = app.world().resource::<Collisions>();
    collisions.grid().is_solid(IVec2::new(1, 0))
}

/// The reason why the load of `slot1` failed, as the next tick hears it.
#[track_caller]
fn refused(app: &mut App) -> String {
    app.update(TICK, &[]);
    let heard = heard(app);
    let Some((
        "tick",
        SaveEvent::LoadFailed {
            slot,
            reason,
            missing,
        },
    )) = heard.first()
    else {
        panic!("a load that failed: {heard:?}");
    };
    assert_eq!((slot.as_str(), *missing), ("slot1", false));
    reason.clone()
}

/// Changes the save of `slot1`, in `folder`, as `change` does.
fn edit(folder: &Path, change: impl FnOnce(&mut SaveData)) {
    let path = folder.join("slot1.ksav");
    let mut save = read_file(&path, Limits::default()).expect("the save");
    change(&mut save.data);
    write_file(&path, &save.data, "1.0.0").expect("write the save");
}

/// Gives the entity of `id` in the save of `slot1` a health that is no number.
fn spoil(folder: &Path, id: u64) {
    edit(folder, |data| {
        let mut entities = data.entities.iter_mut();
        let entity = entities.find(|entity| entity.id == id).expect("it");
        let health = nadir_codec::json::parse(r#"{"current":"much"}"#, Limits::default());
        let health = ("Health".to_string(), health.expect("JSON"));
        entity.components.retain(|(name, _)| name != "Health");
        entity.components.push(health);
    });
}

/// Sets what the save of `slot1` says of its groups: the JSON `groups`.
fn with_groups(folder: &Path, groups: &str) {
    let value = nadir_codec::json::parse(groups, Limits::default()).expect("JSON");
    edit(folder, |data| {
        let mut globals = data.globals.iter_mut();
        let found = globals.find(|(name, _)| name == "SavedGroups");
        found.expect("the save's groups").1 = value;
    });
}

// -- a save in a battle ------------------------------------------------------------

#[test]
fn a_save_made_in_a_battle_loads_into_it_and_the_map_sleeps_on() {
    let (mut app, folder) = on_the_map("battle");
    let raider = begin_battle(&mut app);
    // The arena's stone is pushed, and the map's first one was broken before.
    push(&app, STONE, Vec2::new(12.0, 12.0));
    let broken = of_id(&app, MIN_ID + 1).expect("the map's stone");
    app.world_mut().despawn(broken);
    app.world().resource_mut::<Gold>().0 = 7;
    save(&mut app);

    // The battle is won, and the hero goes on over the map.
    end_battle(&mut app);
    put_hero(&app, Vec2::new(50.0, 60.0), 90);
    app.update(TICK, &[]);
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    heard(&app);

    saves(&app).load("slot1");
    play(&mut app);
    let loaded = SaveEvent::Loaded {
        slot: "slot1".to_string(),
        from_backup: None,
    };
    assert_eq!(heard(&app), [("tick", loaded.clone()), ("frame", loaded)]);
    // Both levels are there, each with its tall tile made again; the map
    // sleeps, and the battle runs on its own grid.
    let both = named(&[(Group::MAIN, "meadow"), (BATTLE, "arena")]);
    assert_eq!(levels(&app), both);
    assert_eq!(
        state(&app, [Group::MAIN, BATTLE, BUOYS]),
        [(false, false), (true, true), (true, true)]
    );
    assert!(on_the_arena_s_grid(&app));
    // All is where it was, in the group it was in.
    assert_eq!(hero_now(&app), (Vec2::new(1.0, 2.0), 7));
    assert_eq!(of_id(&app, MIN_ID + 1), None);
    assert_eq!(
        place_of(&app, MIN_ID + 2),
        Some((Vec2::new(8.0, 40.0), Group::MAIN))
    );
    assert_eq!(place_of(&app, STONE), Some((Vec2::new(12.0, 12.0), BATTLE)));
    assert_eq!(place_of(&app, BUOY), Some((Vec2::new(8.0, 8.0), BUOYS)));
    assert_eq!(place_of(&app, raider), Some((Vec2::new(20.0, 4.0), BATTLE)));
    // The stone is of its prefab, with what the arena's file says of it.
    {
        let stone = of_id(&app, STONE).expect("the stone");
        let colliders = app.world().read::<Collider>();
        let collider = colliders.get(stone).expect("its prefab's collider");
        assert_eq!(collider.0.offset, Vec2::new(2.0, 0.0));
    }
    let entities = app.world().entity_count();
    // The meadow's tall tile and stone, the hero, the arena's tall tile,
    // stone and buoy, and the raider.
    assert_eq!(entities, 7);

    // The battle ends as the one that was saved did: the restored entities
    // of the arena go with it.
    end_battle(&mut app);
    app.update(TICK, &[]);
    for gone in [STONE, BUOY, raider] {
        assert_eq!(of_id(&app, gone), None);
    }
    assert_eq!(app.world().entity_count(), 3);
    assert_eq!(hero_now(&app), (Vec2::new(1.0, 2.0), 7));
    assert!(!on_the_arena_s_grid(&app));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_made_on_the_map_loads_out_of_a_battle() {
    let (mut app, folder) = on_the_map("out_of_battle");
    save(&mut app);
    let raider = begin_battle(&mut app);
    app.world().resource_mut::<Groups>().stop(Group(3));
    app.update(TICK, &[]);
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    assert_eq!(*app.world().resource::<Groups>(), Groups::default());
    assert!(!on_the_arena_s_grid(&app));
    assert_eq!(of_id(&app, raider), None);
    assert_eq!(of_id(&app, STONE), None);
    assert_eq!(hero_now(&app), (Vec2::new(1.0, 2.0), 0));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_battle_that_the_game_unloads_as_it_leaves_for_a_save_is_gone_whole() {
    let (app, folder) = game("unloads_as_it_leaves");
    let mut app = app.on_exit(StateKind::InGame, "end_battle", |world, _| {
        world.resource_mut::<Groups>().unload(BATTLE);
    });
    play(&mut app);
    save(&mut app);
    begin_battle(&mut app);
    // A load alone leaves what no save keeps.
    let shot = Transform::default();
    let in_battle = app.world_mut().spawn().with(shot).with(BATTLE).id();
    let on_the_map = app.world_mut().spawn().with(shot).id();
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    let world = app.world();
    let alive = [in_battle, on_the_map].map(|shot| world.is_alive(shot));
    assert_eq!(alive, [false, true]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_loads_though_another_group_has_its_main_level_by_then() {
    let (mut app, folder) = on_the_map("in_use_by_then");
    save(&mut app);
    // The player goes on to the pond, where the game gets the meadow ready in
    // the battle's group, which sleeps, for a battle to come.
    app.load_level("pond").expect("the pond");
    app.world().resource_mut::<Groups>().sleep(BATTLE);
    app.load_level_into("meadow", BATTLE).expect("the meadow");
    app.update(TICK, &[]);
    heard(&app);
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(app.states().take_failure(), None, "the run goes on");
    let heard = heard(&app);
    assert!(
        matches!(heard.last(), Some((_, SaveEvent::Loaded { .. }))),
        "{heard:?}"
    );
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    assert_eq!(*app.world().resource::<Groups>(), Groups::default());
    assert_eq!(hero_now(&app), (Vec2::new(1.0, 2.0), 0));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_from_before_the_game_had_groups_runs_and_draws_them_all() {
    let (mut app, folder) = on_the_map("before_groups");
    save(&mut app);
    edit(&folder, |data| {
        let before = data.globals.len();
        data.globals.retain(|(name, _)| name != "SavedGroups");
        assert_eq!(data.globals.len(), before - 1);
    });
    begin_battle(&mut app);
    saves(&app).load("slot1");
    play(&mut app);
    let heard = heard(&app);
    assert!(
        matches!(heard.last(), Some((_, SaveEvent::Loaded { .. }))),
        "{heard:?}"
    );
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    assert_eq!(*app.world().resource::<Groups>(), Groups::default());
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_keeps_which_groups_stand_still_which_are_hidden_and_their_levels() {
    let (mut app, folder) = on_the_map("kept");
    begin_battle(&mut app);
    {
        let mut groups = app.world().resource_mut::<Groups>();
        groups.stop(Group(300));
        groups.hide(Group(u16::MAX));
    }
    save(&mut app);
    let save = read_file(&folder.join("slot1.ksav"), Limits::default()).expect("the save");
    let global = |name: &str| {
        let mut globals = save.data.globals.iter();
        let (_, value) = globals.find(|(global, _)| global == name).expect(name);
        nadir_codec::json::to_string_compact(value)
    };
    assert_eq!(global("SavedLevel"), r#""meadow""#);
    assert_eq!(
        global("SavedGroups"),
        r#"{"stopped":[0,300],"hidden":[0,65535],"levels":[{"group":1,"level":"arena"}]}"#
    );
    // And a load has each as it was, whatever the groups did since.
    *app.world().resource_mut::<Groups>() = Groups::except(vec![BATTLE], vec![Group(300)]);
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(
        state(&app, [Group::MAIN, BATTLE, Group(300), Group(u16::MAX)]),
        [(false, false), (true, true), (false, true), (true, false)]
    );
    let _ = fs::remove_dir_all(&folder);
}

// -- saves that don't fit ----------------------------------------------------------

/// What a save of the file `a.ksav` that says `groups`, a JSON text, of its
/// groups has of them.
fn read_groups(groups: &str) -> Result<SavedGroups, String> {
    let value = nadir_codec::json::parse(groups, Limits::default()).expect("JSON");
    let mut data = SaveData::new(1);
    data.globals.push(("SavedGroups".to_string(), value));
    SavedGroups::of_save(&data, "a.ksav")
}

#[test]
fn the_groups_of_a_save_may_be_in_any_order_and_twice_or_left_out() {
    let groups = read_groups(r#"{"stopped":[9,2,9,1],"hidden":[3,0]}"#).expect("they fit");
    let groups = Groups::except(groups.stopped, groups.hidden);
    assert_eq!(groups.stopped(), [Group(1), Group(2), Group(9)]);
    assert_eq!(groups.hidden(), [Group::MAIN, Group(3)]);
    assert!(!groups.is_running(Group(2)) && groups.is_running(Group(3)));
    assert_eq!(read_groups("{}"), Ok(SavedGroups::default()));
}

#[test]
fn the_groups_of_a_save_that_do_not_fit_say_why() {
    let long = "x".repeat(100);
    let cases = [
        (
            r#"{"levels":[{"group":0,"level":"arena"}]}"#.to_string(),
            "`globals.SavedGroups` has a level for the main group, whose level is \
             `globals.SavedLevel`"
                .to_string(),
        ),
        (
            r#"{"levels":[{"group":2,"level":"pond"},{"group":2,"level":"arena"}]}"#.to_string(),
            "`globals.SavedGroups` lists the level of the group 2 twice, or out of order"
                .to_string(),
        ),
        (
            r#"{"levels":[{"group":2,"level":"pond"},{"group":1,"level":"arena"}]}"#.to_string(),
            "`globals.SavedGroups` lists the level of the group 1 twice, or out of order"
                .to_string(),
        ),
        (
            r#"{"levels":[{"group":1,"level":"../arena"}]}"#.to_string(),
            "the level of the group 1, in `globals.SavedGroups`, is not a level's name: \
             `../arena`"
                .to_string(),
        ),
        (
            format!(r#"{{"levels":[{{"group":1,"level":"{long}!"}}]}}"#),
            format!(
                "the level of the group 1, in `globals.SavedGroups`, is not a level's name: `{}…`",
                "x".repeat(64)
            ),
        ),
        (
            // No level is given: its name is empty.
            r#"{"levels":[{"group":1}]}"#.to_string(),
            "the level of the group 1, in `globals.SavedGroups`, is not a level's name: ``"
                .to_string(),
        ),
    ];
    for (groups, reason) in cases {
        assert_eq!(read_groups(&groups), Err(reason), "{groups}");
    }
    // A value of the wrong kind, or too large, is named by its place.
    for (groups, at) in [
        (r#"{"stopped":[1,65536]}"#, ".stopped[1]"),
        (r#"{"hidden":"all"}"#, ".hidden"),
        ("[]", ""),
    ] {
        let said = read_groups(groups).expect_err(groups);
        let start = format!("a.ksav: at `globals.SavedGroups{at}`: ");
        assert!(said.starts_with(&start), "{groups}: {said}");
    }
}

#[test]
fn a_save_whose_groups_do_not_fit_changes_nothing() {
    let (mut app, folder) = on_the_map("bad_groups");
    save(&mut app);
    begin_battle(&mut app);
    with_groups(&folder, r#"{"levels":[{"group":0,"level":"arena"}]}"#);
    let before = (app.world().entity_count(), levels(&app));
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    // The game goes on in the world it has.
    assert!(app.world().resource::<StateMachine>().is(StateKind::InGame));
    assert_eq!((app.world().entity_count(), levels(&app)), before);
    assert_eq!(state(&app, [Group::MAIN]), [(false, false)]);
    assert_eq!(
        refused(&mut app),
        "`globals.SavedGroups` has a level for the main group, whose level is \
         `globals.SavedLevel`"
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_whose_group_s_level_cannot_load_fails_and_a_new_game_goes_on() {
    let (mut app, folder) = on_the_map("no_arena");
    app.world().resource_mut::<Gold>().0 = 5;
    save(&mut app);
    for (groups, reason) in [
        (
            r#"{"stopped":[0],"levels":[{"group":1,"level":"arena"},{"group":2,"level":"razed"}]}"#,
            "`levels/razed.klvl` could not be loaded: no such file",
        ),
        (
            r#"{"levels":[{"group":1,"level":"arena"},{"group":2,"level":"arena"}]}"#,
            "the level `arena` is in the group 1 already, and can be in one group at a time",
        ),
        (
            r#"{"levels":[{"group":1,"level":"meadow"}]}"#,
            "the level `meadow` is in the group 0 already, and can be in one group at a time",
        ),
    ] {
        with_groups(&folder, groups);
        // The player's gold stays with them. Their hero is not the level's,
        // so the game takes it away itself.
        app.world().resource_mut::<Gold>().0 = 90;
        let hero = heroes(&app)[0];
        app.world_mut().despawn(hero);
        // The map sleeps, in the battle that the player leaves.
        app.load_level_into("pond", BATTLE).expect("the pond");
        app.world().resource_mut::<Groups>().sleep(Group::MAIN);
        saves(&app).load("slot1");
        play(&mut app);
        let heard = heard(&app);
        let [
            (
                "tick",
                SaveEvent::LoadFailed {
                    reason: said,
                    missing: false,
                    ..
                },
            ),
            _,
        ] = &heard[..]
        else {
            panic!("a load that failed: {heard:?}");
        };
        assert_eq!(said, reason);
        // The meadow as a new game has it, with no other level, and with the
        // gold that the player had.
        assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
        assert_eq!(hero_now(&app), (Vec2::new(1.0, 2.0), 90));
        assert_eq!(state(&app, [Group::MAIN]), [(true, true)]);
        assert_eq!(app.states().take_failure(), None, "the run goes on");
    }
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_does_not_fit_its_levels_leaves_a_new_game_without_its_groups() {
    let (mut app, folder) = on_the_map("misfit");
    let raider = begin_battle(&mut app);
    save(&mut app);
    spoil(&folder, raider);
    saves(&app).load("slot1");
    play(&mut app);
    let heard = heard(&app);
    let Some(("tick", SaveEvent::LoadFailed { reason, .. })) = heard.first() else {
        panic!("a load that failed: {heard:?}");
    };
    assert!(reason.contains("Health.current"), "{reason}");
    // The meadow as a new game has it: the arena is gone, and the map awake.
    assert_eq!(levels(&app), named(&[(Group::MAIN, "meadow")]));
    assert_eq!(of_id(&app, STONE), None);
    assert_eq!(state(&app, [Group::MAIN, BATTLE]), [(true, true); 2]);
    assert!(!on_the_arena_s_grid(&app));
    let _ = fs::remove_dir_all(&folder);
}

// -- a save of no main level -------------------------------------------------------

/// A game in play with no level in the main group, and the arena in the
/// battle's, its stone pushed to (12, 12): its slots are in a folder of the
/// test `test`.
fn adrift(test: &str) -> (App, PathBuf) {
    let folder = folder_for(test);
    let mut app = level_app(true)
        .register_saved_component::<Health>()
        .register_saved_resource::<Gold>()
        .insert_resource(Gold(0))
        .insert_resource(Heard::default())
        .insert_resource(StateMachine::new(GameState::InGame))
        .add_fixed_system(FixedStage::Gameplay, "hear_tick", hear_tick);
    saves(&app).set_folder(&folder);
    begin_battle(&mut app);
    push(&app, STONE, Vec2::new(12.0, 12.0));
    (app, folder)
}

#[test]
fn a_save_of_no_main_level_brings_its_groups_levels_between_two_ticks() {
    let (mut app, folder) = adrift("no_main_level");
    save(&mut app);
    for world_has in [None, Some("pond"), Some("arena")] {
        app.unload_group(BATTLE);
        app.world().resource_mut::<Groups>().wake(Group::MAIN);
        if let Some(level) = world_has {
            app.load_level_into(level, Group(2)).expect(level);
        }
        saves(&app).load("slot1");
        app.update(TICK, &[]);
        assert!(app.world().resource::<StateMachine>().is(StateKind::InGame));
        assert_eq!(levels(&app), named(&[(BATTLE, "arena")]), "{world_has:?}");
        assert_eq!(place_of(&app, STONE), Some((Vec2::new(12.0, 12.0), BATTLE)));
        assert_eq!(state(&app, [Group::MAIN]), [(false, false)]);
        assert!(on_the_arena_s_grid(&app));
        // The arena's tall tile, stone and buoy, and the raider, each once.
        assert_eq!(app.world().entity_count(), 4);
        app.update(TICK, &[]);
        let heard = heard(&app);
        assert!(
            matches!(heard[..], [("tick", SaveEvent::Loaded { .. })]),
            "{heard:?}"
        );
    }

    // A save with no level in any group takes them away.
    app.unload_group(BATTLE);
    save(&mut app);
    app.load_level_into("arena", BATTLE).expect("the arena");
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    assert_eq!(levels(&app), []);
    assert_eq!(app.world().entity_count(), 0);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_loaded_game_has_its_grid_in_use_before_its_first_tick() {
    let (mut app, folder) = adrift("grid_in_use");
    save(&mut app);
    end_battle(&mut app);
    // The map is awake, on a grid that the game's code gave it.
    let own = TileGrid::new(2, 1, 16.0, Vec2::ZERO);
    app.world().resource_mut::<Collisions>().set_grid(own);
    app.update(TICK, &[]);
    assert!(!on_the_arena_s_grid(&app));
    saves(&app).load("slot1");
    app.update(Duration::ZERO, &[]);
    assert_eq!(levels(&app), named(&[(BATTLE, "arena")]));
    assert!(on_the_arena_s_grid(&app));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_of_no_main_level_that_cannot_load_says_why() {
    let (mut app, folder) = adrift("no_main_level_bad");
    save(&mut app);
    // A prefab that no one cooked is found before anything is changed.
    let level = levels(&app);
    let entities = app.world().entity_count();
    edit(&folder, |data| {
        let mut entities = data.entities.iter_mut();
        let stone = entities
            .find(|entity| entity.id == STONE)
            .expect("the stone");
        stone.prefab = Some("boulder".to_string());
    });
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    let said = refused(&mut app);
    assert!(said.contains("data/prefabs/boulder.kbj"), "{said}");
    assert_eq!(levels(&app), level);
    assert_eq!(app.world().entity_count(), entities);
    assert!(on_the_arena_s_grid(&app));

    // So is a value that does not fit its component.
    edit(&folder, |data| {
        data.entities.retain(|entity| entity.id != STONE);
    });
    spoil(&folder, BUOY);
    with_groups(&folder, r#"{"levels":[{"group":2,"level":"pond"}]}"#);
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    let said = refused(&mut app);
    assert!(said.contains("Health.current"), "{said}");
    assert_eq!(levels(&app), level);
    assert_eq!(app.world().entity_count(), entities);
    assert_eq!(state(&app, [Group::MAIN]), [(false, false)]);

    // So is a level that the main group has by then: it keeps it, as the save
    // has none for it.
    edit(&folder, |data| data.entities.clear());
    with_groups(&folder, r#"{"levels":[{"group":2,"level":"pond"}]}"#);
    app.load_level("pond").expect("the pond");
    let level = levels(&app);
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    assert_eq!(
        refused(&mut app),
        "the level `pond` is in the group 0 already, and can be in one group at a time"
    );
    assert_eq!(levels(&app), level);
    assert_eq!(state(&app, [Group::MAIN]), [(false, false)]);
    crate::unload_level(app.world_mut());

    // A level that is not there is found once the last ones are gone.
    with_groups(&folder, r#"{"levels":[{"group":1,"level":"razed"}]}"#);
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    assert_eq!(
        refused(&mut app),
        "`levels/razed.klvl` could not be loaded: no such file"
    );
    assert_eq!(levels(&app), []);
    assert_eq!(state(&app, [Group::MAIN]), [(true, true)]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn what_systems_asked_for_before_a_save_is_restored_is_forgotten() {
    let (mut app, folder) = adrift("asked");
    save(&mut app);
    let save = {
        let path = folder.join("slot1.ksav");
        let data = read_file(&path, Limits::default()).expect("the save").data;
        let groups = SavedGroups::of_save(&data, "slot1.ksav").expect("its groups");
        Found {
            data,
            groups,
            from_backup: None,
        }
    };
    {
        let mut groups = app.world().resource_mut::<Groups>();
        groups.unload(BATTLE);
        groups.load_level_into("meadow", Group::MAIN);
    }
    let path = folder.join("slot1.ksav");
    let modes = GameModes::none();
    let event = restored(app.world_mut(), &modes, "slot1".to_string(), &path, save);
    assert!(matches!(event, SaveEvent::Loaded { .. }), "{event:?}");
    assert_eq!(app.world().resource_mut::<Groups>().take_asked(), []);
    // The grid of a game's own stays in the group it was set for.
    let own = TileGrid::new(2, 1, 16.0, Vec2::ZERO);
    app.world().resource_mut::<Collisions>().set_grid(own);
    assert!(on_the_arena_s_grid(&app));
    let _ = fs::remove_dir_all(&folder);
}
