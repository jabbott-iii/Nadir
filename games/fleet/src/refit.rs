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

//! The refit screen: the ship's slots and its hold, whose items the player
//! drags from one to another with the mouse, or carries with the keys or a
//! pad (roadmap M16.6).
//!
//! Tab, or a pad's `Back`, opens it at any time, and the battle holds still
//! until it closes (the user's choice, 2026-12-21): the game is `Paused`,
//! and the battle's systems run `InGame` alone. The same press closes it,
//! as do back, when nothing is carried, and its button.
//!
//! The screen changes nothing itself. The pointer is not in a replay, so
//! what the player does here becomes an [`Order`], a player command
//! (ADR-0130), and `take_orders` makes the changes from the tick's orders,
//! live or a replay's. That goes for the closing too: whether back closes
//! the screen depends on whether something is carried, which a replay does
//! not know of the pointer.
//!
//! A weapon put on the ship during a battle cools for its whole cooldown
//! first, on the battle's clock, so that swapping weapons back and forth
//! never fires more often than keeping one.

use std::fmt::Write as _;

use nadir::log::warn;
use nadir::menu::MenuActions;
use nadir::prelude::*;
use nadir::scene::Transition;
use nadir::ui::{self, Container, Insets, Length, Ui, UiPass};
use nadir::{PlayerCommand, PlayerCommands, read_ui_input};

use crate::Act;
use crate::art::Art;
use crate::battle::{Mounting, mount_turret};
use crate::beam::{Beam, Cooled};
use crate::flight::Triggers;
use crate::loadout::{CELLS, COLUMNS, Fitting, Item, Loadout, Place, Slot};
use crate::look::Look;

/// The screen's actions, among the game's.
const MENU: MenuActions<Act> = MenuActions {
    up: Act::Up,
    down: Act::Down,
    left: Act::Left,
    right: Act::Right,
    confirm: Act::Confirm,
    back: Act::Back,
    click: Act::Click,
};

/// What the player asks for on the refit screen: a player command, which a
/// replay keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    /// Move an item from a place to another ([`Loadout::shift`]).
    Move {
        /// Where it is.
        from: Place,
        /// Where it goes.
        to: Place,
    },
    /// Close the screen, and go on with the battle.
    Close,
}

impl PlayerCommand for Order {
    /// A byte that says which, then a byte for each place of a move.
    fn encode(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Move { from, to } => out.extend_from_slice(&[0, from.to_byte(), to.to_byte()]),
            Self::Close => out.push(1),
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        match *bytes {
            [0, from, to] => Some(Self::Move {
                from: Place::from_byte(from)?,
                to: Place::from_byte(to)?,
            }),
            [1] => Some(Self::Close),
            _ => None,
        }
    }
}

nadir::scene::reflect_struct! {
    /// The slot of the player's ship that a turret is fitted in: a refit of
    /// the slot takes the turret away. The raiders' turrets have none.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Mount {
        /// The slot.
        pub(crate) slot: Slot,
    }
}

impl Component for Mount {}

/// A slot's and a cell's side, the space between two cells, and between two
/// slots, in UI units.
const CELL: f32 = 22.0;
const CELL_GAP: f32 = 2.0;
const SLOT_GAP: f32 = 14.0;

/// The window's size, fixed, so that it is in its place from its first
/// pass; its padding; the space between its rows; and the width of the
/// column of slots.
const WINDOW: Vec2 = Vec2::new(300.0, 168.0);
const PADDING: f32 = 10.0;
const ROW_GAP: f32 = 6.0;
const SLOTS_WIDTH: f32 = 150.0;

/// The screen: a resource.
pub(crate) struct Refit {
    /// Its widgets, new each time it opens.
    pub(crate) ui: Ui,
    /// Each item's tooltip, in the order of [`Item::ALL`].
    tips: [String; Item::ALL.len()],
}

impl Refit {
    pub(crate) fn new() -> Self {
        Self {
            ui: Ui::new(),
            tips: Item::ALL.map(tip),
        }
    }
}

/// What `item`'s tooltip says: its name, and what it does.
fn tip(item: Item) -> String {
    let mut tip = String::from(item.name());
    // Writing to a `String` cannot fail.
    let _ = match item.fitting() {
        Fitting::Gun(gun) => write!(
            tip,
            "\nA gun, for a wing\nDamage {} a shot, {:.1} shots a second\nReach {}",
            gun.damage,
            60.0 / gun.cooldown as f32,
            gun.reach
        ),
        Fitting::Beam(beam) => write!(
            tip,
            "\nA beam, for the nose\nDamage {} a second, for {:.1} s\nCools for {:.1} s\nReach {}",
            beam.damage * 60.0,
            beam.most as f32 / 60.0,
            beam.cooldown as f32 / 60.0,
            beam.reach
        ),
        Fitting::Goods => write!(tip, "\nCargo"),
    };
    tip
}

