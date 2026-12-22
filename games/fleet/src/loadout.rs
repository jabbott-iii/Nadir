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

//! What the player's ship carries: the weapons in its slots, and the items
//! in its hold (roadmap M16.6; the stock and the slots are the user's
//! choices, 2026-12-21).
//!
//! The ship has three slots: one on each wing, which takes a gun, and one
//! in the nose, which takes a beam. Its hold is a grid of [`CELLS`] cells,
//! each empty or with one [`Item`]. The [`Loadout`] is the game's, not the
//! ship's: a ship that comes back after it broke up has the weapons the
//! last one had. What each weapon does is here, until the game's tables of
//! items are data (roadmap M17.6).
//!
//! Every change is a move from one [`Place`] to another
//! ([`Loadout::shift`]), which swaps what the two hold, so nothing is ever
//! lost: `refit.rs` asks for the moves, and puts the weapons on the ship.

use nadir::prelude::*;

use crate::beam::{Beam, NOSE};
use crate::weapons::{Side, Turret};

/// The hold's columns and rows.
pub(crate) const COLUMNS: u8 = 5;
pub(crate) const ROWS: u8 = 4;

/// The hold's cells, row after row.
pub(crate) const CELLS: u8 = COLUMNS * ROWS;

nadir::scene::reflect_enum! {
    /// Where on the player's ship a weapon is fitted.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub(crate) enum Slot {
        /// On the port wing: a gun.
        #[default]
        PortWing,
        /// On the starboard wing: a gun.
        StarboardWing,
        /// In the nose: a beam.
        Nose,
    }
}

impl Slot {
    /// Every slot, in order.
    pub(crate) const ALL: [Self; 3] = [Self::PortWing, Self::StarboardWing, Self::Nose];

    /// What the refit screen calls it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::PortWing => "Port wing",
            Self::StarboardWing => "Starboard wing",
            Self::Nose => "Nose",
        }
    }

    /// Where its turret's pivot is on the ship, in the ship's own pixels:
    /// from its middle, its nose to +X, as its hull's parts give their
    /// points. A beam comes from the nose itself, and has no turret.
    pub(crate) fn mount(self) -> Vec2 {
        match self {
            Self::PortWing => Vec2::new(-3.0, -7.0),
            Self::StarboardWing => Vec2::new(-3.0, 7.0),
            Self::Nose => Vec2::new(NOSE, 0.0),
        }
    }

    /// Whether `item` fits in it: a gun on a wing, and a beam in the nose.
    pub(crate) fn takes(self, item: Item) -> bool {
        match (self, item.fitting()) {
            (Self::PortWing | Self::StarboardWing, Fitting::Gun(_))
            | (Self::Nose, Fitting::Beam(_)) => true,
            (_, Fitting::Gun(_) | Fitting::Beam(_) | Fitting::Goods) => false,
        }
    }
}

/// Something the ship carries: a weapon, or goods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    /// The gun the ship starts with on each wing.
    Autocannon,
    /// A gun that hits hard, seldom, and turns slowly.
    HeavyCannon,
    /// A gun that fires fast, near.
    Repeater,
    /// The beam the ship starts with.
    Lance,
    /// A beam that is stronger, and shorter.
    Cutter,
    /// Goods, which no slot takes.
    Ore,
    Medicine,
    Parts,
}

/// What an item does in a slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fitting {
    /// It is a turret of a wing, as it is when it may fire.
    Gun(Turret),
    /// It is the ship's beam, as it is when it may fire.
    Beam(Beam),
    /// Nothing: it stays in the hold.
    Goods,
}

impl Item {
    /// Every item, in order.
    pub(crate) const ALL: [Self; 8] = [
        Self::Autocannon,
        Self::HeavyCannon,
        Self::Repeater,
        Self::Lance,
        Self::Cutter,
        Self::Ore,
        Self::Medicine,
        Self::Parts,
    ];

