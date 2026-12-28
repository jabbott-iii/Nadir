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

//! The game's tables: the stats of a ship, the kinds of ship, the guns and
//! the beams, the items the player's ship carries and what they change of
//! it, the pilot's skills, and what the ship starts with (roadmap M17.6,
//! ADR-0138).
//!
//! Each is a CSV file in `games/fleet/assets/data/`, beside a schema that
//! explains its columns. The cook checks each cell by the schema, and each
//! reference by the table it names, so an item of a gun that is not there
//! fails the cook, and not the game. This module reads the cooked tables
//! ([`DataFile`]), checks what only the game knows, such as that a ship's
//! sprite says where its weapons sit, and makes the resource [`Tables`] of
//! them, which the rest of the game reads.
//!
//! - **A ship's stats** are a component of the engine's, [`Stats`]. Its kind
//!   gives their bases, and on the player's ship the skills and the weapons
//!   change them, each with modifiers of a source of its own
//!   ([`Tables::stats`]). So the ship's own numbers say where they come
//!   from, which the refit screen shows (`refit.rs`). The systems read them
//!   by [`StatIds`].
//! - **A ship's shape** is its sprite's: the outline `hull`, and the points
//!   where its weapons sit and its flame burns, from the sidecar that
//!   `make_sprites.py` writes with the sprite.
//!
//! Under `dev`, the game takes a table, or the sprites' atlas, that the cook
//! wrote anew while it runs (`follow_tables`).

use std::sync::Arc;

#[cfg(feature = "dev")]
use nadir::log::{info, warn};
use nadir::prelude::*;
use nadir::scene::{DataFile, FromValue};
use nadir::stats::{Caps, Modifier, Op, SourceId, StatDefs, StatId};

use crate::art::{COOK, Sheet};
use crate::battle::{Kind, Mounting};
use crate::beam::Beam;
use crate::loadout::{Fitting, Item, Loadout, Place, Slot, Sort};
#[cfg(feature = "dev")]
use crate::refit::Refit;
use crate::shields::Shield;
use crate::weapons::{HULL_LAYER, Side, Turret};

/// The cooked tables.
const STATS: &str = "data/stats.kbj";
const HULLS: &str = "data/hulls.kbj";
const GUNS: &str = "data/guns.kbj";
const BEAMS: &str = "data/beams.kbj";
const ITEMS: &str = "data/items.kbj";
const MODIFIERS: &str = "data/modifiers.kbj";
const SKILLS: &str = "data/skills.kbj";
const LOADOUT: &str = "data/loadout.kbj";

/// What a ship's sprite names, beside a point for each slot
/// ([`Slot::point`]): its outline, where its flame burns, and where the gun
/// of its own sits, if it has one.
const OUTLINE: &str = "hull";
const ENGINE: &str = "engine";
const TURRET: &str = "turret";

nadir::scene::reflect_struct! {
    /// A row of `stats.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct StatRow {
        id: String,
        name: String,
        min: Option<f32>,
        max: Option<f32>,
    }
}

nadir::scene::reflect_struct! {
    /// A row of `hulls.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct HullRow {
        id: String,
        name: String,
        sprite: String,
        thrust: f32,
        turn_rate: f32,
        top_speed: f32,
        damping: f32,
        integrity: f32,
        shield: f32,
        shield_arc: f32,
        shield_radius: f32,
        shield_recharge: u32,
        gun: Option<String>,
        flame: Option<Color>,
        trail_ticks: u32,
        trail_width: f32,
    }
}

nadir::scene::reflect_struct! {
    /// A row of `guns.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct GunRow {
        id: String,
        reach: f32,
        turn_rate: f32,
        cooldown: u32,
        shot_speed: f32,
        damage: f32,
        sighted_only: bool,
    }
}

impl GunRow {
    /// Its turret, one of `side`'s, as it is when it may fire.
    fn turret(&self, side: Side) -> Turret {
        Turret {
            side,
            reach: self.reach,
            turn_rate: self.turn_rate,
            cooldown: self.cooldown,
            cooling: false,
            shot_speed: self.shot_speed,
            damage: self.damage,
            sighted_only: self.sighted_only,
        }
    }
}

nadir::scene::reflect_struct! {
    /// A row of `beams.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct BeamRow {
        id: String,
        reach: f32,
        damage: f32,
        most: u32,
        cooldown: u32,
    }
}

impl BeamRow {
    /// Its beam, from the point `from` of its ship, as it is when it may
    /// fire.
    fn beam(&self, from: Vec2) -> Beam {
        Beam {
            from,
            reach: self.reach,
            damage: self.damage,
            most: self.most,
            cooldown: self.cooldown,
            fired: 0,
            cooling: false,
            length: 0.0,
        }
    }
}

nadir::scene::reflect_struct! {
    /// A row of `items.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct ItemRow {
        id: String,
        name: String,
        sprite: String,
        gun: Option<String>,
        beam: Option<String>,
        tint: Option<Color>,
    }
}

nadir::scene::reflect_enum! {
    /// How a row of `modifiers.csv` changes its stat: an [`Op`].
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum OpCell {
        #[default]
        Flat,
        Percent,
        Multiply,
    }
}

impl From<OpCell> for Op {
    fn from(cell: OpCell) -> Self {
        match cell {
            OpCell::Flat => Self::Flat,
            OpCell::Percent => Self::Percent,
            OpCell::Multiply => Self::Multiply,
        }
    }
}

nadir::scene::reflect_struct! {
    /// A row of `modifiers.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct ModifierRow {
        item: String,
        stat: String,
        op: OpCell,
        value: f32,
    }
}

nadir::scene::reflect_struct! {
    /// A row of `skills.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct SkillRow {
        id: String,
        name: String,
        stat: String,
        percent: f32,
    }
}

nadir::scene::reflect_struct! {
    /// A row of `loadout.csv`.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct LoadoutRow {
        slot: Option<Slot>,
        cell: Option<u8>,
        item: String,
    }
}

/// The rows of every table, as the cook wrote them.
#[derive(Clone, Debug)]
struct Rows {
    stats: Vec<StatRow>,
    hulls: Vec<HullRow>,
    guns: Vec<GunRow>,
    beams: Vec<BeamRow>,
    items: Vec<ItemRow>,
    modifiers: Vec<ModifierRow>,
    skills: Vec<SkillRow>,
    loadout: Vec<LoadoutRow>,
}