/// In the battle: opens the screen as its action is pressed, after this
/// tick.
pub(crate) fn open(world: &World, _tick: &Tick) {
    if world
        .resource::<ActionState<Act>>()
        .just_pressed(Act::Refit)
    {
        world.resource_mut::<StateMachine>().set(GameState::Paused);
    }
}

/// As the screen opens: its widgets start anew, with the focus on the first
/// slot and nothing carried.
pub(crate) fn opened(world: &World, _transition: &Transition) {
    world.resource_mut::<Refit>().ui = Ui::new();
}

/// As the battle goes on after the screen: its triggers wait to be let go,
/// so that the press that closed the screen, which can be one of theirs,
/// does not fire.
pub(crate) fn closed(world: &World, transition: &Transition) {
    if transition.from.is_some() {
        world.resource_mut::<Triggers>().hold_back();
    }
}

/// The screen's tick: runs its widgets on the tick's actions and the
/// pointer, and sends what the player asks for as [`Order`]s.
pub(crate) fn run_screen(world: &World, _tick: &Tick) {
    let mut look = world.resource_mut::<Look>();
    let Look { style, measure, .. } = &mut *look;
    let mut refit = world.resource_mut::<Refit>();
    let Refit { ui, tips } = &mut *refit;
    let input = read_ui_input(world, &MENU, style.scale, &[]);
    let mut pass = ui.begin(&input, style, measure);
    let mut places = Places {
        loadout: *world.resource::<Loadout>(),
        art: *world.resource::<Art>(),
        tips,
        orders: world.resource_mut::<PlayerCommands<Order>>(),
    };

    pass.modal(
        pass.id("refit"),
        Container::column()
            .width(Length::Fixed(WINDOW.x))
            .height(Length::Fixed(WINDOW.y))
            .padding(Insets::all(PADDING))
            .spacing(ROW_GAP),
    );
    pass.label("Refit");
    pass.open(pass.id("both"), Container::row());
    pass.open(
        pass.id("slots"),
        Container::column()
            .width(Length::Fixed(SLOTS_WIDTH))
            .spacing(SLOT_GAP),
    );
    // As they are on the ship, its nose to the right: port is up.
    for slot in [Slot::PortWing, Slot::Nose, Slot::StarboardWing] {
        pass.open(pass.id(slot), Container::row().spacing(ROW_GAP));
        places.show(&mut pass, Place::Slot(slot));
        pass.open(pass.id("names"), Container::column());
        pass.label(slot.name());
        let fitted = places.loadout.at(Place::Slot(slot));
        pass.label(fitted.map_or("Empty", Item::name));
        pass.close();
        pass.close();
    }
    pass.close();
    pass.open(
        pass.id("hold"),
        Container::grid(u32::from(COLUMNS), Vec2::splat(CELL)).spacing(CELL_GAP),
    );
    for cell in 0..CELLS {
        places.show(&mut pass, Place::Cell(cell));
    }
    pass.close();
    pass.close();
    // Under the hold, not under the slots: right from a slot leads to the
    // hold, and not to a button that is nearer.
    pass.open(pass.id("foot"), Container::row());
    pass.space(SLOTS_WIDTH);
    let done = pass.button("Back to battle");
    pass.close();
    pass.label(crate::hud::hint(
        world,
        "Drag, or press Enter to take and put down",
        "A: take or put down   B: back",
    ));
    pass.close();

    let actions = world.resource::<ActionState<Act>>();
    if done || pass.back() || actions.just_pressed(Act::Refit) {
        places.orders.send(Order::Close);
    }
}

/// What the screen shows of the places, and sends of them.
struct Places<'a> {
    loadout: Loadout,
    art: Art,
    tips: &'a [String; Item::ALL.len()],
    orders: ResMut<'a, PlayerCommands<Order>>,
}

impl Places<'_> {
    /// The slot of drag and drop of `place`, with what it holds and its
    /// tooltip: what is dropped there, if it may go there, is sent as a
    /// move.
    fn show(&mut self, pass: &mut UiPass<'_>, place: Place) {
        let held = self.loadout.at(place);
        let shown = held.map(|item| ui::Item {
            payload: place,
            sprite: self.art.items[item as usize].draw(Vec2::ZERO),
        });
        let dropped = pass.slot(place, Vec2::splat(CELL), shown, |&from| {
            self.loadout.takes(from, place)
        });
        if let Some(dropped) = dropped {
            self.orders.send(Order::Move {
                from: dropped.payload,
                to: place,
            });
        }
        if let Some(item) = held {
            pass.tooltip(&self.tips[item as usize]);
        }
    }
}