    /// What the screen calls it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Autocannon => "Autocannon",
            Self::HeavyCannon => "Heavy cannon",
            Self::Repeater => "Repeater",
            Self::Lance => "Lance",
            Self::Cutter => "Cutter",
            Self::Ore => "Ore",
            Self::Medicine => "Medicine",
            Self::Parts => "Machine parts",
        }
    }

    /// The name of its sprite, among `games/fleet/assets/sprites/`.
    pub(crate) fn sprite(self) -> &'static str {
        match self {
            Self::Autocannon => "sprites/item_autocannon",
            Self::HeavyCannon => "sprites/item_heavy_cannon",
            Self::Repeater => "sprites/item_repeater",
            Self::Lance => "sprites/item_lance",
            Self::Cutter => "sprites/item_cutter",
            Self::Ore => "sprites/item_ore",
            Self::Medicine => "sprites/item_medicine",
            Self::Parts => "sprites/item_parts",
        }
    }

    /// The color its turret is tinted, on the ship: its icon's.
    pub(crate) fn tint(self) -> Color {
        match self {
            Self::HeavyCannon => Color::rgb(255, 184, 104),
            Self::Repeater => Color::rgb(132, 196, 255),
            Self::Autocannon
            | Self::Lance
            | Self::Cutter
            | Self::Ore
            | Self::Medicine
            | Self::Parts => Color::WHITE,
        }
    }

    /// What it does in a slot.
    pub(crate) fn fitting(self) -> Fitting {
        // How far a gun reaches, how fast it turns, the ticks between its
        // shots, their speed, and what each takes off a hull. A shot flies
        // `SHOT_TICKS`, 50: far enough at each of these speeds.
        let gun = |reach, turn_rate, cooldown, shot_speed, damage| {
            Fitting::Gun(Turret {
                side: Side::Player,
                reach,
                turn_rate,
                cooldown,
                cooling: false,
                shot_speed,
                damage,
                sighted_only: false,
            })
        };
        // How far a beam reaches from the nose, what it takes off each tick
        // it touches, the most ticks it fires at once, and the ticks it
        // cools for after.
        let beam = |reach, damage, most, cooldown| {
            Fitting::Beam(Beam {
                reach,
                damage,
                most,
                cooldown,
                fired: 0,
                cooling: false,
                length: 0.0,
            })
        };
        match self {
            Self::Autocannon => gun(280.0, 6.0, 10, 520.0, 4.0),
            Self::HeavyCannon => gun(320.0, 2.5, 45, 420.0, 20.0),
            Self::Repeater => gun(180.0, 10.0, 5, 600.0, 2.5),
            Self::Lance => beam(240.0, 0.75, 60, 180),
            Self::Cutter => beam(150.0, 2.0, 40, 150),
            Self::Ore | Self::Medicine | Self::Parts => Fitting::Goods,
        }
    }
}

/// Where the ship carries an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Place {
    /// Fitted to the ship.
    Slot(Slot),
    /// In the hold, in the cell of this number, row after row, from 0 to
    /// [`CELLS`] less 1. There is no other: a move from or to one is
    /// refused.
    Cell(u8),
}

impl Place {
    /// It as a byte, for a replay: the slots, then the cells.
    pub(crate) fn to_byte(self) -> u8 {
        match self {
            Self::Slot(slot) => slot as u8,
            Self::Cell(cell) => (Slot::ALL.len() as u8).saturating_add(cell),
        }
    }

    /// The place that [`Place::to_byte`] wrote as `byte`, or `None` if it is
    /// none's.
    pub(crate) fn from_byte(byte: u8) -> Option<Self> {
        if let Some(&slot) = Slot::ALL.get(usize::from(byte)) {
            return Some(Self::Slot(slot));
        }
        let cell = byte - Slot::ALL.len() as u8;
        (cell < CELLS).then_some(Self::Cell(cell))
    }
}

/// What the ship carries, and where: a resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Loadout {
    /// What each slot holds, in the order of [`Slot::ALL`].
    slots: [Option<Item>; Slot::ALL.len()],
    /// What each cell of the hold has, row after row.
    hold: [Option<Item>; CELLS as usize],
}