impl Rows {
    /// Loads every table from the cooked assets, now.
    fn load(server: &mut AssetServer) -> Result<Self, String> {
        Ok(Self {
            stats: rows(server, STATS)?,
            hulls: rows(server, HULLS)?,
            guns: rows(server, GUNS)?,
            beams: rows(server, BEAMS)?,
            items: rows(server, ITEMS)?,
            modifiers: rows(server, MODIFIERS)?,
            skills: rows(server, SKILLS)?,
            loadout: rows(server, LOADOUT)?,
        })
    }
}

/// The rows of the cooked table at `path`.
fn rows<T: FromValue>(server: &mut AssetServer, path: &str) -> Result<Vec<T>, String> {
    let table = server
        .load_now::<DataFile>(path, &mut FinalizeCtx::new())
        .map_err(|error| format!("the table `{path}` cannot be loaded: {error}; {COOK}"))?;
    let table = server.get(table).ok_or("the table did not load")?;
    table.read().map_err(|error| format!("{error}; {COOK}"))
}

/// The row of `rows` whose id is `id`, which `table` must have: the cook
/// checked that it does, but these may be tables of another cook.
fn named<'a, T>(
    rows: &'a [T],
    id_of: impl Fn(&T) -> &str,
    table: &str,
    id: &str,
) -> Result<&'a T, String> {
    rows.iter()
        .find(|row| id_of(row) == id)
        .ok_or_else(|| format!("`{table}` has no `{id}`; {COOK}"))
}

/// The place of the point `name` on `sprite`, in pixels from its pivot, a
/// ship's middle. The point's angle is left out: a turret turns, and a beam
/// goes the way its ship faces.
fn point(sprite: &AtlasSprite, name: &str) -> Result<Vec2, String> {
    let point = sprite.point(name, 0);
    point
        .map(AtlasPoint::position)
        .ok_or_else(|| format!("the sprite `{}` has no point `{name}`", sprite.name()))
}

/// The stats that the game's systems read, by their ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StatIds {
    /// How a ship flies (`Flight`).
    pub(crate) thrust: StatId,
    pub(crate) turn_rate: StatId,
    pub(crate) top_speed: StatId,
    pub(crate) damping: StatId,
    /// What a ship's hull has whole (`Integrity`), and its shield full
    /// (`Shield`): more than 0.
    pub(crate) integrity: StatId,
    pub(crate) shield: StatId,
}

impl StatIds {
    /// Finds them in `defs`, the table of the game's stats.
    fn find(defs: &StatDefs) -> Result<Self, String> {
        let find = |id: &str| {
            let found = defs.find_stat(id);
            found.ok_or_else(|| format!("`{STATS}` has no `{id}`, which the game reads"))
        };
        let ids = Self {
            thrust: find("thrust")?,
            turn_rate: find("turn_rate")?,
            top_speed: find("top_speed")?,
            damping: find("damping")?,
            integrity: find("integrity")?,
            shield: find("shield")?,
        };
        for id in [ids.integrity, ids.shield] {
            if defs.caps(id).min() <= 0.0 {
                let name = defs.stat_name(id);
                return Err(format!(
                    "`{STATS}`: `{name}` needs a `min` above 0, as every ship has some"
                ));
            }
        }
        Ok(ids)
    }
}

/// A kind of ship, as its row of `hulls.csv` and its sprite give it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Class {
    /// What the refit screen calls it.
    pub(crate) name: String,
    /// Its sprite, in the hulls' layer.
    pub(crate) sprite: Sprite,
    /// Its outline, on its side's collision layer: shots and beams meet it,
    /// and it stops no ship.
    pub(crate) hull: Hull,
    /// Its shield, but for its points, which its stats give.
    pub(crate) shield: Shield,
    /// The gun of its own, if it has one. It cools for its cooldown first,
    /// so that the player has time to fly out of a raider's way.
    pub(crate) gun: Option<Mounting>,
    /// Where its engine's flame is, in its own pixels, and its color.
    pub(crate) flame: (Vec2, Color),
    /// Its trail: how many ticks long, and how wide at its flame, in
    /// pixels.
    pub(crate) trail: (u32, f32),
    /// Its stats, before anything changes them.
    bases: [(StatId, f32); 6],
}

impl Class {
    /// The kind of ship `kind`, of its row and its sprite on `sheet`.
    fn new(kind: Kind, rows: &Rows, sheet: &Sheet, ids: StatIds) -> Result<Self, String> {
        let row = named(&rows.hulls, |row| &row.id, HULLS, kind.id())?;
        let art = sheet.find(&row.sprite)?;
        let mut sprite = sheet.sprite(&row.sprite)?;
        sprite.layer = HULL_LAYER;
        let outline = Hull::from_atlas(art, OUTLINE, 0)
            .ok_or_else(|| format!("the sprite `{}` has no shape `{OUTLINE}`", row.sprite))?;
        let hull = Hull::new(outline.parts().iter().map(|&Collider(mut part)| {
            part.layer = kind.side().layer();
            part.mask = LayerMask::NONE;
            Collider(part)
        }));
        let gun = match &row.gun {
            Some(gun) => {
                let gun = named(&rows.guns, |row| &row.id, GUNS, gun)?;
                Some(Mounting {
                    at: point(art, TURRET)?,
                    turret: gun.turret(kind.side()),
                    tint: Color::WHITE,
                    wait: u64::from(gun.cooldown),
                })
            }
            None => None,
        };
        Ok(Self {
            name: row.name.clone(),
            sprite,
            hull,
            shield: Shield {
                points: 0.0,
                arc: row.shield_arc,
                radius: row.shield_radius,
                recharge: row.shield_recharge,
                flash: 0,
            },
            gun,
            flame: (point(art, ENGINE)?, row.flame.unwrap_or(Color::WHITE)),
            trail: (row.trail_ticks, row.trail_width),
            bases: [
                (ids.thrust, row.thrust),
                (ids.turn_rate, row.turn_rate),
                (ids.top_speed, row.top_speed),
                (ids.damping, row.damping),
                (ids.integrity, row.integrity),
                (ids.shield, row.shield),
            ],
        })
    }
}

/// A change of a stat: a modifier, but for what gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Change {
    pub(crate) stat: StatId,
    pub(crate) op: Op,
    pub(crate) value: f32,
}

impl Change {
    /// It as a modifier that `source` gives.
    fn from(self, source: SourceId) -> Modifier {
        Modifier::new(self.stat, self.op, self.value, source)
    }
}

