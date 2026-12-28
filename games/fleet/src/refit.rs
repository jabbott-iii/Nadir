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
//! pad (roadmap M16.6); and the ship's stats, which the weapons in the slots
//! change (roadmap M17.6). A stat under the pointer or the focus says where
//! its number comes from: the ship's own, then what each weapon and each of
//! the pilot's skills makes of it.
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
//! never fires more often than keeping one. For the same reason, a refit
//! that changes how much hull or shield the ship can have leaves it the
//! share of it that it had.

use std::fmt::Write as _;
use std::sync::Arc;

use nadir::log::warn;
use nadir::menu::MenuActions;
use nadir::prelude::*;
use nadir::scene::Transition;
use nadir::stats::{Modifier, Op, Origin, StatDefs, StatId};
use nadir::ui::{self, Alignment, Container, Insets, Length, Ui, UiPass};
use nadir::{PlayerCommand, PlayerCommands, read_ui_input};

use crate::Act;
use crate::battle::{Kind, Mounting, mount_turret};
use crate::beam::{Beam, Cooled};
use crate::flight::Triggers;
use crate::loadout::{CELLS, COLUMNS, Fitting, Item, Loadout, Place, Slot};
use crate::look::Look;
use crate::shields::Shield;
use crate::tables::{ItemDef, Tables};
use crate::weapons::Integrity;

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
/// pass; its padding; the space between its rows; the width of the column
/// of slots; the space between the hold and the column of stats; and that
/// column's width, which is all that is left.
const WINDOW: Vec2 = Vec2::new(400.0, 170.0);
const PADDING: f32 = 10.0;
const ROW_GAP: f32 = 6.0;
const SLOTS_WIDTH: f32 = 150.0;
const STATS_GAP: f32 = 12.0;
const STATS_WIDTH: f32 = 100.0;

/// The screen: a resource.
pub(crate) struct Refit {
    /// Its widgets, new each time it opens.
    pub(crate) ui: Ui,
    /// Each item's tooltip, in the order of the table's rows.
    tips: Vec<String>,
    /// The ship's stats as text, once it has shown them.
    readout: Option<Readout>,
}

impl Refit {
    /// The screen for the items of `tables`.
    pub(crate) fn new(tables: &Tables) -> Self {
        Self {
            ui: Ui::new(),
            tips: tips(tables),
            readout: None,
        }
    }

    /// Writes what it says anew, for `tables` that changed.
    #[cfg(feature = "dev")]
    pub(crate) fn rewrite(&mut self, tables: &Tables) {
        self.tips = tips(tables);
        self.readout = None;
    }

    /// Writes out the stats of the player's ship, which carries `loadout`,
    /// or with no ship there, those the next will have: only if they changed
    /// since it last did.
    fn read_stats(&mut self, world: &World, tables: &Tables, loadout: &Loadout) {
        let players = world.read::<Player>();
        let stats = world.read::<Stats>();
        let ship = players.entities().first().and_then(|&ship| stats.get(ship));
        let read = self.readout.as_ref();
        if read.is_some_and(|read| read.ship.as_ref() == ship && read.loadout == *loadout) {
            return;
        }
        let shown = ship.cloned().unwrap_or_else(|| {
            let defs = world.resource::<Arc<StatDefs>>();
            tables.stats(Kind::Ship, loadout, &defs)
        });
        let lines = shown.0.defs().stats().map(|stat| {
            let line = format!(
                "{} {}",
                tables.stat_name(stat),
                number(shown.value(stat), Sign::Minus)
            );
            let tip = line.clone() + &sources(&shown, stat, tables, loadout);
            (line, tip)
        });
        self.readout = Some(Readout {
            lines: lines.collect(),
            ship: ship.cloned(),
            loadout: *loadout,
        });
    }
}

/// The stats of the player's ship as text, and what they were read from.
struct Readout {
    /// Each stat's line, such as `Thrust 260`, and its tooltip, in the order
    /// of the table of stats.
    lines: Vec<(String, String)>,
    /// The ship's stats, or `None` if there was no ship.
    ship: Option<Stats>,
    /// What the ship carried.
    loadout: Loadout,
}