/// Draws the screen over the battle.
pub(crate) fn draw_screen(world: &World, _frame: &Frame) {
    let refit = world.resource::<Refit>();
    refit.ui.draw(&mut world.resource_mut::<RenderFrame>().ui);
}

/// Does what the tick's orders ask: moves the items, puts the weapons of
/// each slot whose item changed on the player's ship, if it is there, and
/// closes the screen. A move that a place refuses, which the screen never
/// sends, is logged and left out.
pub(crate) fn take_orders(world: &World, _tick: &Tick) {
    let orders = world.resource::<PlayerCommands<Order>>();
    if orders.is_empty() {
        return;
    }
    let mut loadout = world.resource_mut::<Loadout>();
    let before = loadout.slots();
    for order in orders.iter() {
        match *order {
            Order::Move { from, to } => {
                if !loadout.shift(from, to) {
                    warn!("a move from {from:?} to {to:?} is refused");
                }
            }
            Order::Close => world.resource_mut::<StateMachine>().set(GameState::InGame),
        }
    }
    let after = loadout.slots();
    let players = world.read::<Player>();
    let transforms = world.read::<Transform>();
    let ships = players.entities().iter();
    let mut ships = ships.filter_map(|&ship| Some((ship, *transforms.get(ship)?)));
    let Some(ship) = ships.next() else {
        return;
    };
    let mut commands = world.commands();
    for ((slot, before), after) in Slot::ALL.into_iter().zip(before).zip(after) {
        if before != after {
            strip(world, &mut commands, ship.0, slot);
            fit(world, &mut commands, ship, slot, after, Weapons::Cooling);
        }
    }
}

/// Takes the weapon in `slot` off the player's ship, with its timer: a
/// turret's goes with it.
fn strip(world: &World, commands: &mut Commands<'_>, ship: Entity, slot: Slot) {
    for (turret, mount) in world.read::<Mount>().iter() {
        if mount.slot == slot {
            commands.despawn(turret);
        }
    }
    if slot == Slot::Nose {
        commands.remove::<Beam>(ship);
        world
            .resource_mut::<Timers>()
            .cancel(&Cooled { ship: Some(ship) });
    }
}

/// How the weapons are as they come onto the ship.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weapons {
    /// They may fire at once: the ship comes with them.
    Ready,
    /// They cool first: a refit put them there.
    Cooling,
}