/// Something the ship carries, as its row of `items.csv` gives it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ItemDef {
    id: String,
    /// What the refit screen calls it.
    pub(crate) name: String,
    /// Its icon, 16 × 16.
    pub(crate) icon: Sprite,
    /// The color its turret is tinted, on the ship: its icon's.
    pub(crate) tint: Color,
    /// What it does in a slot.
    pub(crate) fitting: Fitting,
    /// What it changes of the ship's stats while it is in a slot.
    pub(crate) changes: Vec<Change>,
}

/// A skill of the pilot's, as its row of `skills.csv` gives it.
#[derive(Clone, Debug, PartialEq)]
struct Skill {
    #[cfg(feature = "dev")]
    id: String,
    name: String,
    change: Change,
}

/// Where the skills' numbers start among the modifiers' sources, past the
/// slots'.
const SKILL_SOURCES: u64 = 16;
const _: () = assert!((Slot::ALL.len() as u64) <= SKILL_SOURCES);

/// The number of the weapon in `slot`, as what a modifier comes from.
///
/// A save keeps a modifier's number, so it must mean the same after a load:
/// add a slot after the last one, and a skill after the last row.
fn slot_source(slot: Slot) -> SourceId {
    SourceId(slot as u64)
}

/// The number of the skill of row `row`: see [`slot_source`].
fn skill_source(row: usize) -> SourceId {
    SourceId(SKILL_SOURCES + row as u64)
}

/// The game's tables, read and checked: a resource.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tables {
    /// The stats that the game's systems read.
    pub(crate) ids: StatIds,
    /// What the refit screen calls each stat, in the order of their ids.
    names: Vec<String>,
    ship: Class,
    raider: Class,
    /// Where the weapon of each slot sits on the player's ship, in the
    /// ship's own pixels, in the order of [`Slot::ALL`].
    mounts: [Vec2; Slot::ALL.len()],
    items: Vec<ItemDef>,
    skills: Vec<Skill>,
    /// What the player's ship starts with.
    pub(crate) starting: Loadout,
}

impl Tables {
    /// Loads the tables from the cooked assets, now, and finds what they
    /// name on `sheet`. Returns with them the table of the game's stats, for
    /// [`App::add_stats`].
    ///
    /// # Errors
    ///
    /// If a table is not there, does not fit the game, or names what its
    /// sprite or another table lacks: the error names it.
    pub(crate) fn load(
        server: &mut AssetServer,
        sheet: &Sheet,
    ) -> Result<(Self, StatDefs), String> {
        Self::new(&Rows::load(server)?, sheet)
    }

    /// The tables of `rows`, whose sprites are on `sheet`.
    fn new(rows: &Rows, sheet: &Sheet) -> Result<(Self, StatDefs), String> {
        let mut defs = StatDefs::new();
        for row in &rows.stats {
            let (min, max) = (row.min.unwrap_or(f32::MIN), row.max.unwrap_or(f32::MAX));
            if min > max {
                return Err(format!(
                    "`{STATS}`: the `min` of `{}` is more than its `max`",
                    row.id
                ));
            }
            defs.stat(&row.id, Caps::between(min, max));
        }
        let ids = StatIds::find(&defs)?;
        let ship = Class::new(Kind::Ship, rows, sheet, ids)?;
        let raider = Class::new(Kind::Raider, rows, sheet, ids)?;

        let art = sheet.find(&named(&rows.hulls, |row| &row.id, HULLS, Kind::Ship.id())?.sprite)?;
        let mut mounts = [Vec2::ZERO; Slot::ALL.len()];
        for (mount, slot) in mounts.iter_mut().zip(Slot::ALL) {
            *mount = point(art, slot.point())?;
        }

        let stat = |id: &str| {
            let found = defs.find_stat(id);
            found.ok_or_else(|| format!("`{STATS}` has no `{id}`; {COOK}"))
        };
        let mut items = Vec::with_capacity(rows.items.len());
        for row in &rows.items {
            let fitting = match (&row.gun, &row.beam) {
                (Some(gun), None) => {
                    let gun = named(&rows.guns, |row| &row.id, GUNS, gun)?;
                    Fitting::Gun(gun.turret(Side::Player))
                }
                (None, Some(beam)) => {
                    let beam = named(&rows.beams, |row| &row.id, BEAMS, beam)?;
                    Fitting::Beam(beam.beam(mounts[Slot::Nose as usize]))
                }
                (None, None) => Fitting::Goods,
                (Some(_), Some(_)) => {
                    return Err(format!(
                        "`{ITEMS}`: `{}` has both a `gun` and a `beam`: it can be one",
                        row.id
                    ));
                }
            };
            items.push(ItemDef {
                id: row.id.clone(),
                name: row.name.clone(),
                icon: sheet.sprite(&row.sprite)?,
                tint: row.tint.unwrap_or(Color::WHITE),
                fitting,
                changes: Vec::new(),
            });
        }
        for row in &rows.modifiers {
            let change = Change {
                stat: stat(&row.stat)?,
                op: row.op.into(),
                value: row.value,
            };
            let item = items.iter_mut().find(|item| item.id == row.item);
            let item = item.ok_or_else(|| format!("`{ITEMS}` has no `{}`; {COOK}", row.item))?;
            if item.fitting == Fitting::Goods {
                return Err(format!(
                    "`{MODIFIERS}`: `{}` changes nothing, as no slot takes it",
                    row.item
                ));
            }
            item.changes.push(change);
        }
        let mut skills = Vec::with_capacity(rows.skills.len());
        for row in &rows.skills {
            skills.push(Skill {
                #[cfg(feature = "dev")]
                id: row.id.clone(),
                name: row.name.clone(),
                change: Change {
                    stat: stat(&row.stat)?,
                    op: Op::Percent,
                    value: row.percent,
                },
            });
        }
        let mut tables = Self {
            ids,
            names: rows.stats.iter().map(|row| row.name.clone()).collect(),
            ship,
            raider,
            mounts,
            items,
            skills,
            starting: Loadout::EMPTY,
        };
        for row in &rows.loadout {
            let id = &row.item;
            let place = match (row.slot, row.cell) {
                (Some(slot), None) => Place::Slot(slot),
                (None, Some(cell)) => Place::Cell(cell),
                (None, None) | (Some(_), Some(_)) => {
                    return Err(format!(
                        "`{LOADOUT}`: `{id}` needs a `slot` or a `cell`, one of the two"
                    ));
                }
            };
            let item = tables.find(id);
            let item = item.ok_or_else(|| format!("`{ITEMS}` has no `{id}`; {COOK}"))?;
            if !tables.starting.stow(place, item) {
                return Err(format!(
                    "`{LOADOUT}`: `{id}` cannot go in {place:?}, which is taken or does not take it"
                ));
            }
        }
        Ok((tables, defs))
    }

