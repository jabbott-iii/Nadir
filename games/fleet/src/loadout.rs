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
//! in its hold (roadmap M15.6; the stock and the slots are the user's
//! choices, 2026-12-21).
//!
//! The ship has three slots: one on each wing, which takes a gun, and one
//! in the nose, which takes a beam. Its hold is a grid of [`CELLS`] cells,
//! each empty or with one [`Item`]. The [`Loadout`] is the game's, not the
//! ship's: a ship that comes back after it broke up has the weapons the
//! last one had. What each item is, and what the ship starts with, are
//! rows of the game's tables (`tables.rs`).
//!
//! Every change is a move from one [`Place`] to another
//! ([`Loadout::shift`]), which swaps what the two hold, so nothing is ever
//! lost: `refit.rs` asks for the moves, and puts the weapons on the ship.

use crate::beam::Beam;
use crate::weapons::Turret;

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

    /// The point of the ship's sprite where its weapon sits: a gun's
    /// turret's pivot, or where a beam starts.
    pub(crate) fn point(self) -> &'static str {
        match self {
            Self::PortWing => "port_wing",
            Self::StarboardWing => "starboard_wing",
            Self::Nose => "nose",
        }
    }

    /// Whether `item` fits in it: a gun on a wing, and a beam in the nose.
    pub(crate) fn takes(self, item: Item) -> bool {
        match (self, item.sort) {
            (Self::PortWing | Self::StarboardWing, Sort::Gun) | (Self::Nose, Sort::Beam) => true,
            (_, Sort::Gun | Sort::Beam | Sort::Goods) => false,
        }
    }
}

/// Something the ship carries: a row of `items.csv`, whose
/// `Tables::item` says what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    /// Its row, from 0.
    pub(crate) row: u16,
    /// What it is, which says where it fits.
    pub(crate) sort: Sort,
}

/// The sorts of item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    /// A gun, for a wing.
    Gun,
    /// A beam, for the nose.
    Beam,
    /// Goods, which no slot takes.
    Goods,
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
    /// Whether `item` fits there, whatever is there now.
    fn takes(self, item: Item) -> bool {
        match self {
            Self::Slot(slot) => slot.takes(item),
            Self::Cell(cell) => cell < CELLS,
        }
    }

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
    /// Nothing anywhere.
    pub(crate) const EMPTY: Self = Self {
        slots: [None; Slot::ALL.len()],
        hold: [None; CELLS as usize],
    };

    /// Puts `item` at `place`: `false`, with nothing changed, if there is
    /// something there or `place` does not take it.
    pub(crate) fn stow(&mut self, place: Place, item: Item) -> bool {
        let free = place.takes(item) && self.at(place).is_none();
        if free {
            self.put(place, Some(item));
        }
        free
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
        from != to
            && self.at(from).is_some_and(|item| to.takes(item))
            && self.at(to).is_none_or(|item| from.takes(item))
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
    use nadir::prelude::*;

    use super::*;

    const PORT: Place = Place::Slot(Slot::PortWing);
    const STARBOARD: Place = Place::Slot(Slot::StarboardWing);
    const NOSE: Place = Place::Slot(Slot::Nose);

    /// Items of three guns, two beams and three goods: where one may go
    /// depends on its sort alone.
    const ITEMS: [Item; 8] = [
        AUTOCANNON,
        HEAVY_CANNON,
        REPEATER,
        LANCE,
        CUTTER,
        ORE,
        MEDICINE,
        PARTS,
    ];
    const AUTOCANNON: Item = item(0, Sort::Gun);
    const HEAVY_CANNON: Item = item(1, Sort::Gun);
    const REPEATER: Item = item(2, Sort::Gun);
    const LANCE: Item = item(3, Sort::Beam);
    const CUTTER: Item = item(4, Sort::Beam);
    const ORE: Item = item(5, Sort::Goods);
    const MEDICINE: Item = item(6, Sort::Goods);
    const PARTS: Item = item(7, Sort::Goods);

    const fn item(row: u16, sort: Sort) -> Item {
        Item { row, sort }
    }

    /// Every place there is.
    fn places() -> impl Iterator<Item = Place> {
        let slots = Slot::ALL.into_iter().map(Place::Slot);
        slots.chain((0..CELLS).map(Place::Cell))
    }

    /// A gun on each wing, a beam in the nose, and spares and goods in the
    /// hold.
    fn stocked() -> Loadout {
        let mut loadout = Loadout::EMPTY;
        for (place, item) in [
            (PORT, AUTOCANNON),
            (STARBOARD, AUTOCANNON),
            (NOSE, LANCE),
            (Place::Cell(0), HEAVY_CANNON),
            (Place::Cell(1), REPEATER),
            (Place::Cell(2), CUTTER),
            (Place::Cell(5), ORE),
            (Place::Cell(6), ORE),
            (Place::Cell(7), MEDICINE),
            (Place::Cell(8), PARTS),
        ] {
            assert!(loadout.stow(place, item), "{item:?} at {place:?}");
            assert_eq!(loadout.at(place), Some(item));
        }
        loadout
    }

    #[test]
    fn an_item_is_stowed_only_in_an_empty_place_that_takes_it() {
        assert!(places().all(|place| Loadout::EMPTY.at(place).is_none()));
        let before = stocked();
        for (place, item, why) in [
            (PORT, REPEATER, "a gun is there"),
            (Place::Cell(5), ORE, "ore is there"),
            (Place::Cell(CELLS), ORE, "no such cell"),
        ] {
            let mut loadout = before;
            assert!(!loadout.stow(place, item), "{why}");
            assert_eq!(loadout, before, "{why}");
        }
        for (place, item, why) in [
            (PORT, ORE, "goods on a wing"),
            (STARBOARD, LANCE, "a beam on a wing"),
            (NOSE, REPEATER, "a gun in the nose"),
        ] {
            let mut loadout = Loadout::EMPTY;
            assert!(!loadout.stow(place, item), "{why}");
            assert_eq!(loadout, Loadout::EMPTY, "{why}");
        }
    }

    #[test]
    fn a_wing_takes_a_gun_the_nose_a_beam_and_no_slot_takes_goods() {
        let guns = [AUTOCANNON, HEAVY_CANNON, REPEATER];
        let beams = [LANCE, CUTTER];
        for item in ITEMS {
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
        let mut loadout = stocked();
        // A spare onto a fitted gun, a gun into an empty cell, goods among
        // the cells, and the guns of the two wings.
        assert!(loadout.shift(Place::Cell(0), PORT));
        assert_eq!(loadout.at(PORT), Some(HEAVY_CANNON));
        assert_eq!(loadout.at(Place::Cell(0)), Some(AUTOCANNON));
        assert!(loadout.shift(STARBOARD, Place::Cell(19)));
        assert_eq!(loadout.at(STARBOARD), None);
        assert_eq!(loadout.at(Place::Cell(19)), Some(AUTOCANNON));
        assert!(loadout.shift(Place::Cell(5), Place::Cell(7)));
        assert_eq!(loadout.at(Place::Cell(7)), Some(ORE));
        assert_eq!(loadout.at(Place::Cell(5)), Some(MEDICINE));
        assert!(loadout.shift(PORT, STARBOARD));
        assert_eq!(loadout.at(PORT), None);
        assert_eq!(loadout.at(STARBOARD), Some(HEAVY_CANNON));
    }

    #[test]
    fn a_move_that_either_place_refuses_changes_nothing() {
        let before = stocked();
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
            ITEMS.map(|item| {
                places()
                    .filter(|&place| loadout.at(place) == Some(item))
                    .count()
            })
        };
        let mut loadout = stocked();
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
}