impl Loadout {
    /// What the ship starts with: an autocannon on each wing, a lance in
    /// the nose, a spare weapon of each other kind, and some goods.
    pub(crate) fn starting() -> Self {
        let mut hold = [None; CELLS as usize];
        for (cell, item) in [
            (0, Item::HeavyCannon),
            (1, Item::Repeater),
            (2, Item::Cutter),
            (5, Item::Ore),
            (6, Item::Ore),
            (7, Item::Medicine),
            (8, Item::Parts),
        ] {
            hold[cell] = Some(item);
        }
        Self {
            slots: [
                Some(Item::Autocannon),
                Some(Item::Autocannon),
                Some(Item::Lance),
            ],
            hold,
        }
    }

    /// What each slot holds, in the order of [`Slot::ALL`].
    pub(crate) fn slots(&self) -> [Option<Item>; Slot::ALL.len()] {
        self.slots
    }

    /// What is at `place`, if anything.
    pub(crate) fn at(&self, place: Place) -> Option<Item> {
        match place {
            Place::Slot(slot) => self.slots[slot as usize],
            Place::Cell(cell) => self.hold.get(usize::from(cell)).copied().flatten(),
        }
    }

    /// Whether what is at `from` may go to `to`: there is something, `to`
    /// is another place that takes it, and `from` takes what `to` holds, if
    /// anything, as the two swap.
    pub(crate) fn takes(&self, from: Place, to: Place) -> bool {
        let fits = |place, item| match place {
            Place::Slot(slot) => slot.takes(item),
            Place::Cell(cell) => cell < CELLS,
        };
        from != to
            && self.at(from).is_some_and(|item| fits(to, item))
            && self.at(to).is_none_or(|item| fits(from, item))
    }

    /// Moves what is at `from` to `to`, and what `to` held to `from`:
    /// `false`, with nothing moved, where [`Loadout::takes`] refuses it.
    pub(crate) fn shift(&mut self, from: Place, to: Place) -> bool {
        if !self.takes(from, to) {
            return false;
        }
        let (moved, back) = (self.at(from), self.at(to));
        self.put(to, moved);
        self.put(from, back);
        true
    }