    /// The kind of ship `kind`.
    pub(crate) fn class(&self, kind: Kind) -> &Class {
        match kind {
            Kind::Ship => &self.ship,
            Kind::Raider => &self.raider,
        }
    }

    /// Where the weapon in `slot` sits on the player's ship, in the ship's
    /// own pixels: from its middle, its nose to +X.
    pub(crate) fn mount(&self, slot: Slot) -> Vec2 {
        self.mounts[slot as usize]
    }

    /// What `item`, one of this table's, is.
    pub(crate) fn item(&self, item: Item) -> &ItemDef {
        &self.items[usize::from(item.row)]
    }

    /// Every item, in the table's order.
    pub(crate) fn items(&self) -> &[ItemDef] {
        &self.items
    }

    /// The item whose id is `id`, if there is one.
    pub(crate) fn find(&self, id: &str) -> Option<Item> {
        let row = self.items.iter().position(|item| item.id == id)?;
        Some(Item {
            row: u16::try_from(row).ok()?,
            sort: match self.items[row].fitting {
                Fitting::Gun(_) => Sort::Gun,
                Fitting::Beam(_) => Sort::Beam,
                Fitting::Goods => Sort::Goods,
            },
        })
    }

    /// What the refit screen calls `stat`.
    pub(crate) fn stat_name(&self, stat: StatId) -> &str {
        &self.names[stat.index()]
    }

    /// What the player's ship, which carries `loadout`, has from `source`:
    /// a skill, or the weapon of a slot, as the refit screen calls it.
    /// `None` for a number that is neither's.
    pub(crate) fn source_name(&self, source: SourceId, loadout: &Loadout) -> Option<String> {
        for (row, skill) in self.skills.iter().enumerate() {
            if skill_source(row) == source {
                return Some(skill.name.clone());
            }
        }
        let mut slots = Slot::ALL.into_iter().zip(loadout.slots());
        let (slot, item) = slots.find(|&(slot, _)| slot_source(slot) == source)?;
        let item = self.item(item?);
        Some(format!("{}, {}", item.name, slot.name().to_lowercase()))
    }

    /// The stats of a new ship of `kind`, of the game's table of them,
    /// `defs`: its kind's own, and on the player's, which carries `loadout`,
    /// what each skill of the pilot's and each weapon in a slot changes.
    pub(crate) fn stats(&self, kind: Kind, loadout: &Loadout, defs: &Arc<StatDefs>) -> Stats {
        let mut stats = Stats::new(defs);
        for (stat, base) in self.class(kind).bases {
            stats.0.set_base(stat, base);
        }
        if kind == Kind::Ship {
            for (row, skill) in self.skills.iter().enumerate() {
                stats.0.add(skill.change.from(skill_source(row)));
            }
            for (slot, item) in Slot::ALL.into_iter().zip(loadout.slots()) {
                self.refit(&mut stats, slot, item);
            }
        }
        stats
    }

    /// Changes the `stats` of the player's ship by what `item` changes in
    /// `slot`, in place of what the item there before did.
    pub(crate) fn refit(&self, stats: &mut Stats, slot: Slot, item: Option<Item>) {
        let source = slot_source(slot);
        stats.0.remove_source(source);
        for change in item.map_or(&[][..], |item| &self.item(item).changes) {
            stats.0.add(change.from(source));
        }
    }

    /// Whether each [`Item`] of `other` is the same one here, by its row,
    /// its id and its sort, and each skill, by its row and its id: a ship
    /// and its hold go by them.
    #[cfg(feature = "dev")]
    fn keeps_the_rows_of(&self, other: &Self) -> bool {
        let mut items = other.items.iter();
        let mut skills = other.skills.iter().enumerate();
        items.all(|item| self.find(&item.id) == other.find(&item.id))
            && skills.all(|(row, skill)| self.skills.get(row).is_some_and(|it| it.id == skill.id))
    }
}