/// The tooltip of each item of `tables`, in their order.
fn tips(tables: &Tables) -> Vec<String> {
    let items = tables.items().iter();
    items.map(|item| tip(item, tables)).collect()
}

/// What the tooltip of `item`, one of `tables`', says: its name, what it
/// does, and what it changes of the ship.
fn tip(item: &ItemDef, tables: &Tables) -> String {
    let mut tip = item.name.clone();
    // Writing to a `String` cannot fail.
    let _ = match item.fitting {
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
            number(beam.damage * 60.0, Sign::Minus),
            beam.most as f32 / 60.0,
            beam.cooldown as f32 / 60.0,
            beam.reach
        ),
        Fitting::Goods => write!(tip, "\nCargo"),
    };
    for change in &item.changes {
        let name = tables.stat_name(change.stat);
        let _ = write!(tip, "\n{name} {}", changes(change.op, change.value));
    }
    tip
}

/// What `stat` of `stats` comes from, a line for each: the player's kind of
/// ship's own number, what each weapon of `loadout` and each skill makes of
/// it, in the order they count, and what the stat's limit does, if it holds
/// it.
fn sources(stats: &Stats, stat: StatId, tables: &Tables, loadout: &Loadout) -> String {
    let mut lines = String::new();
    for part in stats.0.contributions(stat) {
        let amount = number(part.amount, Sign::Both);
        // Writing to a `String` cannot fail.
        let _ = match part.origin {
            Origin::Base => {
                let ship = &tables.class(Kind::Ship).name;
                write!(lines, "\n{ship} {}", number(part.amount, Sign::Minus))
            }
            Origin::Modifier(applied) => {
                let Modifier {
                    op, value, source, ..
                } = applied.modifier;
                let name = tables.source_name(source, loadout);
                let name = name.as_deref().unwrap_or("Something else");
                match op {
                    Op::Flat => write!(lines, "\n{name} {amount}"),
                    Op::Percent | Op::Multiply | Op::Group(_) => {
                        write!(lines, "\n{name} {}: {amount}", changes(op, value))
                    }
                }
            }
            Origin::Cap => write!(lines, "\nIts limit {amount}"),
        };
    }
    lines
}

/// What `op` by `value` changes a stat by, as the screen says it: `-8`,
/// `+25%` or `x1.5`.
fn changes(op: Op, value: f32) -> String {
    match op {
        Op::Percent => number(value, Sign::Both) + "%",
        Op::Multiply => format!("x{}", number(value, Sign::Minus)),
        // The game's table has no groups.
        Op::Flat | Op::Group(_) => number(value, Sign::Both),
    }
}

/// Which signs [`number`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    /// `-` alone: for a value.
    Minus,
    /// `+` too: for a change.
    Both,
}

/// `value` with two decimals at most, and no zeros at their end: `2.72`,
/// `0.6`, `260`.
fn number(value: f32, sign: Sign) -> String {
    let text = match sign {
        Sign::Minus => format!("{value:.2}"),
        Sign::Both => format!("{value:+.2}"),
    };
    let text = text.trim_end_matches('0').trim_end_matches('.');
    match text {
        // Below 0 by less than it shows.
        "-0" => number(0.0, sign),
        _ => text.to_string(),
    }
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
    let tables = world.resource::<Tables>();
    let loadout = *world.resource::<Loadout>();
    let mut refit = world.resource_mut::<Refit>();
    refit.read_stats(world, &tables, &loadout);
    let Refit { ui, tips, readout } = &mut *refit;
    let input = read_ui_input(world, &MENU, style.scale, &[]);
    let mut pass = ui.begin(&input, style, measure);
    let mut places = Places {
        loadout,
        tables: &tables,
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
    pass.open(pass.id("columns"), Container::row());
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
        pass.label(fitted.map_or("Empty", |item| &tables.item(item).name));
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
    pass.space(STATS_GAP);
    pass.open(
        pass.id("stats"),
        Container::column()
            .width(Length::Fixed(STATS_WIDTH))
            .align(Alignment::Stretch),
    );
    let lines = readout.iter().flat_map(|readout| &readout.lines);
    for (row, (line, tip)) in lines.enumerate() {
        // A row, so that a pad's focus reaches its tooltip; it does nothing.
        pass.selectable(row, line, false);
        pass.tooltip(tip);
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
    tables: &'a Tables,
    tips: &'a [String],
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
            sprite: self.tables.item(item).icon.draw(Vec2::ZERO),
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
            pass.tooltip(&self.tips[usize::from(item.row)]);
        }
    }
}