    /// Puts `item`, or nothing, at `place`.
    fn put(&mut self, place: Place, item: Option<Item>) {
        match place {
            Place::Slot(slot) => self.slots[slot as usize] = item,
            Place::Cell(cell) => {
                if let Some(held) = self.hold.get_mut(usize::from(cell)) {
                    *held = item;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapons::SHOT_TICKS;

    const PORT: Place = Place::Slot(Slot::PortWing);
    const STARBOARD: Place = Place::Slot(Slot::StarboardWing);
    const NOSE: Place = Place::Slot(Slot::Nose);

    /// Every place there is.
    fn places() -> impl Iterator<Item = Place> {
        let slots = Slot::ALL.into_iter().map(Place::Slot);
        slots.chain((0..CELLS).map(Place::Cell))
    }

    #[test]
    fn the_ship_starts_with_its_guns_its_beam_the_spares_and_some_goods() {
        let loadout = Loadout::starting();
        assert_eq!(loadout.at(PORT), Some(Item::Autocannon));
        assert_eq!(loadout.at(STARBOARD), Some(Item::Autocannon));
        assert_eq!(loadout.at(NOSE), Some(Item::Lance));
        let held: Vec<(u8, Item)> = (0..CELLS)
            .filter_map(|cell| Some((cell, loadout.at(Place::Cell(cell))?)))
            .collect();
        assert_eq!(
            held,
            [
                (0, Item::HeavyCannon),
                (1, Item::Repeater),
                (2, Item::Cutter),
                (5, Item::Ore),
                (6, Item::Ore),
                (7, Item::Medicine),
                (8, Item::Parts),
            ]
        );
    }

    #[test]
    fn a_wing_takes_a_gun_the_nose_a_beam_and_no_slot_takes_goods() {
        let guns = [Item::Autocannon, Item::HeavyCannon, Item::Repeater];
        let beams = [Item::Lance, Item::Cutter];
        for item in Item::ALL {
            assert_eq!(Slot::PortWing.takes(item), guns.contains(&item), "{item:?}");
            assert_eq!(
                Slot::StarboardWing.takes(item),
                guns.contains(&item),
                "{item:?}"
            );
            assert_eq!(Slot::Nose.takes(item), beams.contains(&item), "{item:?}");
        }
    }

    #[test]
    fn a_move_swaps_what_the_two_places_hold() {
        let mut loadout = Loadout::starting();
        // A spare onto a fitted gun, a gun into an empty cell, goods among
        // the cells, and the guns of the two wings.
        assert!(loadout.shift(Place::Cell(0), PORT));
        assert_eq!(loadout.at(PORT), Some(Item::HeavyCannon));
        assert_eq!(loadout.at(Place::Cell(0)), Some(Item::Autocannon));
        assert!(loadout.shift(STARBOARD, Place::Cell(19)));
        assert_eq!(loadout.at(STARBOARD), None);
        assert_eq!(loadout.at(Place::Cell(19)), Some(Item::Autocannon));
        assert!(loadout.shift(Place::Cell(5), Place::Cell(7)));
        assert_eq!(loadout.at(Place::Cell(7)), Some(Item::Ore));
        assert_eq!(loadout.at(Place::Cell(5)), Some(Item::Medicine));
        assert!(loadout.shift(PORT, STARBOARD));
        assert_eq!(loadout.at(PORT), None);
        assert_eq!(loadout.at(STARBOARD), Some(Item::HeavyCannon));
    }

    #[test]
    fn a_move_that_either_place_refuses_changes_nothing() {
        let before = Loadout::starting();
        for (from, to, why) in [
            (Place::Cell(5), PORT, "goods on a wing"),
            (Place::Cell(2), PORT, "a beam on a wing"),
            (Place::Cell(0), NOSE, "a gun in the nose"),
            (PORT, NOSE, "a gun in the nose, and its beam on the wing"),
            (PORT, Place::Cell(5), "the ore would go to the wing"),
            (NOSE, Place::Cell(1), "the repeater would go to the nose"),
            (Place::Cell(3), Place::Cell(4), "nothing to move"),
            (Place::Cell(0), Place::Cell(0), "where it is"),
            (Place::Cell(0), Place::Cell(CELLS), "no such cell"),
            (Place::Cell(u8::MAX), Place::Cell(3), "from no such cell"),
        ] {
            let mut loadout = before;
            assert!(!loadout.takes(from, to), "{why}");
            assert!(!loadout.shift(from, to), "{why}");
            assert_eq!(loadout, before, "{why}");
        }
    }

    #[test]
    fn no_moves_lose_or_copy_an_item_or_misplace_one() {
        let count = |loadout: &Loadout| {
            Item::ALL.map(|item| {
                places()
                    .filter(|&place| loadout.at(place) == Some(item))
                    .count()
            })
        };
        let mut loadout = Loadout::starting();
        let stock = count(&loadout);
        let places: Vec<Place> = places().collect();
        let mut random = Pcg32::new(16, 6);
        let mut moved = 0;
        for _ in 0..5_000 {
            let from = places[random.range(0..places.len() as u32) as usize];
            let to = places[random.range(0..places.len() as u32) as usize];
            let allowed = loadout.takes(from, to);
            assert_eq!(loadout.shift(from, to), allowed);
            moved += u32::from(allowed);
            assert_eq!(count(&loadout), stock, "after {from:?} to {to:?}");
            for slot in Slot::ALL {
                let held = loadout.at(Place::Slot(slot));
                assert!(held.is_none_or(|item| slot.takes(item)), "{held:?}");
            }
        }
        assert!(moved > 500, "{moved} moves were allowed");
    }

    #[test]
    fn a_place_is_a_byte_and_no_other_byte_is_a_place() {
        let mut bytes = Vec::new();
        for place in places() {
            assert_eq!(Place::from_byte(place.to_byte()), Some(place));
            bytes.push(place.to_byte());
        }
        assert_eq!(bytes, (0..23).collect::<Vec<u8>>());
        for byte in 23..=u8::MAX {
            assert_eq!(Place::from_byte(byte), None, "{byte}");
        }
    }

    #[test]
    fn each_guns_shots_fly_as_far_as_it_reaches() {
        for item in Item::ALL {
            if let Fitting::Gun(gun) = item.fitting() {
                let range = gun.shot_speed * SHOT_TICKS as f32 / 60.0;
                assert!(range >= gun.reach, "{item:?}: {range}");
            }
        }
    }
}