/// Under `dev`, makes the tables again of the files as the cook wrote them
/// last, once a table or the atlas was read again: the ships that come next
/// are of them, and so are the weapons fitted next and what the refit screen
/// says. A ship already there keeps its numbers, its outline and its sprite.
///
/// The stats, and the items and the skills there are, must stay those that
/// the game started with, as its ships and its hold go by their rows.
/// Tables that change them, or that do not fit together, as when the cook
/// has written one of two so far, or an item's icon is not drawn yet, are
/// left, with a warning, until the next change. The sprites that the game
/// draws of its own (`Art`) do not follow the atlas.
#[cfg(feature = "dev")]
pub(crate) fn follow_tables(world: &World, _frame: &Frame) {
    let mut server = world.resource_mut::<AssetServer>();
    let mut sheet = world.resource_mut::<Sheet>();
    // By the time a game's systems run, the engine has taken the list of the
    // atlases that were read again, so the atlas itself says if it changed.
    let read_again = server.drain_swapped::<DataFile>().count() > 0;
    if !read_again && !sheet.is_stale(&server) {
        return;
    }
    let made = Sheet::load(&mut server).and_then(|now| {
        *sheet = now;
        Tables::load(&mut server, &sheet)
    });
    let mut tables = world.resource_mut::<Tables>();
    match made {
        Ok((new, defs))
            if defs == **world.resource::<Arc<StatDefs>>() && new.keeps_the_rows_of(&tables) =>
        {
            world.resource_mut::<Refit>().rewrite(&new);
            *tables = new;
            info!("the game's tables are now as the cook wrote them last");
        }
        Ok(_) => warn!(
            "the game's tables stay as they were: the stats, an item's id, place or kind, or a \
             skill's id or place changed, which takes effect when the game starts again"
        ),
        Err(error) => warn!("the game's tables stay as they were: {error}"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;
    #[cfg(feature = "dev")]
    use std::time::Duration;

    use nadir::scene::{Reflect, ReflectContext};

    use super::*;
    use crate::battle::Opening;
    use crate::loadout::CELLS;
    use crate::tests::battle;
    #[cfg(feature = "dev")]
    use crate::tests::battle_from;
    use crate::weapons::SHOT_TICKS;

    const PORT: Place = Place::Slot(Slot::PortWing);
    const STARBOARD: Place = Place::Slot(Slot::StarboardWing);
    const NOSE: Place = Place::Slot(Slot::Nose);

    /// The cooked rows of every table, and the sheet with their sprites.
    fn cooked() -> (Rows, Sheet) {
        let app = battle(Opening::Quiet);
        let mut server = app.world().resource_mut::<AssetServer>();
        let rows = Rows::load(&mut server).expect("the cooked tables");
        (rows, Sheet::load(&mut server).expect("the cooked sprites"))
    }

    /// The tables of `rows`, with the table of their stats.
    fn made(rows: &Rows, sheet: &Sheet) -> (Tables, Arc<StatDefs>) {
        let (tables, defs) = Tables::new(rows, sheet).expect("the game's tables");
        (tables, Arc::new(defs))
    }

    /// Makes the item `item` of `app`'s tables change the stat `stat` too.
    pub(crate) fn add_change(app: &mut App, item: &str, stat: &str, op: Op, value: f32) {
        let stat = app.world().resource::<Arc<StatDefs>>().find_stat(stat);
        let stat = stat.expect("a stat");
        let mut tables = app.world_mut().resource_mut::<Tables>();
        let item = tables.find(item).expect("an item");
        let changes = &mut tables.items[usize::from(item.row)].changes;
        changes.push(Change { stat, op, value });
    }

    /// The values of `stats`, in the order of the table of stats.
    fn values(stats: &Stats) -> Vec<f32> {
        let of = stats.0.defs().stats();
        of.map(|stat| stats.value(stat)).collect()
    }

    /// Adds to `found` the path that the cook gives each table below
    /// `folder`, whose own is `path`.
    fn tables_below(folder: &Path, path: &str, found: &mut BTreeSet<String>) {
        for entry in fs::read_dir(folder).expect("a folder of the game's data") {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("a plain name");
            if entry.path().is_dir() {
                tables_below(&entry.path(), &format!("{path}/{name}"), found);
            } else if let Some(name) = name.strip_suffix(".csv") {
                found.insert(format!("{path}/{name}.kbj"));
            }
        }
    }

    #[test]
    fn the_game_loads_every_table_there_is() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/data");
        let mut there = BTreeSet::new();
        tables_below(&folder, "data", &mut there);
        assert!(there.contains(GUNS), "{there:?}");

        // Set up as it runs, the game has loaded each: none is new to it.
        let app = battle(Opening::Quiet);
        let mut server = app.world().resource_mut::<AssetServer>();
        let count = |server: &AssetServer| server.assets::<DataFile>().expect("tables").len();
        let loaded = count(&server);
        for table in &there {
            let table = server.load_now::<DataFile>(table, &mut FinalizeCtx::new());
            table.expect("a cooked table");
        }
        assert_eq!((loaded, count(&server)), (there.len(), there.len()));
    }

    /// The fields of `T`, a row of the table at `path`, and the columns that
    /// a row of the table has a value in.
    fn fields_and_columns<T: Default + Reflect>(
        server: &mut AssetServer,
        path: &str,
    ) -> (BTreeSet<String>, BTreeSet<String>) {
        let fields = T::default().fields().iter();
        let table = server.load_now::<DataFile>(path, &mut FinalizeCtx::new());
        let table = server.get(table.expect("cooked")).expect("loaded");
        let rows = table.value().as_array().expect("a list of rows");
        let cells = rows.iter().flat_map(|row| row.as_object().expect("a row"));
        (
            fields.map(|field| field.name.to_string()).collect(),
            cells.map(|(column, _)| column.clone()).collect(),
        )
    }

    #[test]
    fn each_column_of_a_table_is_a_field_of_its_rows_and_each_field_a_column() {
        // A field that no column fills would keep its default, 0, unseen.
        let app = battle(Opening::Quiet);
        let server = &mut *app.world().resource_mut::<AssetServer>();
        for (path, (fields, columns)) in [
            (STATS, fields_and_columns::<StatRow>(server, STATS)),
            (HULLS, fields_and_columns::<HullRow>(server, HULLS)),
            (GUNS, fields_and_columns::<GunRow>(server, GUNS)),
            (BEAMS, fields_and_columns::<BeamRow>(server, BEAMS)),
            (ITEMS, fields_and_columns::<ItemRow>(server, ITEMS)),
            (
                MODIFIERS,
                fields_and_columns::<ModifierRow>(server, MODIFIERS),
            ),
            (SKILLS, fields_and_columns::<SkillRow>(server, SKILLS)),
            (LOADOUT, fields_and_columns::<LoadoutRow>(server, LOADOUT)),
        ] {
            assert_eq!(fields, columns, "{path}");
        }
    }

    #[test]
    fn each_kind_of_op_a_schema_has_is_the_engines() {
        let read = |op: &str| {
            let op = OpCell::from_value(
                &nadir::scene::Value::String(op.to_string()),
                &mut ReflectContext::new("the test"),
            );
            op.map(Op::from).map_err(|error| error.kind)
        };
        assert_eq!(read("Flat"), Ok(Op::Flat));
        assert_eq!(read("Percent"), Ok(Op::Percent));
        assert_eq!(read("Multiply"), Ok(Op::Multiply));
        assert!(read("Group").is_err());
    }

    #[test]
    fn the_ship_starts_with_its_guns_its_beam_the_spares_and_some_goods() {
        let (rows, sheet) = cooked();
        let (tables, _) = made(&rows, &sheet);
        let id = |place| Some(tables.item(tables.starting.at(place)?).id.as_str());
        assert_eq!(
            [PORT, STARBOARD, NOSE].map(id),
            [Some("autocannon"), Some("autocannon"), Some("lance")]
        );
        let held: Vec<(u8, &str)> = (0..CELLS)
            .filter_map(|cell| Some((cell, id(Place::Cell(cell))?)))
            .collect();
        assert_eq!(
            held,
            [
                (0, "heavy_cannon"),
                (1, "repeater"),
                (2, "cutter"),
                (5, "ore"),
                (6, "ore"),
                (7, "medicine"),
                (8, "parts"),
            ]
        );
    }

    #[test]
    fn a_gun_and_a_beam_have_each_number_of_their_rows() {
        let gun = GunRow {
            id: "gun".to_string(),
            reach: 1.0,
            turn_rate: 2.0,
            cooldown: 3,
            shot_speed: 4.0,
            damage: 5.0,
            sighted_only: true,
        };
        assert_eq!(
            gun.turret(Side::Raiders),
            Turret {
                side: Side::Raiders,
                reach: 1.0,
                turn_rate: 2.0,
                cooldown: 3,
                cooling: false,
                shot_speed: 4.0,
                damage: 5.0,
                sighted_only: true,
            }
        );
        let beam = BeamRow {
            id: "beam".to_string(),
            reach: 1.0,
            damage: 2.0,
            most: 3,
            cooldown: 4,
        };
        assert_eq!(
            beam.beam(Vec2::new(5.0, 6.0)),
            Beam {
                from: Vec2::new(5.0, 6.0),
                reach: 1.0,
                damage: 2.0,
                most: 3,
                cooldown: 4,
                fired: 0,
                cooling: false,
                length: 0.0,
            }
        );
    }

    #[test]
    fn each_guns_shots_fly_as_far_as_it_reaches() {
        let (rows, _) = cooked();
        assert_eq!(rows.guns.len(), 4);
        for gun in &rows.guns {
            let range = gun.shot_speed * SHOT_TICKS as f32 / 60.0;
            assert!(range >= gun.reach, "{}: {range}", gun.id);
        }
    }

    #[test]
    fn a_ships_weapons_and_its_flame_sit_at_its_sprites_points() {
        let (rows, sheet) = cooked();
        let (tables, _) = made(&rows, &sheet);
        assert_eq!(
            Slot::ALL.map(|slot| tables.mount(slot)),
            [
                Vec2::new(-3.0, -7.0),
                Vec2::new(-3.0, 7.0),
                Vec2::new(15.0, 0.0)
            ]
        );
        let (ship, raider) = (tables.class(Kind::Ship), tables.class(Kind::Raider));
        let blue = Color::rgb(110, 200, 255);
        assert_eq!(ship.flame, (Vec2::new(-14.0, 0.0), blue));
        let orange = Color::rgb(255, 120, 60);
        assert_eq!(raider.flame, (Vec2::new(-11.0, 0.0), orange));
        assert_eq!(ship.gun, None);
        let gun = raider.gun.expect("the raider's own gun");
        assert_eq!((gun.at, gun.wait), (Vec2::new(-3.0, 0.0), 90));
        // A beam starts at the nose's point.
        let lance = tables.item(tables.find("lance").expect("a lance")).fitting;
        assert!(matches!(lance, Fitting::Beam(beam) if beam.from == Vec2::new(15.0, 0.0)));
        // White, for one whose table gives it no color.
        let mut plain = rows.clone();
        plain.hulls[0].flame = None;
        let (tables, _) = made(&plain, &sheet);
        assert_eq!(tables.class(Kind::Ship).flame.1, Color::WHITE);
    }

    #[test]
    fn a_gun_is_tinted_as_its_row_says_and_white_if_it_says_nothing() {
        let (rows, sheet) = cooked();
        let (tables, _) = made(&rows, &sheet);
        let tint = |id| tables.item(tables.find(id).expect("an item")).tint;
        assert_eq!(tint("heavy_cannon"), Color::rgb(255, 184, 104));
        assert_eq!(tint("repeater"), Color::rgb(132, 196, 255));
        assert_eq!(tint("autocannon"), Color::WHITE);
    }

    #[test]
    fn a_ships_outline_is_its_sprites_shape_on_its_sides_layer() {
        let (rows, sheet) = cooked();
        let (tables, _) = made(&rows, &sheet);
        // The layers of `LAYERS`: the player's, then the raiders'.
        for (kind, layer, nose) in [
            (Kind::Ship, LayerMask::bit(0), Vec2::new(15.0, 0.0)),
            (Kind::Raider, LayerMask::bit(1), Vec2::new(10.0, 0.0)),
        ] {
            let parts = tables.class(kind).hull.parts();
            assert_eq!(parts.len(), 3, "{kind:?}");
            let sprite = sheet.find(&format!("sprites/{}", kind.id()));
            let outline = Hull::from_atlas(sprite.expect("a sprite"), "hull", 0);
            let outline = outline.expect("its outline");
            for (Collider(part), Collider(drawn)) in parts.iter().zip(outline.parts()) {
                assert_eq!(part.shape, drawn.shape, "{kind:?}");
                assert_eq!(part.layer, layer, "{kind:?}");
                assert_eq!(part.mask, LayerMask::NONE, "{kind:?}: it stops nothing");
            }
            let shape = format!("{:?}", parts[0]);
            assert!(shape.contains(&format!("{nose:?}")), "{kind:?}: {shape}");
        }
    }

    #[test]
    fn a_ships_stats_are_its_kinds_own_changed_by_the_skills_and_the_weapons() {
        let (rows, sheet) = cooked();
        let (tables, defs) = made(&rows, &sheet);
        let of = |kind, loadout: &Loadout| values(&tables.stats(kind, loadout, &defs));
        let ship = [260.0, 3.2, 170.0, 0.6, 100.0, 40.0];
        assert_eq!(of(Kind::Ship, &tables.starting), ship);
        assert_eq!(
            of(Kind::Ship, &Loadout::EMPTY),
            ship,
            "its guns change none"
        );
        let raider = [200.0, 2.4, 130.0, 0.6, 24.0, 12.0];
        assert_eq!(of(Kind::Raider, &tables.starting), raider);

        let mut loadout = tables.starting;
        assert!(loadout.shift(Place::Cell(0), PORT) && loadout.shift(Place::Cell(2), NOSE));
        assert_eq!(
            of(Kind::Ship, &loadout),
            [260.0, 2.72, 170.0, 0.6, 100.0, 30.0]
        );
        assert_eq!(of(Kind::Raider, &loadout), raider, "the player's weapons");
        // Two of one gun, one on each wing, count twice.
        let heavy = tables.find("heavy_cannon").expect("a heavy cannon");
        let mut two = Loadout::EMPTY;
        assert!(two.stow(PORT, heavy) && two.stow(STARBOARD, heavy));
        let turn = tables
            .stats(Kind::Ship, &two, &defs)
            .value(tables.ids.turn_rate);
        assert!((turn - 3.2 * 0.7).abs() < 1e-6, "{turn}");
    }

    #[test]
    fn the_changes_of_a_weapon_all_apply_and_come_off_with_it() {
        let (mut rows, sheet) = cooked();
        for (op, value) in [(OpCell::Flat, 100.0), (OpCell::Multiply, 0.5)] {
            rows.modifiers.push(ModifierRow {
                item: "heavy_cannon".to_string(),
                stat: "top_speed".to_string(),
                op,
                value,
            });
        }
        let (tables, defs) = made(&rows, &sheet);
        let heavy = tables.find("heavy_cannon");
        let mut stats = tables.stats(Kind::Ship, &tables.starting, &defs);
        let before = stats.clone();
        tables.refit(&mut stats, Slot::PortWing, heavy);
        assert_eq!(values(&stats), [260.0, 2.72, 135.0, 0.6, 100.0, 40.0]);
        // Fitted again, in its own place, it counts once.
        tables.refit(&mut stats, Slot::PortWing, heavy);
        assert_eq!(values(&stats)[2], 135.0);
        // Another slot's weapon is no part of it.
        tables.refit(&mut stats, Slot::StarboardWing, None);
        assert_eq!(values(&stats)[2], 135.0);
        tables.refit(&mut stats, Slot::PortWing, None);
        assert_eq!(values(&stats), values(&before));
    }

    #[test]
    fn a_stat_may_be_held_at_one_number() {
        let (mut rows, sheet) = cooked();
        (rows.stats[3].min, rows.stats[3].max) = (Some(0.25), Some(0.25));
        let (tables, defs) = made(&rows, &sheet);
        let stats = tables.stats(Kind::Raider, &Loadout::EMPTY, &defs);
        assert_eq!(stats.value(tables.ids.damping), 0.25);
    }

    #[test]
    fn what_changes_a_stat_has_a_name_and_a_number_that_stays() {
        let (rows, sheet) = cooked();
        let (tables, _) = made(&rows, &sheet);
        // A save would keep these numbers.
        assert_eq!(Slot::ALL.map(|slot| slot_source(slot).0), [0, 1, 2]);
        assert_eq!([0, 1, 2].map(|row| skill_source(row).0), [16, 17, 18]);
        let name = |source| tables.source_name(SourceId(source), &tables.starting);
        assert_eq!(name(0).as_deref(), Some("Autocannon, port wing"));
        assert_eq!(name(1).as_deref(), Some("Autocannon, starboard wing"));
        assert_eq!(name(2).as_deref(), Some("Lance, nose"));
        assert_eq!(name(16).as_deref(), Some("Burn control"));
        assert_eq!(name(17).as_deref(), Some("Damage control"));
        assert_eq!(name(18).as_deref(), Some("Shield tuning"));
        assert_eq!(name(3), None);
        assert_eq!(name(19), None);
        assert_eq!(tables.source_name(SourceId(0), &Loadout::EMPTY), None);
    }

    #[test]
    fn tables_the_game_cannot_play_by_are_refused_by_name() {
        /// What is changed in the cooked rows, and what is said of it.
        type Case = (fn(&mut Rows), &'static str);
        let cases: [Case; 24] = [
            (
                |rows| rows.stats[3].min = Some(2.0),
                "`data/stats.kbj`: the `min` of `damping` is more than its `max`",
            ),
            (
                |rows| rows.stats[0].id = "push".to_string(),
                "`data/stats.kbj` has no `thrust`, which the game reads",
            ),
            (
                |rows| rows.stats[4].min = Some(0.0),
                "`data/stats.kbj`: `integrity` needs a `min` above 0, as every ship has some",
            ),
            (
                |rows| rows.stats[5].min = None,
                "`data/stats.kbj`: `shield` needs a `min` above 0, as every ship has some",
            ),
            (
                |rows| rows.hulls[1].id = "pirate".to_string(),
                "`data/hulls.kbj` has no `raider`; {COOK}",
            ),
            (
                |rows| rows.hulls[0].sprite = "sprites/yacht".to_string(),
                "`atlas/sprites.kbj` has no sprite `sprites/yacht`; {COOK}",
            ),
            (
                |rows| rows.hulls[0].sprite = "sprites/turret".to_string(),
                "the sprite `sprites/turret` has no shape `hull`",
            ),
            (
                |rows| rows.hulls[0].sprite = "sprites/raider".to_string(),
                "the sprite `sprites/raider` has no point `port_wing`",
            ),
            (
                |rows| rows.hulls[1].sprite = "sprites/ship".to_string(),
                "the sprite `sprites/ship` has no point `turret`",
            ),
            (
                |rows| rows.hulls[1].gun = Some("railgun".to_string()),
                "`data/guns.kbj` has no `railgun`; {COOK}",
            ),
            (
                |rows| rows.items[0].gun = Some("railgun".to_string()),
                "`data/guns.kbj` has no `railgun`; {COOK}",
            ),
            (
                |rows| rows.items[3].beam = Some("maser".to_string()),
                "`data/beams.kbj` has no `maser`; {COOK}",
            ),
            (
                |rows| rows.items[3].gun = Some("repeater".to_string()),
                "`data/items.kbj`: `lance` has both a `gun` and a `beam`: it can be one",
            ),
            (
                |rows| rows.items[5].sprite = "sprites/gold".to_string(),
                "`atlas/sprites.kbj` has no sprite `sprites/gold`; {COOK}",
            ),
            (
                |rows| rows.modifiers[0].stat = "luck".to_string(),
                "`data/stats.kbj` has no `luck`; {COOK}",
            ),
            (
                |rows| rows.modifiers[0].item = "railgun".to_string(),
                "`data/items.kbj` has no `railgun`; {COOK}",
            ),
            (
                |rows| rows.modifiers[0].item = "ore".to_string(),
                "`data/modifiers.kbj`: `ore` changes nothing, as no slot takes it",
            ),
            (
                |rows| rows.skills[2].stat = "luck".to_string(),
                "`data/stats.kbj` has no `luck`; {COOK}",
            ),
            (
                |rows| rows.loadout[0].slot = None,
                "`data/loadout.kbj`: `autocannon` needs a `slot` or a `cell`, one of the two",
            ),
            (
                |rows| rows.loadout[2].cell = Some(3),
                "`data/loadout.kbj`: `lance` needs a `slot` or a `cell`, one of the two",
            ),
            (
                |rows| rows.loadout[3].item = "railgun".to_string(),
                "`data/items.kbj` has no `railgun`; {COOK}",
            ),
            (
                |rows| rows.loadout[2].slot = Some(Slot::PortWing),
                "`data/loadout.kbj`: `lance` cannot go in Slot(PortWing), which is taken or does \
                 not take it",
            ),
            (
                |rows| rows.loadout[4].cell = Some(0),
                "`data/loadout.kbj`: `repeater` cannot go in Cell(0), which is taken or does not \
                 take it",
            ),
            (
                |rows| rows.loadout[4].cell = Some(20),
                "`data/loadout.kbj`: `repeater` cannot go in Cell(20), which is taken or does not \
                 take it",
            ),
        ];
        let (rows, sheet) = cooked();
        for (change, says) in cases {
            let mut changed = rows.clone();
            change(&mut changed);
            let refused = Tables::new(&changed, &sheet).map(|_| ());
            assert_eq!(refused, Err(says.replace("{COOK}", COOK)));
        }
    }

    #[test]
    fn a_table_that_is_not_there_or_is_no_table_is_told_with_its_name() {
        let app = battle(Opening::Quiet);
        let mut server = app.world().resource_mut::<AssetServer>();
        let missing = rows::<GunRow>(&mut server, "data/lasers.kbj");
        let missing = missing.expect_err("no such table");
        assert!(
            missing.starts_with("the table `data/lasers.kbj` cannot be loaded: ")
                && missing.ends_with(COOK),
            "{missing}"
        );
        // Cooked data, but not a list of rows.
        let wrong = rows::<StatRow>(&mut server, "data/ui/fleet.kbj");
        let wrong = wrong.expect_err("the UI's style");
        assert_eq!(
            wrong,
            format!("data/ui/fleet.kbj: expected an array, found an object; {COOK}")
        );
    }

    /// Has the asset server read a table again, as if its file changed, and
    /// runs a frame.
    #[cfg(feature = "dev")]
    pub(crate) fn read_again(app: &mut App) {
        let mut server = app.world().resource_mut::<AssetServer>();
        assert_eq!(server.reload(GUNS), 1);
        server.finish_all_loads(&mut FinalizeCtx::new());
        drop(server);
        app.update(Duration::ZERO, &[]);
    }

    /// Has `app`'s tables call the stat `stat` `name`.
    #[cfg(feature = "dev")]
    pub(crate) fn rename_stat(app: &mut App, stat: &str, name: &str) {
        let stat = app.world().resource::<Arc<StatDefs>>().find_stat(stat);
        let row = stat.expect("a stat").index();
        app.world_mut().resource_mut::<Tables>().names[row] = name.to_string();
    }

    #[cfg(feature = "dev")]
    #[test]
    fn under_dev_a_table_read_again_is_taken_unless_a_stat_an_item_or_a_skill_changed() {
        // The game's tables are changed, instead of the files, so that the
        // files, read again, differ from what the game has.
        let mut app = battle(Opening::Quiet);
        let cooked = app.world().resource::<Tables>().clone();
        let mut other = cooked.clone();
        other.items[1].name = "Railgun".to_string();
        *app.world_mut().resource_mut::<Tables>() = other.clone();
        app.update(Duration::ZERO, &[]);
        assert!(
            *app.world().resource::<Tables>() == other,
            "nothing changed"
        );
        read_again(&mut app);
        assert!(*app.world().resource::<Tables>() == cooked, "taken");

        // An item, or a skill, that is none of the files', is in another
        // place there, or is a gun here and a beam there: they are left.
        let lance = usize::from(cooked.find("lance").expect("a lance").row);
        let changes: [fn(&mut Tables, usize); 5] = [
            |tables, _| tables.items[1].id = "railgun".to_string(),
            |tables, _| tables.items.swap(0, 1),
            |tables, lance| tables.items[lance].fitting = tables.items[0].fitting,
            |tables, _| tables.skills.swap(0, 1),
            |tables, _| tables.skills.push(tables.skills[0].clone()),
        ];
        for (number, change) in changes.into_iter().enumerate() {
            let mut other = cooked.clone();
            change(&mut other, lance);
            *app.world_mut().resource_mut::<Tables>() = other.clone();
            read_again(&mut app);
            assert!(*app.world().resource::<Tables>() == other, "{number}: left");
        }

        // One more of each at the end is no trouble; other stats are.
        let mut fewer = cooked.clone();
        fewer.items.pop();
        fewer.skills.pop();
        *app.world_mut().resource_mut::<Tables>() = fewer.clone();
        read_again(&mut app);
        assert!(*app.world().resource::<Tables>() == cooked, "taken");
        *app.world_mut().resource_mut::<Tables>() = fewer.clone();
        let mut stats = StatDefs::new();
        stats.stat("luck", Caps::NONE);
        app.world_mut().insert_resource(Arc::new(stats));
        read_again(&mut app);
        assert!(*app.world().resource::<Tables>() == fewer, "left");
    }

    /// Copies the files below `from` to `to`, a folder it makes.
    #[cfg(feature = "dev")]
    fn copy_below(from: &Path, to: &Path) {
        fs::create_dir_all(to).expect("a folder");
        for entry in fs::read_dir(from).expect("a folder of cooked files") {
            let entry = entry.expect("an entry");
            let to = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_below(&entry.path(), &to);
            } else {
                fs::copy(entry.path(), to).expect("copied");
            }
        }
    }

    #[cfg(feature = "dev")]
    #[test]
    fn under_dev_an_atlas_read_again_is_followed_and_a_table_waits_for_its_sprites() {
        // The game's own copy of the cooked files, as one of them changes.
        let folder = format!("nadir-fleet-atlas-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        copy_below(Path::new(crate::COOKED), &folder);
        let mut app = battle_from(&folder, Opening::Quiet);
        let path = "atlas/sprites.kbj";
        let read = |path: &str| fs::read(folder.join(path)).expect("an atlas");
        let (sprites, fonts) = (read(path), read("atlas/fonts.kbj"));
        let rewrite = |app: &mut App, bytes: &[u8]| {
            fs::write(folder.join(path), bytes).expect("written");
            let mut server = app.world().resource_mut::<AssetServer>();
            assert_eq!(server.reload(path), 1);
            server.finish_all_loads(&mut FinalizeCtx::new());
            drop(server);
            app.update(Duration::ZERO, &[]);
        };
        // The game's tables differ from the files, to show when they are
        // made again.
        let cooked = app.world().resource::<Tables>().clone();
        let mut other = cooked.clone();
        other.mounts[0] = Vec2::ZERO;
        *app.world_mut().resource_mut::<Tables>() = other.clone();
        // An atlas without the sprites that the tables name, as if they were
        // not drawn yet: the tables are left.
        rewrite(&mut app, &fonts);
        assert!(*app.world().resource::<Tables>() == other, "left");
        // The sprites come, and no table is read again.
        rewrite(&mut app, &sprites);
        assert!(*app.world().resource::<Tables>() == cooked, "taken");
        // Once: the atlas is the same in the next frame.
        *app.world_mut().resource_mut::<Tables>() = other.clone();
        app.update(Duration::ZERO, &[]);
        assert!(*app.world().resource::<Tables>() == other, "left");
        drop(app);
        fs::remove_dir_all(&folder).expect("removed");
    }
}