/// Puts `item`, if it is a weapon that `slot` takes, on the player's ship,
/// which is where it is given, through `commands`: a gun is a turret on the
/// slot's wing, and a beam the ship's own.
pub(crate) fn fit(
    world: &World,
    commands: &mut Commands<'_>,
    ship: (Entity, Transform),
    slot: Slot,
    item: Option<Item>,
    weapons: Weapons,
) {
    let Some(item) = item.filter(|&item| slot.takes(item)) else {
        return;
    };
    let cooling = weapons == Weapons::Cooling;
    match item.fitting() {
        Fitting::Gun(gun) => {
            let mounting = Mounting {
                at: slot.mount(),
                turret: gun,
                tint: item.tint(),
                wait: if cooling { u64::from(gun.cooldown) } else { 0 },
            };
            let turret = mount_turret(world, commands, ship, mounting);
            commands.insert(turret, Mount { slot });
        }
        Fitting::Beam(beam) => {
            let ship = ship.0;
            commands.insert(ship, Beam { cooling, ..beam });
            if cooling {
                world
                    .resource_mut::<Timers>()
                    .schedule_in(u64::from(beam.cooldown), Cooled { ship: Some(ship) });
            }
        }
        Fitting::Goods => {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use nadir::render::UiDraw;
    use nadir::ui::UiId;
    use nadir::{Event, GamepadId, WindowSize, world_hash};

    use super::*;
    use crate::battle::{Opening, RESPAWN};
    use crate::tests::{battle, battle_under, children, key, player, run, wreck};
    use crate::weapons::{Integrity, Shot, Turret};

    const PORT: Place = Place::Slot(Slot::PortWing);
    const STARBOARD: Place = Place::Slot(Slot::StarboardWing);
    const NOSE: Place = Place::Slot(Slot::Nose);

    const PAD: GamepadId = GamepadId::from_raw(1);

    fn pad(button: GamepadButton, pressed: bool) -> Event {
        Event::GamepadButton {
            id: PAD,
            button,
            pressed,
        }
    }

    /// Presses and lets go, in a tick each.
    fn tap(app: &mut App, code: Key) {
        run(app, 1, &[key(code, true)]);
        run(app, 1, &[key(code, false)]);
    }

    fn push(app: &mut App, button: GamepadButton) {
        run(app, 1, &[pad(button, true)]);
        run(app, 1, &[pad(button, false)]);
    }

    fn state(app: &App) -> GameState {
        app.world().resource::<StateMachine>().state().clone()
    }

    fn loadout(app: &App) -> Loadout {
        *app.world().resource::<Loadout>()
    }

    /// Opens the screen, by Tab, and gives it a tick to lay itself out.
    fn open_screen(app: &mut App) {
        assert_eq!(state(app), GameState::InGame);
        tap(app, Key::Tab);
        assert_eq!(state(app), GameState::Paused);
    }

    fn close_screen(app: &mut App) {
        tap(app, Key::Tab);
        assert_eq!(state(app), GameState::InGame);
    }

    /// The orders of every tick so far, in turn: a tick's own are gone once
    /// it ends.
    struct Sent(Vec<Order>);

    fn log_orders(world: &World, _tick: &Tick) {
        let orders = world.resource::<PlayerCommands<Order>>();
        world.resource_mut::<Sent>().0.extend(orders.iter());
    }

    /// The battle that `opening` opens, in a window twice the UI's size,
    /// with its orders logged.
    pub(crate) fn windowed(opening: Opening) -> App {
        windowed_under(opening, ScheduleMode::Serial)
    }

    /// [`windowed`], under `schedule`.
    pub(crate) fn windowed_under(opening: Opening, schedule: ScheduleMode) -> App {
        let mut app = battle_under(opening, schedule)
            .insert_resource(Sent(Vec::new()))
            .add_fixed_system(FixedStage::Cleanup, "log_orders", log_orders);
        *app.world_mut().resource_mut::<WindowSize>() = WindowSize(UVec2::new(960, 540));
        app
    }

    /// The quiet battle with its screen open.
    fn screen() -> App {
        let mut app = windowed(Opening::Quiet);
        open_screen(&mut app);
        app
    }

    /// The rect of the widget or container named by `path` under the
    /// window, in UI units.
    fn rect(app: &App, path: UiId) -> Rect {
        let refit = app.world().resource::<Refit>();
        let rect = refit.ui.layout().rect(path);
        rect.unwrap_or_else(|| panic!("the screen does not show {path:?}"))
    }

    fn window() -> UiId {
        UiId::ROOT.with("refit")
    }

    fn place_id(place: Place) -> UiId {
        let both = window().with("both");
        match place {
            Place::Slot(slot) => both.with("slots").with(slot).with(place),
            Place::Cell(_) => both.with("hold").with(place),
        }
    }

    fn button_id() -> UiId {
        window().with("foot").with("Back to battle")
    }

    /// The middle of `place`, in the window's pixels.
    pub(crate) fn pixel(app: &App, place: Place) -> Vec2 {
        rect(app, place_id(place)).center() * 2.0
    }

    fn click(pressed: bool) -> Event {
        Event::MouseButton {
            button: MouseButton::Left,
            pressed,
        }
    }

    /// The events of a drag from the pixel `from` to `to`, a tick each.
    pub(crate) fn dragging(from: Vec2, to: Vec2) -> [Vec<Event>; 6] {
        [
            vec![Event::MouseMoved(from)],
            vec![click(true)],
            vec![Event::MouseMoved(from + Vec2::new(8.0, 0.0))],
            vec![Event::MouseMoved(to)],
            vec![click(false)],
            vec![],
        ]
    }

    /// Drags what is at `from` onto `to` with the mouse. Returns the orders
    /// the screen sent.
    fn drag(app: &mut App, from: Place, to: Place) -> Vec<Order> {
        app.world().resource_mut::<Sent>().0.clear();
        for events in dragging(pixel(app, from), pixel(app, to)) {
            run(app, 1, &events);
        }
        app.world().resource::<Sent>().0.clone()
    }

    /// The place whose item is carried.
    fn carried(app: &App) -> Option<Place> {
        app.world().resource::<Refit>().ui.carried::<Place>()
    }

    /// The turrets in `slot` of the player's ship.
    fn guns(app: &App, slot: Slot) -> Vec<(Entity, Turret)> {
        let world = app.world();
        let ship = player(app);
        let mounts = world.read::<Mount>();
        let turrets = world.read::<Turret>();
        children::<Turret>(app, ship)
            .into_iter()
            .filter(|&turret| mounts.get(turret).is_some_and(|it| it.slot == slot))
            .map(|turret| (turret, *turrets.get(turret).expect("a turret")))
            .collect()
    }

    fn gun(item: Item, cooling: bool) -> Turret {
        match item.fitting() {
            Fitting::Gun(gun) => Turret { cooling, ..gun },
            other => panic!("{item:?} is {other:?}"),
        }
    }

    /// The gun in `slot`, its one turret.
    fn gun_in(app: &App, slot: Slot) -> Turret {
        let guns = guns(app, slot);
        assert_eq!(guns.len(), 1, "{slot:?}");
        guns[0].1
    }

    fn beam(app: &App) -> Option<Beam> {
        app.world().read::<Beam>().get(player(app)).copied()
    }

    fn beam_of(item: Item, cooling: bool) -> Beam {
        match item.fitting() {
            Fitting::Beam(beam) => Beam { cooling, ..beam },
            other => panic!("{item:?} is {other:?}"),
        }
    }

    /// What each shot in flight takes off a hull.
    fn shots(app: &App) -> Vec<f32> {
        let shots = app.world().read::<Shot>();
        shots.iter().map(|(_, shot)| shot.damage).collect()
    }

    /// The texts the frame's UI draws.
    fn texts(app: &App) -> Vec<String> {
        let out = app.world().resource::<RenderFrame>();
        let texts = out.ui.iter().filter_map(|(draw, _)| match draw {
            UiDraw::Text(_, text) => Some(text.to_string()),
            _ => None,
        });
        texts.collect()
    }

    #[test]
    fn the_battle_holds_still_while_the_screen_is_open_and_goes_on_after() {
        let mut app = windowed(Opening::Battle);
        run(&mut app, 200, &[key(Key::Space, true), key(Key::W, true)]);
        run(&mut app, 1, &[key(Key::Tab, true)]);
        // The tick that opened it is the battle's; the next, the screen's.
        assert_eq!(state(&app), GameState::Paused);
        let still = app.world_hash();
        let clock = app.world().resource::<Timers>().tick();
        assert!(!shots(&app).is_empty(), "shots are in flight");
        run(&mut app, 90, &[key(Key::Tab, false)]);
        assert_eq!(world_hash(app.world()), still);
        assert_eq!(app.world().resource::<Timers>().tick(), clock);
        run(&mut app, 1, &[key(Key::Tab, true)]);
        assert_eq!(state(&app), GameState::InGame);
        assert_eq!(app.world_hash(), still, "closed after the tick");
        run(&mut app, 1, &[]);
        assert_ne!(app.world_hash(), still);
        assert_eq!(app.world().resource::<Timers>().tick(), clock + 1);
        // Going on is no new battle: one ship, and the first wave.
        assert_eq!(app.world().read::<Player>().len(), 1);
        assert_eq!(app.world().resource::<crate::battle::Battle>().wave, 1);
    }

    #[test]
    fn the_mouse_drags_a_gun_onto_a_wing_and_the_ship_fights_with_it() {
        let mut app = screen();
        let ship = player(&app);
        let other = guns(&app, Slot::StarboardWing);
        let (from, to) = (Place::Cell(0), PORT);
        assert_eq!(drag(&mut app, from, to), [Order::Move { from, to }]);
        assert_eq!(loadout(&app).at(PORT), Some(Item::HeavyCannon));
        assert_eq!(loadout(&app).at(Place::Cell(0)), Some(Item::Autocannon));
        // The turret of that wing is the cannon, where the last was, tinted
        // as its icon, and cools; the other's is the one it was.
        assert_eq!(
            gun_in(&app, Slot::PortWing),
            gun(Item::HeavyCannon, true),
            "it cools first"
        );
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
        assert_eq!(guns(&app, Slot::StarboardWing), other);
        {
            let world = app.world();
            let (turret, _) = guns(&app, Slot::PortWing)[0];
            let parents = world.read::<Parent>();
            let parent = parents.get(turret).expect("a parent");
            assert_eq!(parent.offset, Vec2::new(-3.0, -7.0));
            let sprites = world.read::<Sprite>();
            let sprite = sprites.get(turret).expect("a sprite");
            assert_eq!(sprite.color, Item::HeavyCannon.tint());
        }
        // Fired from the first tick on: the starboard gun at once, and the
        // cannon once its 45 ticks are over.
        close_screen(&mut app);
        run(&mut app, 43, &[key(Key::Space, true)]);
        assert_eq!(shots(&app).iter().filter(|&&it| it == 20.0).count(), 0);
        assert!(shots(&app).contains(&4.0));
        run(&mut app, 1, &[]);
        assert_eq!(shots(&app).iter().filter(|&&it| it == 20.0).count(), 1);
    }

    #[test]
    fn a_pad_opens_the_screen_carries_a_beam_to_the_nose_and_closes_it() {
        let mut app = windowed(Opening::Quiet);
        push(&mut app, GamepadButton::Back);
        assert_eq!(state(&app), GameState::Paused);
        // From the first slot, the port wing's, right to the hold's first
        // cell, twice right to the cutter, and take it.
        for _ in 0..3 {
            push(&mut app, GamepadButton::DPadRight);
        }
        push(&mut app, GamepadButton::A);
        assert_eq!(carried(&app), Some(Place::Cell(2)));
        // Left to the port wing, which refuses it, then down to the nose.
        for _ in 0..3 {
            push(&mut app, GamepadButton::DPadLeft);
        }
        push(&mut app, GamepadButton::DPadDown);
        assert_eq!(carried(&app), Some(Place::Cell(2)));
        push(&mut app, GamepadButton::A);
        assert_eq!(carried(&app), None);
        assert_eq!(loadout(&app).at(NOSE), Some(Item::Cutter));
        assert_eq!(loadout(&app).at(Place::Cell(2)), Some(Item::Lance));
        assert_eq!(beam(&app), Some(beam_of(Item::Cutter, true)));

        // `B` closes it. The same button fires the beam in the battle, but
        // not before it is let go and pressed again, and has cooled.
        run(&mut app, 1, &[pad(GamepadButton::B, true)]);
        assert_eq!(state(&app), GameState::InGame);
        run(&mut app, 149, &[]);
        assert!(beam(&app).expect("a beam").cooling);
        run(&mut app, 20, &[]);
        assert_eq!(beam(&app), Some(beam_of(Item::Cutter, false)), "held back");
        run(&mut app, 1, &[pad(GamepadButton::B, false)]);
        run(&mut app, 1, &[pad(GamepadButton::B, true)]);
        let firing = beam(&app).expect("a beam");
        assert_eq!((firing.fired, firing.length), (1, 150.0));
    }

    /// The place that has the focus, or `None` for the button's.
    fn focused(app: &App) -> Option<Place> {
        let focused = app.world().resource::<Refit>().ui.focused();
        let focused = focused.expect("a focus");
        if focused == button_id() {
            return None;
        }
        let mut places = (0..=u8::MAX).filter_map(Place::from_byte);
        let place = places.find(|&place| place_id(place) == focused);
        Some(place.expect("a place"))
    }

    #[test]
    fn the_stick_leads_from_each_slot_to_the_hold_and_down_to_the_button() {
        let mut app = screen();
        let lean = |app: &mut App, axis, value| {
            for value in [value, 0.0] {
                let id = PAD;
                run(app, 1, &[Event::GamepadAxis { id, axis, value }]);
            }
        };
        let (x, y) = (GamepadAxis::LeftX, GamepadAxis::LeftY);
        // Each slot leads right to the row of cells beside it, and that row
        // back to it.
        for (slot, row) in [(PORT, 0), (NOSE, 1), (STARBOARD, 3)] {
            assert_eq!(focused(&app), Some(slot));
            lean(&mut app, x, 1.0);
            let Some(Place::Cell(cell)) = focused(&app) else {
                panic!("right of {slot:?} is {:?}", focused(&app));
            };
            assert_eq!((cell % COLUMNS, cell / COLUMNS), (0, row), "{slot:?}");
            lean(&mut app, x, -1.0);
            assert_eq!(focused(&app), Some(slot));
            lean(&mut app, y, 1.0);
        }
        assert_eq!(focused(&app), None, "the button, under them all");
    }

    #[test]
    fn what_a_place_refuses_goes_back_and_changes_nothing() {
        for (from, to) in [
            (Place::Cell(5), PORT),
            (Place::Cell(2), STARBOARD),
            (Place::Cell(1), NOSE),
            (PORT, Place::Cell(7)),
        ] {
            let mut app = screen();
            let hash = app.world_hash();
            // The slot itself refuses it: no order asks for the move.
            assert_eq!(drag(&mut app, from, to), [], "{from:?} to {to:?}");
            assert_eq!(loadout(&app), Loadout::starting(), "{from:?} to {to:?}");
            assert_eq!(app.world_hash(), hash, "the ship is as it was");
            assert_eq!(carried(&app), None);
        }
    }

    #[test]
    fn an_emptied_slot_leaves_the_ship_without_its_weapon() {
        let mut app = screen();
        let ship = player(&app);
        drag(&mut app, STARBOARD, Place::Cell(19));
        drag(&mut app, NOSE, Place::Cell(18));
        assert_eq!(guns(&app, Slot::StarboardWing), []);
        assert_eq!(children::<Turret>(&app, ship).len(), 1);
        assert_eq!(beam(&app), None);
        assert!(texts(&app).contains(&"Empty".to_string()));
        close_screen(&mut app);
        run(
            &mut app,
            30,
            &[key(Key::Space, true), key(Key::LeftShift, true)],
        );
        // The one gun's shots: at its first tick, and each ten after.
        assert_eq!(shots(&app), [4.0; 3]);
        assert_eq!(beam(&app), None);
        // And back: the lance cools before it fires again.
        open_screen(&mut app);
        drag(&mut app, Place::Cell(18), NOSE);
        assert_eq!(beam(&app), Some(beam_of(Item::Lance, true)));
    }

    #[test]
    fn a_beam_taken_away_as_it_cooled_does_not_ready_the_next_one_early() {
        let mut app = windowed(Opening::Quiet);
        // The lance fires for a tick, then cools for 180, of which 100
        // pass.
        run(&mut app, 1, &[key(Key::LeftShift, true)]);
        run(&mut app, 100, &[key(Key::LeftShift, false)]);
        assert!(beam(&app).expect("a beam").cooling);
        open_screen(&mut app);
        drag(&mut app, Place::Cell(2), NOSE);
        close_screen(&mut app);
        // The tick after closing ran in the battle: 149 of its 150 to go.
        run(&mut app, 148, &[]);
        assert_eq!(beam(&app), Some(beam_of(Item::Cutter, true)));
        run(&mut app, 1, &[]);
        assert_eq!(beam(&app), Some(beam_of(Item::Cutter, false)));
    }

    #[test]
    fn a_ship_that_comes_back_has_the_weapons_the_last_one_had() {
        let mut app = screen();
        drag(&mut app, Place::Cell(1), STARBOARD);
        close_screen(&mut app);
        wreck(&mut app);
        // A refit while the ship is gone goes to the next one.
        open_screen(&mut app);
        drag(&mut app, Place::Cell(2), NOSE);
        close_screen(&mut app);
        assert_eq!(app.world().read::<Player>().len(), 0);
        run(&mut app, RESPAWN as usize + 1, &[]);
        assert_eq!(gun_in(&app, Slot::PortWing), gun(Item::Autocannon, false));
        assert_eq!(
            gun_in(&app, Slot::StarboardWing),
            gun(Item::Repeater, false)
        );
        assert_eq!(beam(&app), Some(beam_of(Item::Cutter, false)));
        assert_eq!(app.world().read::<Turret>().len(), 2);
        assert_eq!(app.world().read::<Integrity>().len(), 1);
    }

    #[test]
    fn back_puts_back_what_is_carried_first_and_then_closes_the_screen() {
        let mut app = screen();
        tap(&mut app, Key::Enter);
        assert_eq!(carried(&app), Some(PORT));
        tap(&mut app, Key::Escape);
        assert_eq!(carried(&app), None);
        assert_eq!(state(&app), GameState::Paused);
        tap(&mut app, Key::Escape);
        assert_eq!(state(&app), GameState::InGame);
        // Closed while something is carried, it opens with nothing.
        open_screen(&mut app);
        tap(&mut app, Key::Enter);
        assert_eq!(carried(&app), Some(PORT));
        close_screen(&mut app);
        open_screen(&mut app);
        assert_eq!(carried(&app), None);
        assert_eq!(loadout(&app), Loadout::starting());
    }

    #[test]
    fn its_button_closes_it_by_a_click_or_by_space_which_does_not_fire() {
        let mut app = screen();
        let button = rect(&app, button_id()).center() * 2.0;
        run(&mut app, 1, &[Event::MouseMoved(button)]);
        run(&mut app, 1, &[click(true)]);
        assert_eq!(state(&app), GameState::Paused, "not before it comes up");
        run(&mut app, 1, &[click(false)]);
        assert_eq!(state(&app), GameState::InGame);

        open_screen(&mut app);
        run(&mut app, 1, &[Event::MouseMoved(Vec2::ZERO)]);
        for _ in 0..3 {
            tap(&mut app, Key::Down);
        }
        assert_eq!(focused(&app), None, "the button");
        run(&mut app, 1, &[key(Key::Space, true)]);
        assert_eq!(state(&app), GameState::InGame);
        run(&mut app, 30, &[]);
        assert_eq!(shots(&app), [], "Space is still down");
        run(&mut app, 1, &[key(Key::Space, false)]);
        run(&mut app, 1, &[key(Key::Space, true)]);
        assert_eq!(shots(&app), [4.0; 2]);
    }

    #[test]
    fn an_item_under_the_pointer_says_what_it_does() {
        assert_eq!(
            tip(Item::HeavyCannon),
            "Heavy cannon\nA gun, for a wing\nDamage 20 a shot, 1.3 shots a second\nReach 320"
        );
        assert_eq!(
            tip(Item::Lance),
            "Lance\nA beam, for the nose\nDamage 45 a second, for 1.0 s\nCools for 3.0 s\nReach 240"
        );
        assert_eq!(tip(Item::Ore), "Ore\nCargo");

        let mut app = screen();
        let cannon = tip(Item::HeavyCannon);
        let at = pixel(&app, Place::Cell(0));
        run(&mut app, 25, &[Event::MouseMoved(at)]);
        assert!(!texts(&app).contains(&cannon), "not at once");
        run(&mut app, 10, &[]);
        assert!(texts(&app).contains(&cannon));
        // The focus, on the port wing's gun, shows its own, for a pad.
        run(&mut app, 1, &[Event::MouseMoved(Vec2::ZERO)]);
        tap(&mut app, Key::Left);
        run(&mut app, 35, &[]);
        assert!(texts(&app).contains(&tip(Item::Autocannon)));
    }

    #[test]
    fn the_window_holds_every_place_the_button_and_the_help() {
        let app = screen();
        let frame = rect(&app, window());
        assert_eq!(frame.size(), WINDOW);
        assert_eq!(frame.center(), Vec2::new(240.0, 135.0));
        let inside = |rect: Rect| {
            let room = Rect::new(
                frame.min + Vec2::splat(PADDING),
                frame.max - Vec2::splat(PADDING),
            );
            room.min.x <= rect.min.x
                && room.min.y <= rect.min.y
                && rect.max.x <= room.max.x
                && rect.max.y <= room.max.y
        };
        let slots = Slot::ALL.map(Place::Slot);
        let mut shown: Vec<Rect> = slots
            .into_iter()
            .chain((0..CELLS).map(Place::Cell))
            .map(|place| rect(&app, place_id(place)))
            .collect();
        shown.push(rect(&app, button_id()));
        for (index, &one) in shown.iter().enumerate() {
            assert!(inside(one), "{one:?} in {frame:?}");
            for &other in &shown[index + 1..] {
                assert!(!one.intersects(other), "{one:?} and {other:?}");
            }
        }
        // The help's line is the last, under the button.
        let out = app.world().resource::<RenderFrame>();
        let look = app.world().resource::<Look>();
        for (draw, _) in out.ui.iter() {
            let UiDraw::Text(text, words) = draw else {
                continue;
            };
            if frame.contains(text.position) {
                let size = look.measure.font().measure(words, &text.layout).as_vec2();
                assert!(
                    inside(Rect::from_min_size(text.position, size)),
                    "{words:?} at {:?}, {size:?} large, in {frame:?}",
                    text.position
                );
            }
        }
    }

    #[test]
    fn an_order_is_read_back_as_it_was_written_and_nothing_else_is_one() {
        let mut orders = vec![Order::Close];
        let places: Vec<Place> = (0..=u8::MAX).filter_map(Place::from_byte).collect();
        for &from in &places {
            orders.extend(places.iter().map(|&to| Order::Move { from, to }));
        }
        assert_eq!(orders.len(), 1 + 23 * 23);
        for order in orders {
            let mut bytes = Vec::new();
            order.encode(&mut bytes);
            assert_eq!(Order::decode(&bytes), Some(order));
        }
        for bytes in [
            &[][..],
            &[0],
            &[0, 1],
            &[0, 1, 2, 3],
            &[0, 23, 0],
            &[0, 0, 23],
            &[1, 0],
            &[2],
            &[255, 0, 0],
        ] {
            assert_eq!(Order::decode(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn orders_of_one_tick_are_done_in_turn_and_a_refused_one_is_left_out() {
        let mut app = screen();
        let ship = player(&app);
        let send = |app: &App, from, to| {
            let mut orders = app.world().resource_mut::<PlayerCommands<Order>>();
            orders.send(Order::Move { from, to });
        };
        send(&app, Place::Cell(0), PORT);
        send(&app, Place::Cell(5), PORT);
        send(&app, Place::Cell(1), PORT);
        run(&mut app, 1, &[]);
        assert_eq!(loadout(&app).at(PORT), Some(Item::Repeater));
        assert_eq!(loadout(&app).at(Place::Cell(0)), Some(Item::Autocannon));
        assert_eq!(loadout(&app).at(Place::Cell(1)), Some(Item::HeavyCannon));
        assert_eq!(loadout(&app).at(Place::Cell(5)), Some(Item::Ore));
        // One turret a wing: the last gun's.
        assert_eq!(gun_in(&app, Slot::PortWing), gun(Item::Repeater, true));
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
    }

    #[test]
    fn the_screens_look_is_the_cooked_style_and_follows_it() {
        let mut app = battle(Opening::Quiet);
        let accent = Color::rgb(0x78, 0xd2, 0xff);
        {
            let mut look = app.world().resource_mut::<Look>();
            assert_eq!(look.style.colors.accent, accent);
            assert_eq!((look.style.padding, look.style.row), (4.0, 16.0));
            assert!(look.style.panel.is_some() && look.style.button.is_some());
            look.style.colors.accent = Color::BLACK;
        }
        run(&mut app, 1, &[]);
        assert_eq!(app.world().resource::<Look>().style.colors.accent, accent);
    }
}