/// Draws the screen over the battle.
pub(crate) fn draw_screen(world: &World, _frame: &Frame) {
    let refit = world.resource::<Refit>();
    refit.ui.draw(&mut world.resource_mut::<RenderFrame>().ui);
}

/// Does what the tick's orders ask: moves the items, puts the weapons of
/// each slot whose item changed on the player's ship, if it is there, with
/// what they change of its stats, and closes the screen. A move that a place
/// refuses, which the screen never sends, is logged and left out.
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
    let tables = world.resource::<Tables>();
    let mut stats = world.write::<Stats>();
    let mut commands = world.commands();
    for ((slot, before), after) in Slot::ALL.into_iter().zip(before).zip(after) {
        if before != after {
            strip(world, &mut commands, ship.0, slot);
            fit(world, &mut commands, ship, slot, after, Weapons::Cooling);
            if let Some(stats) = stats.get_mut(ship.0) {
                refit_stats(world, &tables, ship.0, stats, (slot, after));
            }
        }
    }
}

/// Changes the `stats` of `ship`, the player's, by what `item` changes in
/// `slot`, in place of what the item there before did. Its hull and its
/// shield keep the share they have of what they can.
fn refit_stats(
    world: &World,
    tables: &Tables,
    ship: Entity,
    stats: &mut Stats,
    (slot, item): (Slot, Option<Item>),
) {
    let most = |stats: &Stats| {
        let ids = tables.ids;
        (stats.value(ids.integrity), stats.value(ids.shield))
    };
    let (whole, full) = most(stats);
    tables.refit(stats, slot, item);
    let (new_whole, new_full) = most(stats);
    if let Some(integrity) = world.write::<Integrity>().get_mut(ship) {
        integrity.points = share_of(integrity.points, whole, new_whole);
    }
    if let Some(shield) = world.write::<Shield>().get_mut(ship) {
        shield.points = share_of(shield.points, full, new_full);
    }
}

/// What `points` of `before`, more than 0, come to as the same share of
/// `after`: all of it if they were all, and none if they were none.
fn share_of(points: f32, before: f32, after: f32) -> f32 {
    if before == after {
        points
    } else {
        after * (points / before)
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
    let tables = world.resource::<Tables>();
    let item = tables.item(item);
    let cooling = weapons == Weapons::Cooling;
    match item.fitting {
        Fitting::Gun(gun) => {
            let mounting = Mounting {
                at: tables.mount(slot),
                turret: gun,
                tint: item.tint,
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
    use crate::shields::take;
    use crate::tables::tests::add_change;
    #[cfg(feature = "dev")]
    use crate::tables::tests::{read_again, rename_stat};
    use crate::tests::{battle, battle_under, children, item, key, player, run, strips, wreck};
    use crate::weapons::{SHIELD_LAYER, Shot, Turret};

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

    /// Whether `place` holds the item whose id is `id`.
    fn holds(app: &App, place: Place, id: &str) -> bool {
        loadout(app).at(place) == Some(item(app, id))
    }

    /// The row of the item whose id is `id`.
    fn def(app: &App, id: &str) -> ItemDef {
        app.world().resource::<Tables>().item(item(app, id)).clone()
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
        let columns = window().with("columns");
        match place {
            Place::Slot(slot) => columns.with("slots").with(slot).with(place),
            Place::Cell(_) => columns.with("hold").with(place),
        }
    }

    /// The line of the stat at `row` of the table.
    fn stat_id(row: usize) -> UiId {
        window().with("columns").with("stats").with(row)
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

    /// The turret that the item `id` is.
    fn gun(app: &App, id: &str, cooling: bool) -> Turret {
        match def(app, id).fitting {
            Fitting::Gun(gun) => Turret { cooling, ..gun },
            other => panic!("{id} is {other:?}"),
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

    /// The beam that the item `id` is.
    fn beam_of(app: &App, id: &str, cooling: bool) -> Beam {
        match def(app, id).fitting {
            Fitting::Beam(beam) => Beam { cooling, ..beam },
            other => panic!("{id} is {other:?}"),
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
        assert!(holds(&app, PORT, "heavy_cannon"));
        assert!(holds(&app, Place::Cell(0), "autocannon"));
        // The turret of that wing is the cannon, where the last was, tinted
        // as its icon, and cools; the other's is the one it was.
        assert_eq!(
            gun_in(&app, Slot::PortWing),
            gun(&app, "heavy_cannon", true),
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
            assert_eq!(sprite.color, Color::rgb(255, 184, 104));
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
        assert!(holds(&app, NOSE, "cutter"));
        assert!(holds(&app, Place::Cell(2), "lance"));
        assert_eq!(beam(&app), Some(beam_of(&app, "cutter", true)));

        // `B` closes it. The same button fires the beam in the battle, but
        // not before it is let go and pressed again, and has cooled.
        run(&mut app, 1, &[pad(GamepadButton::B, true)]);
        assert_eq!(state(&app), GameState::InGame);
        run(&mut app, 149, &[]);
        assert!(beam(&app).expect("a beam").cooling);
        run(&mut app, 20, &[]);
        let ready = beam_of(&app, "cutter", false);
        assert_eq!(beam(&app), Some(ready), "held back");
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
            let (before, hash) = (loadout(&app), app.world_hash());
            // The slot itself refuses it: no order asks for the move.
            assert_eq!(drag(&mut app, from, to), [], "{from:?} to {to:?}");
            assert_eq!(loadout(&app), before, "{from:?} to {to:?}");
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
        assert_eq!(beam(&app), Some(beam_of(&app, "lance", true)));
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
        assert_eq!(beam(&app), Some(beam_of(&app, "cutter", true)));
        run(&mut app, 1, &[]);
        assert_eq!(beam(&app), Some(beam_of(&app, "cutter", false)));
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
        assert_eq!(gun_in(&app, Slot::PortWing), gun(&app, "autocannon", false));
        assert_eq!(
            gun_in(&app, Slot::StarboardWing),
            gun(&app, "repeater", false)
        );
        assert_eq!(beam(&app), Some(beam_of(&app, "cutter", false)));
        assert_eq!(app.world().read::<Turret>().len(), 2);
        assert_eq!(app.world().read::<Integrity>().len(), 1);
    }

    #[test]
    fn back_puts_back_what_is_carried_first_and_then_closes_the_screen() {
        let mut app = screen();
        let before = loadout(&app);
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
        assert_eq!(loadout(&app), before);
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

    /// The tooltip of the item whose id is `id`.
    fn item_tip(app: &App, id: &str) -> String {
        tip(&def(app, id), &app.world().resource::<Tables>())
    }

    #[test]
    fn an_item_under_the_pointer_says_what_it_does_and_what_it_changes() {
        let mut app = screen();
        assert_eq!(
            item_tip(&app, "heavy_cannon"),
            "Heavy cannon\nA gun, for a wing\nDamage 20 a shot, 1.3 shots a second\nReach 320\n\
             Turn rate -15%"
        );
        assert_eq!(
            item_tip(&app, "cutter"),
            "Cutter\nA beam, for the nose\nDamage 120 a second, for 0.7 s\nCools for 2.5 s\n\
             Reach 150\nShield -8"
        );
        assert_eq!(
            item_tip(&app, "lance"),
            "Lance\nA beam, for the nose\nDamage 45 a second, for 1.0 s\nCools for 3.0 s\nReach 240"
        );
        assert_eq!(item_tip(&app, "ore"), "Ore\nCargo");
        // 0.42 a tick is 25.199999 a second in an `f32`.
        let mut lance = def(&app, "lance");
        lance.fitting = Fitting::Beam(Beam {
            damage: 0.42,
            ..beam_of(&app, "lance", false)
        });
        let says = tip(&lance, &app.world().resource::<Tables>());
        assert!(
            says.contains("\nDamage 25.2 a second, for 1.0 s\n"),
            "{says}"
        );

        let cannon = item_tip(&app, "heavy_cannon");
        let at = pixel(&app, Place::Cell(0));
        run(&mut app, 25, &[Event::MouseMoved(at)]);
        assert!(!texts(&app).contains(&cannon), "not at once");
        run(&mut app, 10, &[]);
        assert!(texts(&app).contains(&cannon));
        // The focus, on the port wing's gun, shows its own, for a pad.
        run(&mut app, 1, &[Event::MouseMoved(Vec2::ZERO)]);
        tap(&mut app, Key::Left);
        run(&mut app, 35, &[]);
        assert!(texts(&app).contains(&item_tip(&app, "autocannon")));
    }

    /// The lines of the ship's stats that the screen draws, in the table's
    /// order.
    fn stat_lines(app: &App) -> Vec<String> {
        let names = [
            "Thrust",
            "Turn rate",
            "Top speed",
            "Damping",
            "Hull",
            "Shield",
        ];
        let drawn = texts(app);
        let lines = names.into_iter().map(|name| {
            // A tooltip has more lines than one.
            let of_it = |text: &&String| text.starts_with(name) && !text.contains('\n');
            let lines: Vec<_> = drawn.iter().filter(of_it).cloned().collect();
            assert_eq!(lines.len(), 1, "{name}: {drawn:?}");
            lines[0].clone()
        });
        lines.collect()
    }

    /// The tooltip of the stat at `row` of the table, which the pointer
    /// rests on until it is drawn.
    fn stat_tip(app: &mut App, row: usize) -> String {
        let at = rect(app, stat_id(row)).center() * 2.0;
        run(app, 35, &[Event::MouseMoved(at)]);
        let line = stat_lines(app)[row].clone();
        let tips = texts(app).into_iter();
        let mut tips = tips.filter(|text| text.contains('\n') && text.starts_with(&line));
        tips.next()
            .unwrap_or_else(|| panic!("no tooltip of {line}"))
    }

    /// The ship's stats, in the table's order.
    fn stats(app: &App) -> Vec<f32> {
        let stats = app.world().read::<Stats>();
        let stats = stats.get(player(app)).expect("stats");
        stats.0.defs().stats().map(|it| stats.value(it)).collect()
    }

    #[test]
    fn each_stat_says_what_it_is_and_what_each_part_of_it_comes_from() {
        let mut app = screen();
        assert_eq!(stats(&app), [260.0, 3.2, 170.0, 0.6, 100.0, 40.0]);
        assert_eq!(
            stat_lines(&app),
            [
                "Thrust 260",
                "Turn rate 3.2",
                "Top speed 170",
                "Damping 0.6",
                "Hull 100",
                "Shield 40"
            ]
        );
        assert_eq!(
            stat_tip(&mut app, 0),
            "Thrust 260\nCorvette 208\nBurn control +25%: +52"
        );
        assert_eq!(
            stat_tip(&mut app, 2),
            "Top speed 170\nCorvette 170",
            "nothing changes it"
        );
        assert_eq!(
            stat_tip(&mut app, 4),
            "Hull 100\nCorvette 80\nDamage control +25%: +20"
        );
    }

    #[test]
    fn a_refit_changes_the_ships_stats_and_what_the_screen_says_of_them() {
        let mut app = screen();
        // The heavy cannon slows the turn, the repeater makes it quicker,
        // each by a percent of the ship's own rate; and the cutter takes
        // from the shield before the skill adds its percent.
        drag(&mut app, Place::Cell(0), PORT);
        assert_eq!(stat_lines(&app)[1], "Turn rate 2.72");
        assert_eq!(
            stat_tip(&mut app, 1),
            "Turn rate 2.72\nCorvette 3.2\nHeavy cannon, port wing -15%: -0.48"
        );
        drag(&mut app, Place::Cell(1), STARBOARD);
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(
            stat_tip(&mut app, 1),
            "Turn rate 2.88\nCorvette 3.2\nHeavy cannon, port wing -15%: -0.48\n\
             Repeater, starboard wing +5%: +0.16"
        );
        assert_eq!(
            stat_tip(&mut app, 5),
            "Shield 30\nCorvette 32\nCutter, nose -8\nShield tuning +25%: +6"
        );
        assert_eq!(stats(&app)[5], 30.0);

        // The ship flies with them: a second of turning, at 2.88 radians a
        // second, but for the tick that closed the screen.
        close_screen(&mut app);
        let ship = player(&app);
        run(&mut app, 60, &[key(Key::D, true)]);
        let turned = app
            .world()
            .read::<Transform>()
            .get(ship)
            .map(|it| it.rotation);
        assert!(
            turned.is_some_and(|turned| (turned - 2.88).abs() < 1e-4),
            "{turned:?}"
        );
        run(&mut app, 1, &[key(Key::D, false)]);

        // Taken off, each takes its change with it.
        open_screen(&mut app);
        drag(&mut app, PORT, Place::Cell(19));
        drag(&mut app, NOSE, Place::Cell(18));
        assert_eq!(stat_lines(&app)[1], "Turn rate 3.36");
        assert_eq!(stats(&app)[5], 40.0);
        drag(&mut app, STARBOARD, Place::Cell(17));
        assert_eq!(stats(&app), [260.0, 3.2, 170.0, 0.6, 100.0, 40.0]);
        assert_eq!(stat_tip(&mut app, 1), "Turn rate 3.2\nCorvette 3.2");
    }

    #[test]
    fn a_weapon_that_goes_to_the_other_wing_changes_the_ship_from_there() {
        let mut app = screen();
        drag(&mut app, Place::Cell(0), PORT);
        assert_eq!(drag(&mut app, PORT, STARBOARD).len(), 1);
        assert_eq!(
            stat_tip(&mut app, 1),
            "Turn rate 2.72\nCorvette 3.2\nHeavy cannon, starboard wing -15%: -0.48"
        );
    }

    #[test]
    fn a_pads_focus_reaches_the_stats_and_reads_where_one_comes_from() {
        let mut app = screen();
        for _ in 0..6 {
            push(&mut app, GamepadButton::DPadRight);
        }
        let focus = |app: &App| app.world().resource::<Refit>().ui.focused();
        assert_eq!(focus(&app), Some(stat_id(0)), "past the hold's five cells");
        push(&mut app, GamepadButton::DPadDown);
        assert_eq!(focus(&app), Some(stat_id(1)));
        push(&mut app, GamepadButton::DPadUp);
        run(&mut app, 35, &[]);
        let tip = "Thrust 260\nCorvette 208\nBurn control +25%: +52".to_string();
        assert!(texts(&app).contains(&tip), "{:?}", texts(&app));
        // Pressing one does nothing.
        push(&mut app, GamepadButton::A);
        assert_eq!((state(&app), carried(&app)), (GameState::Paused, None));
        assert_eq!(app.world().resource::<Sent>().0, []);
        push(&mut app, GamepadButton::DPadLeft);
        assert_eq!(focused(&app), Some(Place::Cell(4)));
    }

    /// What is left of the ship's hull and of its shield.
    fn left(app: &App) -> (f32, f32) {
        let (world, ship) = (app.world(), player(app));
        let hull = world.read::<Integrity>().get(ship).map(|it| it.points);
        let shield = world.read::<Shield>().get(ship).map(|it| it.points);
        (hull.expect("an integrity"), shield.expect("a shield"))
    }

    #[test]
    fn a_refit_leaves_the_shield_the_share_it_had_so_that_none_is_gained() {
        let mut app = screen();
        let ship = player(&app);
        // Full, it is full after, both ways.
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (100.0, 30.0));
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (100.0, 40.0));
        // A quarter left is a quarter after, and back to what it was; the
        // hull, which no weapon changes, stays as it is.
        let set = |app: &mut App, hull: f32, shield: f32| {
            let world = app.world_mut();
            let mut hulls = world.write::<Integrity>();
            hulls.get_mut(ship).expect("an integrity").points = hull;
            drop(hulls);
            let mut shields = world.write::<Shield>();
            shields.get_mut(ship).expect("a shield").points = shield;
        };
        set(&mut app, 33.0, 10.0);
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (33.0, 7.5));
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (33.0, 10.0));
        // Down, it stays down.
        set(&mut app, 33.0, 0.0);
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (33.0, 0.0));
    }

    #[test]
    fn a_shield_recharges_to_what_its_ships_stats_say_and_is_brightest_there() {
        let mut app = windowed(Opening::Quiet);
        let ship = player(&app);
        // What it has on the tick before it is full again, and on that one,
        // after a hit of 5 points.
        let recharged = |app: &mut App| {
            let world = app.world();
            let mut shields = world.write::<Shield>();
            let shield = shields.get_mut(ship).expect("a shield");
            take(shield, ship, 5.0, &mut world.resource_mut::<Timers>());
            drop(shields);
            run(app, 239, &[]);
            let before = left(app).1;
            run(app, 1, &[]);
            (before, left(app).1)
        };
        let color = |app: &App| {
            let arcs = strips(app, SHIELD_LAYER);
            assert_eq!(arcs.len(), 1);
            arcs[0].1[0].color
        };
        let brightest = Color::rgba(90, 200, 255, 200);
        // With the lance it starts with, then with the cutter.
        assert_eq!(recharged(&mut app), (35.0, 40.0));
        assert_eq!(color(&app), brightest);
        open_screen(&mut app);
        drag(&mut app, Place::Cell(2), NOSE);
        close_screen(&mut app);
        assert_eq!(recharged(&mut app), (25.0, 30.0));
        assert_eq!(color(&app), brightest);
    }

    #[test]
    fn a_weapon_that_takes_from_the_hull_leaves_it_the_share_it_had_too() {
        let mut app = screen();
        // 80 less 16, and a quarter more of that: 80, not 100.
        add_change(&mut app, "cutter", "integrity", Op::Flat, -16.0);
        let ship = player(&app);
        let mut hulls = app.world_mut().write::<Integrity>();
        hulls.get_mut(ship).expect("an integrity").points = 50.0;
        drop(hulls);
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (40.0, 30.0));
        drag(&mut app, Place::Cell(2), NOSE);
        assert_eq!(left(&app), (50.0, 40.0));
    }

    #[test]
    fn a_share_of_what_there_can_be_is_kept_as_it_changes() {
        assert_eq!(share_of(40.0, 40.0, 30.0), 30.0);
        assert_eq!(share_of(10.0, 40.0, 30.0), 7.5);
        assert_eq!(share_of(0.0, 40.0, 30.0), 0.0);
        // The same bits, where nothing changes: 7 of 41 is not 41 times
        // the share, once rounded.
        assert_eq!(share_of(7.3, 41.0, 41.0), 7.3);
    }

    #[test]
    fn with_the_ship_gone_the_screen_shows_the_stats_of_the_next_one() {
        let mut app = windowed(Opening::Quiet);
        wreck(&mut app);
        open_screen(&mut app);
        assert_eq!(stat_lines(&app)[1], "Turn rate 3.2");
        drag(&mut app, Place::Cell(0), STARBOARD);
        assert_eq!(app.world().read::<Player>().len(), 0);
        assert_eq!(stat_lines(&app)[1], "Turn rate 2.72");
        assert_eq!(
            stat_tip(&mut app, 1),
            "Turn rate 2.72\nCorvette 3.2\nHeavy cannon, starboard wing -15%: -0.48"
        );
        close_screen(&mut app);
        run(&mut app, RESPAWN as usize + 1, &[]);
        assert_eq!(stats(&app), [260.0, 2.72, 170.0, 0.6, 100.0, 40.0]);
    }

    #[test]
    fn the_screen_follows_the_ships_stats_whatever_changes_them() {
        let mut app = screen();
        let ship = player(&app);
        let thrust = app.world().resource::<Tables>().ids.thrust;
        let nebula = nadir::stats::SourceId(999);
        let slowed = Modifier::new(thrust, Op::Multiply, 0.5, nebula);
        let mut stats = app.world_mut().write::<Stats>();
        stats.get_mut(ship).expect("stats").0.add(slowed);
        drop(stats);
        run(&mut app, 1, &[]);
        assert_eq!(stat_lines(&app)[0], "Thrust 130");
    }

    #[cfg(feature = "dev")]
    #[test]
    fn under_dev_the_screen_says_what_a_table_read_again_says() {
        let mut app = screen();
        let mut other = app.world().resource::<Tables>().clone();
        let cannon = item_tip(&app, "heavy_cannon");
        add_change(&mut app, "heavy_cannon", "thrust", Op::Flat, 5.0);
        std::mem::swap(&mut other, &mut *app.world_mut().resource_mut::<Tables>());
        // As if the game had started with the other tables.
        *app.world_mut().resource_mut::<Refit>() = Refit::new(&other);
        let says = app.world().resource::<Refit>().tips[1].clone();
        assert_eq!(says, format!("{cannon}\nThrust +5"));
        read_again(&mut app);
        assert_eq!(app.world().resource::<Refit>().tips[1], cannon);

        // The stats' lines too, though the ship's own stats stay as they
        // are.
        rename_stat(&mut app, "thrust", "Push");
        let renamed = Refit::new(&app.world().resource::<Tables>());
        *app.world_mut().resource_mut::<Refit>() = renamed;
        run(&mut app, 1, &[]);
        assert!(texts(&app).contains(&"Push 260".to_string()));
        read_again(&mut app);
        run(&mut app, 1, &[]);
        assert_eq!(stat_lines(&app)[0], "Thrust 260");
    }

    #[test]
    fn a_change_from_elsewhere_and_a_limit_are_told_too() {
        let app = battle(Opening::Quiet);
        let world = app.world();
        let tables = world.resource::<Tables>();
        let (ids, loadout) = (tables.ids, loadout(&app));
        let mut stats = tables.stats(Kind::Ship, &loadout, &world.resource());
        let says = |stats: &Stats, stat| sources(stats, stat, &tables, &loadout);
        // A number that is neither a skill's nor a slot's.
        let nebula = nadir::stats::SourceId(999);
        stats
            .0
            .add(Modifier::new(ids.damping, Op::Multiply, 1.5, nebula));
        assert_eq!(
            says(&stats, ids.damping),
            "\nCorvette 0.6\nSomething else x1.5: +0.3"
        );
        stats
            .0
            .add(Modifier::new(ids.damping, Op::Flat, 2.0, nebula));
        assert_eq!(
            says(&stats, ids.damping),
            "\nCorvette 0.6\nSomething else +2\nSomething else x1.5: +1.3\nIts limit -2.9"
        );
        assert_eq!(stats.value(ids.damping), 1.0);
    }

    #[test]
    fn a_number_has_two_decimals_at_most_and_no_zeros_at_its_end() {
        for (value, wanted, change) in [
            (260.0, "260", "+260"),
            (2.72, "2.72", "+2.72"),
            (0.6, "0.6", "+0.6"),
            (-0.48, "-0.48", "-0.48"),
            (100.0, "100", "+100"),
            (0.0, "0", "+0"),
            (-0.0, "0", "+0"),
            (-0.004, "0", "+0"),
            (1.999, "2", "+2"),
        ] {
            assert_eq!(number(value, Sign::Minus), wanted, "{value}");
            assert_eq!(number(value, Sign::Both), change, "{value}");
        }
    }

    #[test]
    fn the_window_holds_every_place_the_stats_the_button_and_the_help() {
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
        let rows = 0..stats(&app).len();
        let rows: Vec<Rect> = rows.map(|row| rect(&app, stat_id(row))).collect();
        for row in &rows {
            assert_eq!(row.width(), STATS_WIDTH, "whatever its text");
        }
        shown.extend(rows);
        assert_eq!(shown.len(), 3 + 20 + 6);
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
        assert!(holds(&app, PORT, "repeater"));
        assert!(holds(&app, Place::Cell(0), "autocannon"));
        assert!(holds(&app, Place::Cell(1), "heavy_cannon"));
        assert!(holds(&app, Place::Cell(5), "ore"));
        // One turret a wing, and its change alone: the last gun's.
        assert_eq!(gun_in(&app, Slot::PortWing), gun(&app, "repeater", true));
        assert_eq!(children::<Turret>(&app, ship).len(), 2);
        let turn_rate = stats(&app)[1];
        assert!((turn_rate - 3.36).abs() < 1e-6, "{turn_rate}");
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
