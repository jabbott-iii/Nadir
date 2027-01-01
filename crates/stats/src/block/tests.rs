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

//! The value of a stat after each kind of change, to exact numbers; which
//! modifiers of a group count; what a change works out again; and blocks of
//! random modifiers against a second way of working them out.

use nadir_core::Pcg32;

use super::*;
use crate::{Caps, GroupId, Origin};

const ITEM: SourceId = SourceId(1);
const SKILL: SourceId = SourceId(2);

/// A table with the stat `speed`, of no caps, and what it needs.
struct Table {
    defs: StatDefs,
    speed: StatId,
}

fn table() -> Table {
    let mut defs = StatDefs::new();
    let speed = defs.stat("speed", Caps::NONE);
    Table { defs, speed }
}

/// A block of `defs` whose stat `stat` has a base of `base`.
fn block(defs: StatDefs, stat: StatId, base: f32) -> StatBlock {
    let mut block = StatBlock::new(&Arc::new(defs));
    block.set_base(stat, base);
    block
}

/// What each contribution to `stat` added, and what the value came to.
fn parts(block: &StatBlock, stat: StatId) -> Vec<(f32, f32)> {
    block
        .contributions(stat)
        .map(|part| (part.amount, part.total))
        .collect()
}

#[test]
fn a_stat_is_its_base_then_flat_then_percent_then_multipliers() {
    let Table { defs, speed } = table();
    let changes = [
        Modifier::new(speed, Op::Flat, 20.0, ITEM),
        Modifier::new(speed, Op::Percent, 50.0, ITEM),
        Modifier::new(speed, Op::Multiply, 2.0, SKILL),
    ];
    let empty = block(defs, speed, 100.0);
    assert_eq!((empty.base(speed), empty.value(speed)), (100.0, 100.0));
    // Whatever the order they are added in.
    for [a, b, c] in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let mut ship = empty.clone();
        for index in [a, b, c] {
            ship.add(changes[index]);
        }
        assert_eq!(ship.value(speed), 360.0);
        assert_eq!(
            parts(&ship, speed),
            [(100.0, 100.0), (20.0, 120.0), (60.0, 180.0), (180.0, 360.0)]
        );
        assert_eq!(ship.base(speed), 100.0);
    }
}

#[test]
fn flats_and_percents_add_up_and_multipliers_compound() {
    let Table { defs, speed } = table();
    let empty = block(defs, speed, 100.0);
    let value = |op, values: [f32; 2]| {
        let mut ship = empty.clone();
        for value in values {
            ship.add(Modifier::new(speed, op, value, ITEM));
        }
        ship.value(speed)
    };
    assert_eq!(value(Op::Flat, [20.0, -50.0]), 70.0);
    assert_eq!(value(Op::Percent, [50.0, 50.0]), 200.0);
    assert_eq!(value(Op::Percent, [50.0, -75.0]), 75.0);
    assert_eq!(value(Op::Multiply, [1.5, 1.5]), 225.0);
    assert_eq!(value(Op::Multiply, [4.0, 0.0]), 0.0);
    // By the value itself: 1 + (0.1 - 1) would give 10.000002.
    assert_eq!(value(Op::Multiply, [0.1, 1.0]), 10.0);
    // Past taking all of it, a percent takes more: only a cap stops it.
    assert_eq!(value(Op::Percent, [-100.0, -50.0]), -50.0);
}

#[test]
fn a_change_of_base_moves_what_stands_on_it() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, 100.0);
    ship.add(Modifier::new(speed, Op::Percent, 50.0, ITEM));
    ship.set_base(speed, 40.0);
    assert_eq!((ship.base(speed), ship.value(speed)), (40.0, 60.0));
}

/// The value of a base of 100 with `values` in a group of `step` and
/// `stacking`, and what each of them added, in the order they apply.
fn grouped(step: Step, stacking: Stacking, values: &[f32]) -> (f32, Vec<(f32, f32)>) {
    let Table { mut defs, speed } = table();
    let group = defs.group("group", step, stacking);
    let mut ship = block(defs, speed, 100.0);
    for &value in values {
        ship.add(Modifier::new(speed, Op::Group(group), value, ITEM));
    }
    let added = ship
        .contributions(speed)
        .filter_map(|part| match part.origin {
            Origin::Modifier(applied) => Some((applied.modifier.value, part.amount)),
            Origin::Base | Origin::Cap => None,
        })
        .collect();
    (ship.value(speed), added)
}

#[test]
fn a_group_of_the_highest_counts_its_best_alone() {
    let highest = |step, values: &[f32]| grouped(step, Stacking::Highest, values);
    assert_eq!(
        highest(Step::Flat, &[10.0, 25.0, 20.0]),
        (125.0, vec![(25.0, 25.0), (20.0, 0.0), (10.0, 0.0)])
    );
    assert_eq!(
        highest(Step::Percent, &[10.0, 25.0]),
        (125.0, vec![(25.0, 25.0), (10.0, 0.0)])
    );
    assert_eq!(
        highest(Step::Multiply, &[1.5, 3.0, 0.5]),
        (300.0, vec![(3.0, 200.0), (1.5, 0.0), (0.5, 0.0)])
    );
    // Of penalties, the highest is the lightest.
    assert_eq!(highest(Step::Percent, &[-50.0, -10.0]).0, 90.0);
}

#[test]
fn a_group_of_the_lowest_counts_its_worst_alone() {
    let lowest = |step, values: &[f32]| grouped(step, Stacking::Lowest, values);
    assert_eq!(
        lowest(Step::Percent, &[-30.0, -50.0, -10.0]),
        (50.0, vec![(-50.0, -50.0), (-30.0, 0.0), (-10.0, 0.0)])
    );
    assert_eq!(lowest(Step::Multiply, &[0.75, 0.25]).0, 25.0);
    assert_eq!(lowest(Step::Flat, &[5.0, -5.0]).0, 95.0);
}

#[test]
fn a_diminishing_group_counts_each_by_less_than_the_one_before() {
    let half = |step, values: &[f32]| grouped(step, Stacking::Diminishing(0.5), values);
    // 40 in full, 20 by a half, 12 by a quarter.
    assert_eq!(
        half(Step::Flat, &[12.0, 40.0, 20.0]),
        (153.0, vec![(40.0, 40.0), (20.0, 10.0), (12.0, 3.0)])
    );
    assert_eq!(half(Step::Percent, &[20.0, 40.0]).0, 150.0);
    // The strongest is the furthest from changing nothing, up or down:
    // half, then three halves by a half, 1.25.
    assert_eq!(
        half(Step::Percent, &[20.0, -40.0]),
        (70.0, vec![(-40.0, -40.0), (20.0, 10.0)])
    );
    assert_eq!(
        half(Step::Multiply, &[1.5, 0.25]),
        (31.25, vec![(0.25, -75.0), (1.5, 6.25)])
    );
    // A factor of 1 counts them all, and one of 0 the strongest.
    let by = |factor| {
        grouped(
            Step::Flat,
            Stacking::Diminishing(factor),
            &[10.0, 20.0, 30.0],
        )
        .0
    };
    assert_eq!((by(1.0), by(0.0)), (160.0, 130.0));
}

#[test]
fn of_two_alike_in_a_group_the_first_added_counts() {
    let Table { mut defs, speed } = table();
    let group = defs.group("group", Step::Flat, Stacking::Highest);
    let mut ship = block(defs, speed, 0.0);
    let first = ship.add(Modifier::new(speed, Op::Group(group), 5.0, SKILL));
    let second = ship.add(Modifier::new(speed, Op::Group(group), 5.0, ITEM));
    let counted = |ship: &StatBlock| {
        ship.contributions(speed)
            .find_map(|part| match part.origin {
                Origin::Modifier(applied) if part.amount != 0.0 => Some(applied.id),
                _ => None,
            })
    };
    assert_eq!(counted(&ship), Some(first));
    ship.remove(first);
    assert_eq!(counted(&ship), Some(second));
    assert_eq!(ship.value(speed), 5.0);
}

#[test]
fn groups_count_apart_from_each_other_and_from_other_stats() {
    let Table { mut defs, speed } = table();
    let hull = defs.stat("hull", Caps::NONE);
    let aura = defs.group("aura", Step::Percent, Stacking::Highest);
    let drug = defs.group("drug", Step::Percent, Stacking::Highest);
    let mut ship = block(defs, speed, 100.0);
    ship.set_base(hull, 1000.0);
    let mut add = |stat, op, value| ship.add(Modifier::new(stat, op, value, ITEM));
    add(speed, Op::Group(aura), 10.0);
    add(speed, Op::Group(drug), 20.0);
    add(speed, Op::Group(aura), 30.0);
    add(speed, Op::Percent, 5.0);
    add(hull, Op::Group(aura), 1.0);
    // 5 of no group, 30 of the auras and 20 of the drugs.
    assert_eq!(
        parts(&ship, speed),
        [
            (100.0, 100.0),
            (5.0, 105.0),
            (30.0, 135.0),
            (0.0, 135.0),
            (20.0, 155.0),
        ]
    );
    assert_eq!(ship.value(hull), 1010.0);
}

#[test]
fn a_modifier_whose_condition_does_not_hold_neither_counts_nor_stands_in_the_way() {
    let Table { mut defs, speed } = table();
    let group = defs.group("group", Step::Flat, Stacking::Highest);
    let (boosting, damaged) = (defs.tag("boosting"), defs.tag("damaged"));
    let mut ship = block(defs, speed, 100.0);
    ship.add(Modifier::new(speed, Op::Group(group), 10.0, ITEM));
    ship.add(Modifier::new(speed, Op::Group(group), 50.0, SKILL).when(boosting));
    ship.add(Modifier::new(speed, Op::Multiply, 2.0, ITEM).unless(damaged));
    assert_eq!(ship.tags(), Tags::NONE);
    // The best of the group is not boosting: the next one counts.
    assert_eq!(ship.value(speed), 220.0);
    assert_eq!(parts(&ship, speed).len(), 3);
    assert_eq!(ship.modifiers().len(), 3);

    ship.insert_tags(boosting);
    assert_eq!(ship.value(speed), 300.0);
    ship.insert_tags(damaged);
    assert_eq!(ship.tags(), boosting | damaged);
    assert_eq!(ship.value(speed), 150.0);
    ship.remove_tags(boosting);
    assert_eq!(ship.tags(), damaged);
    assert_eq!(ship.value(speed), 110.0);
    // One it has not is no change.
    ship.remove_tags(boosting);
    assert_eq!((ship.tags(), ship.value(speed)), (damaged, 110.0));
}

#[test]
fn a_value_stays_within_its_caps_which_apply_last() {
    let mut defs = StatDefs::new();
    let speed = defs.stat("speed", Caps::between(10.0, 250.0));
    // A cap holds a stat of no base too.
    let mut ship = StatBlock::new(&Arc::new(defs));
    assert_eq!((ship.base(speed), ship.value(speed)), (0.0, 10.0));
    assert_eq!(parts(&ship, speed), [(0.0, 0.0), (10.0, 10.0)]);

    ship.set_base(speed, 100.0);
    let flat = ship.add(Modifier::new(speed, Op::Flat, 100.0, ITEM));
    assert_eq!(parts(&ship, speed), [(100.0, 100.0), (100.0, 200.0)]);
    ship.add(Modifier::new(speed, Op::Multiply, 2.0, ITEM));
    assert_eq!(ship.value(speed), 250.0);
    // The cap took 150: it is not applied before the multiplier.
    assert_eq!(
        parts(&ship, speed),
        [
            (100.0, 100.0),
            (100.0, 200.0),
            (200.0, 400.0),
            (-150.0, 250.0)
        ]
    );
    let last = ship.contributions(speed).last().expect("the cap");
    assert_eq!(last.origin, Origin::Cap);
    // At the cap, it moves nothing and is not listed.
    ship.remove(flat);
    ship.set_base(speed, 125.0);
    assert_eq!(parts(&ship, speed), [(125.0, 125.0), (125.0, 250.0)]);
    ship.add(Modifier::new(speed, Op::Flat, -500.0, ITEM));
    assert_eq!(ship.value(speed), 10.0);
}

#[test]
fn a_modifier_removed_takes_with_it_what_it_gave_and_its_id() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, 100.0);
    let one = Modifier::new(speed, Op::Flat, 1.0, ITEM);
    let ten = Modifier::new(speed, Op::Flat, 10.0, SKILL);
    let (a, b) = (ship.add(one), ship.add(ten));
    assert_eq!((a.number(), b.number()), (0, 1));
    assert_eq!(ship.value(speed), 111.0);
    assert_eq!(ship.remove(b), Some(ten));
    assert_eq!(ship.value(speed), 101.0);
    assert_eq!(ship.remove(b), None);
    assert_eq!(ship.value(speed), 101.0);
    // The next has an id of its own.
    assert_eq!(ship.add(ten).number(), 2);
    let ids: Vec<u64> = ship.modifiers().iter().map(|it| it.id.number()).collect();
    assert_eq!(ids, [0, 2]);
}

#[test]
fn a_source_removed_takes_every_modifier_of_it() {
    let Table { mut defs, speed } = table();
    let hull = defs.stat("hull", Caps::NONE);
    let mut ship = block(defs, speed, 100.0);
    ship.add(Modifier::new(speed, Op::Flat, 1.0, ITEM));
    ship.add(Modifier::new(speed, Op::Flat, 10.0, SKILL));
    ship.add(Modifier::new(hull, Op::Flat, 5.0, ITEM));
    ship.add(Modifier::new(hull, Op::Flat, 7.0, SKILL));
    assert_eq!(ship.remove_source(ITEM), 2);
    assert_eq!((ship.value(speed), ship.value(hull)), (110.0, 7.0));
    assert_eq!(ship.remove_source(ITEM), 0);
    assert_eq!(ship.modifiers().len(), 2);
}

#[test]
fn a_modifier_expires_at_its_tick_and_one_without_never_does() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, 0.0);
    ship.add(Modifier::new(speed, Op::Flat, 1.0, ITEM));
    ship.add_until(Modifier::new(speed, Op::Flat, 10.0, ITEM), 50);
    ship.add_until(Modifier::new(speed, Op::Flat, 100.0, ITEM), 51);
    let untils: Vec<Option<u64>> = ship.modifiers().iter().map(|it| it.until).collect();
    assert_eq!(untils, [None, Some(50), Some(51)]);
    assert_eq!((ship.remove_expired(49), ship.value(speed)), (0, 111.0));
    assert_eq!((ship.remove_expired(50), ship.value(speed)), (1, 101.0));
    // One whose tick was missed goes at the next asked.
    assert_eq!((ship.remove_expired(u64::MAX), ship.value(speed)), (1, 1.0));
}

#[test]
fn postponed_modifiers_expire_later_by_as_many_ticks() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, 0.0);
    ship.add(Modifier::new(speed, Op::Flat, 1.0, ITEM));
    ship.add_until(Modifier::new(speed, Op::Flat, 10.0, ITEM), 50);
    ship.add_until(Modifier::new(speed, Op::Flat, 100.0, ITEM), u64::MAX - 1);
    let untils = |ship: &StatBlock| {
        let modifiers = ship.modifiers().iter();
        modifiers.map(|it| it.until).collect::<Vec<Option<u64>>>()
    };
    ship.postpone(0);
    assert_eq!(untils(&ship), [None, Some(50), Some(u64::MAX - 1)]);
    ship.postpone(3);
    // The last tick there is, not one past it.
    assert_eq!(untils(&ship), [None, Some(53), Some(u64::MAX)]);
    assert_eq!((ship.remove_expired(52), ship.value(speed)), (0, 111.0));
    assert_eq!((ship.remove_expired(53), ship.value(speed)), (1, 101.0));
}

/// A change to a block, and which of its stats it changes.
type Change<'a> = (&'a dyn Fn(&mut StatBlock), [bool; 3]);

#[test]
fn a_change_works_out_the_stats_it_changes_and_no_other() {
    let Table { mut defs, speed } = table();
    let hull = defs.stat("hull", Caps::NONE);
    let armor = defs.stat("armor", Caps::NONE);
    let (up, down) = (defs.tag("up"), defs.tag("down"));
    let mut ship = block(defs, speed, 100.0);
    ship.add(Modifier::new(hull, Op::Flat, 5.0, SKILL).when(up));
    ship.add(Modifier::new(armor, Op::Flat, 3.0, SKILL).unless(down));
    ship.add(Modifier::new(armor, Op::Flat, 4.0, ITEM));

    // A value no change gives stands in for each, so that those worked out
    // again show.
    let worked_out = |ship: &StatBlock, change: &dyn Fn(&mut StatBlock)| {
        let mut ship = ship.clone();
        for slot in &mut ship.slots {
            slot.value = -1.0;
        }
        change(&mut ship);
        assert!(ship.slots.iter().all(|slot| !slot.changed));
        let stats = [speed, hull, armor];
        stats.map(|stat| ship.value(stat) != -1.0)
    };
    let changes: [Change<'_>; 11] = [
        (&|ship| ship.set_base(speed, 7.0), [true, false, false]),
        (
            &|ship| _ = ship.add(Modifier::new(hull, Op::Flat, 1.0, ITEM)),
            [false, true, false],
        ),
        (
            &|ship| _ = ship.remove(ModifierId::FIRST),
            [false, true, false],
        ),
        (&|ship| _ = ship.remove_source(ITEM), [false, false, true]),
        (&|ship| _ = ship.remove_source(SKILL), [false, true, true]),
        (&|ship| _ = ship.remove_source(SourceId(9)), [false; 3]),
        (&|ship| _ = ship.remove_expired(900), [false; 3]),
        (&|ship| ship.postpone(900), [false; 3]),
        (&|ship| ship.insert_tags(up), [false, true, false]),
        (&|ship| ship.insert_tags(down), [false, false, true]),
        (&|ship| ship.remove_tags(up | down), [false; 3]),
    ];
    for (index, (change, expected)) in changes.into_iter().enumerate() {
        assert_eq!(worked_out(&ship, change), expected, "change {index}");
    }
}

#[test]
fn a_number_that_is_not_finite_changes_nothing() {
    let Table { mut defs, speed } = table();
    let product = defs.group("product", Step::Multiply, Stacking::Highest);
    let mut ship = block(defs, speed, 100.0);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for op in [Op::Flat, Op::Percent, Op::Multiply, Op::Group(product)] {
            let id = ship.add(Modifier::new(speed, op, bad, ITEM));
            assert_eq!(ship.value(speed), 100.0, "{op:?} {bad}");
            let kept = ship.remove(id).expect("it was added").value;
            let nothing = match op {
                Op::Flat | Op::Percent => 0.0,
                Op::Multiply | Op::Group(_) => 1.0,
            };
            assert_eq!(kept, nothing, "{op:?} {bad}");
        }
        ship.set_base(speed, bad);
        assert_eq!((ship.base(speed), ship.value(speed)), (0.0, 0.0));
        ship.set_base(speed, 100.0);
    }
}

#[test]
fn a_value_too_great_for_an_f32_stops_at_the_greatest() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, f32::MAX);
    ship.add(Modifier::new(speed, Op::Flat, f32::MAX, ITEM));
    assert_eq!(ship.value(speed), f32::MAX);
    // Were the flat step infinite, 0 percent of it would be no number.
    ship.add(Modifier::new(speed, Op::Percent, 0.0, ITEM));
    assert_eq!(ship.value(speed), f32::MAX);
    ship.add(Modifier::new(speed, Op::Percent, 1e30, ITEM));
    ship.add(Modifier::new(speed, Op::Multiply, -2.0, ITEM));
    assert_eq!(ship.value(speed), f32::MIN);
    for part in ship.contributions(speed) {
        assert!(
            part.amount.is_finite() && part.total.is_finite(),
            "{part:?}"
        );
    }
}

#[test]
fn modifiers_restored_are_as_they_were_and_the_next_id_is_new() {
    let Table { mut defs, speed } = table();
    let hull = defs.stat("hull", Caps::NONE);
    let group = defs.group("group", Step::Percent, Stacking::Diminishing(0.5));
    let boosting = defs.tag("boosting");
    let mut ship = block(defs, speed, 100.0);
    ship.set_base(hull, 10.0);
    ship.insert_tags(boosting);
    ship.add(Modifier::new(hull, Op::Flat, 3.0, ITEM));
    ship.add(Modifier::new(speed, Op::Group(group), 10.0, ITEM).when(boosting));
    ship.add_until(Modifier::new(speed, Op::Group(group), 30.0, SKILL), 90);
    let gone = ship.add(Modifier::new(speed, Op::Flat, 1.0, SKILL));
    ship.remove(gone);
    assert_eq!(ship.next_id().number(), 4);

    let mut again = StatBlock::new(ship.defs());
    again.set_base(speed, 100.0);
    again.set_base(hull, 10.0);
    again.insert_tags(boosting);
    // One that the restored replace.
    again.add(Modifier::new(hull, Op::Flat, 500.0, ITEM));
    let mut saved = ship.modifiers().to_vec();
    saved.reverse();
    assert_eq!(again.restore(saved.clone(), ship.next_id()), Ok(()));
    assert_eq!(again, ship);
    assert_eq!((again.value(speed), again.value(hull)), (135.0, 13.0));

    // A next id that one of them has gives way to the one after them all.
    assert_eq!(again.restore(saved.clone(), ModifierId::FIRST), Ok(()));
    assert_eq!(again.next_id().number(), 3);
    assert_eq!(again.restore(Vec::new(), ModifierId::FIRST), Ok(()));
    assert_eq!(again.next_id(), ModifierId::FIRST);
    assert_eq!((again.value(speed), again.value(hull)), (100.0, 10.0));

    // Two of one id, the hull's and a group's, are refused, and nothing
    // changes.
    let before = ship.clone();
    assert_eq!(saved[0].id, ModifierId::FIRST);
    saved[2].id = saved[0].id;
    let error = ship
        .restore(saved, ModifierId::FIRST)
        .expect_err("two alike");
    assert_eq!(error, StatError::DuplicateId(ModifierId::FIRST));
    assert_eq!(error.to_string(), "two modifiers have the id 0");
    assert_eq!(ship, before);
}

#[test]
fn a_restored_value_that_is_not_finite_changes_nothing() {
    let Table { defs, speed } = table();
    let mut ship = block(defs, speed, 100.0);
    let bad = Modifier::new(speed, Op::Multiply, f32::NAN, ITEM);
    let bad = Applied::new(ModifierId::FIRST, bad, None);
    assert_eq!(ship.restore(vec![bad], ModifierId::FIRST), Ok(()));
    assert_eq!(ship.value(speed), 100.0);
    assert_eq!(ship.modifiers()[0].modifier.value, 1.0);
}

#[test]
fn a_stat_a_group_or_a_tag_of_another_table_is_refused() {
    let mut big = StatDefs::new();
    let _ = big.stat("speed", Caps::NONE);
    let hull = big.stat("hull", Caps::NONE);
    let group = big.group("group", Step::Flat, Stacking::Highest);
    let tag = big.tag("tag");
    let Table { defs, speed } = table();
    let ship = block(defs, speed, 1.0);
    let refused = |change: &(dyn Fn(&mut StatBlock) + std::panic::RefUnwindSafe)| {
        let mut ship = ship.clone();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| change(&mut ship))).is_err()
    };
    let flat = Modifier::new(speed, Op::Flat, 1.0, ITEM);
    assert!(!refused(&move |ship| _ = ship.add(flat)));
    assert!(refused(&move |ship| _ = ship.value(hull)));
    assert!(refused(&move |ship| _ = ship.base(hull)));
    assert!(refused(&move |ship| ship.set_base(hull, 1.0)));
    assert!(refused(&move |ship| _ = ship.contributions(hull)));
    assert!(refused(&move |ship| ship.insert_tags(tag)));
    let bad = [
        Modifier::new(hull, Op::Flat, 1.0, ITEM),
        Modifier::new(speed, Op::Group(group), 1.0, ITEM),
        flat.when(tag),
        flat.unless(tag),
    ];
    for modifier in bad {
        assert!(refused(&move |ship| _ = ship.add(modifier)), "{modifier:?}");
        assert!(refused(&move |ship| _ = ship.add_until(modifier, 1)));
        let applied = Applied::new(ModifierId::FIRST, modifier, None);
        assert!(refused(
            &move |ship| _ = ship.restore(vec![applied], ModifierId::FIRST)
        ));
    }
}

/// A stat's value worked out another way, in `f64`: all the modifiers that
/// count are gathered by group, then each step's are combined at once.
fn by_hand(block: &StatBlock, stat: StatId, groups: &[(GroupId, Step, Stacking)]) -> f64 {
    let counting: Vec<&Modifier> = block
        .modifiers()
        .iter()
        .map(|applied| &applied.modifier)
        .filter(|modifier| modifier.stat == stat)
        .filter(|modifier| {
            block.tags().contains(modifier.needs) && !block.tags().intersects(modifier.unless)
        })
        .collect();
    let (mut flat, mut percent, mut product) = (0.0, 0.0, 1.0);
    let mut combine = |step, value: f64| match step {
        Step::Flat => flat += value,
        Step::Percent => percent += value,
        Step::Multiply => product *= value,
    };
    for modifier in &counting {
        let value = f64::from(modifier.value);
        match modifier.op {
            Op::Flat => combine(Step::Flat, value),
            Op::Percent => combine(Step::Percent, value),
            Op::Multiply => combine(Step::Multiply, value),
            Op::Group(_) => {}
        }
    }
    for &(group, step, stacking) in groups {
        // Each as how far it is from changing nothing.
        let neutral = if step == Step::Multiply { 1.0 } else { 0.0 };
        let mut moves: Vec<f64> = counting
            .iter()
            .filter(|modifier| modifier.op == Op::Group(group))
            .map(|modifier| f64::from(modifier.value) - neutral)
            .collect();
        match stacking {
            Stacking::Highest => moves.sort_by(|a, b| b.total_cmp(a)),
            Stacking::Lowest => moves.sort_by(f64::total_cmp),
            Stacking::Diminishing(_) => moves.sort_by(|a, b| b.abs().total_cmp(&a.abs())),
        }
        for (rank, by) in moves.into_iter().enumerate() {
            let share = match stacking {
                Stacking::Highest | Stacking::Lowest => f64::from(u8::from(rank == 0)),
                Stacking::Diminishing(factor) => f64::from(factor).powi(rank as i32),
            };
            combine(step, neutral + by * share);
        }
    }
    let caps = block.defs().caps(stat);
    let value = (f64::from(block.base(stat)) + flat) * (1.0 + percent / 100.0) * product;
    value.clamp(f64::from(caps.min()), f64::from(caps.max()))
}

/// One of `of`, at random.
fn pick<T: Copy>(rng: &mut Pcg32, of: &[T]) -> T {
    *rng.choose(of).expect("there is one")
}

#[test]
fn random_blocks_come_to_what_a_second_way_of_working_them_out_gives() {
    let mut rng = Pcg32::new(0x7374_6174, 5);
    let mut defs = StatDefs::new();
    let stats = [
        defs.stat("a", Caps::NONE),
        defs.stat("b", Caps::between(-200.0, 300.0)),
        defs.stat("c", Caps::at_least(0.0)),
    ];
    let mut groups = Vec::new();
    for step in [Step::Flat, Step::Percent, Step::Multiply] {
        let rules = [
            Stacking::Highest,
            Stacking::Lowest,
            Stacking::Diminishing(0.6),
        ];
        for stacking in rules {
            let group = defs.group(&format!("{step:?} {stacking:?}"), step, stacking);
            groups.push((group, step, stacking));
        }
    }
    let tags = [defs.tag("x"), defs.tag("y"), defs.tag("z")];
    let defs = Arc::new(defs);
    let (mut capped, mut compared) = (0, 0);
    for _ in 0..200 {
        let mut block = StatBlock::new(&defs);
        for _ in 0..60 {
            match rng.range(0..10u32) {
                0 => block.set_base(pick(&mut rng, &stats), rng.range(-100.0..200.0)),
                1 => block.insert_tags(pick(&mut rng, &tags)),
                2 => block.remove_tags(pick(&mut rng, &tags)),
                3 => {
                    let id = u64::from(rng.range(0..block.next_id().number() as u32 + 1));
                    block.remove(ModifierId::from_number(id).expect("a small number"));
                }
                4 => _ = block.remove_expired(u64::from(rng.range(0..60u32))),
                5 => _ = block.remove_source(SourceId(u64::from(rng.range(0..20u32)))),
                _ => {
                    let (group, step, _) = pick(&mut rng, &groups);
                    let (op, step) = match rng.range(0..4u32) {
                        0 => (Op::Flat, Step::Flat),
                        1 => (Op::Percent, Step::Percent),
                        2 => (Op::Multiply, Step::Multiply),
                        _ => (Op::Group(group), step),
                    };
                    // Few enough values that some are alike.
                    let value = match step {
                        Step::Flat | Step::Percent => rng.range(-8..9i32) as f32 * 5.0,
                        Step::Multiply => rng.range(0..13i32) as f32 / 8.0,
                    };
                    let source = SourceId(u64::from(rng.range(0..20u32)));
                    let mut modifier = Modifier::new(pick(&mut rng, &stats), op, value, source);
                    match rng.range(0..4u32) {
                        0 => modifier = modifier.when(pick(&mut rng, &tags)),
                        1 => modifier = modifier.unless(pick(&mut rng, &tags)),
                        _ => {}
                    }
                    match rng.range(0..2u32) {
                        0 => block.add(modifier),
                        _ => block.add_until(modifier, u64::from(rng.range(0..400u32))),
                    };
                }
            }
            for stat in stats {
                let value = block.value(stat);
                let expected = by_hand(&block, stat, &groups);
                let parts: Vec<_> = block.contributions(stat).collect();
                let last = parts.last().expect("the base");
                assert_eq!(last.total.to_bits(), value.to_bits());
                // The largest number on the way says how coarse the
                // rounding is.
                let scale = parts
                    .iter()
                    .fold(1.0f64, |scale, part| scale.max(f64::from(part.total.abs())));
                assert!(
                    (f64::from(value) - expected).abs() <= scale * 1e-5,
                    "{value} is not {expected}: {block:#?}"
                );
                let sum: f64 = parts.iter().map(|part| f64::from(part.amount)).sum();
                assert!(
                    (sum - f64::from(value)).abs() <= scale * 1e-5,
                    "{sum} is not {value}: {parts:#?}"
                );
                capped += usize::from(last.origin == Origin::Cap);
                compared += 1;
            }
            // Restored from its parts, it is the same to the bit.
            let mut again = StatBlock::new(&defs);
            for stat in stats {
                again.set_base(stat, block.base(stat));
            }
            again.insert_tags(block.tags());
            let mut saved = block.modifiers().to_vec();
            rng.shuffle(&mut saved);
            again
                .restore(saved, block.next_id())
                .expect("ids of its own");
            assert_eq!(again, block);
        }
    }
    assert_eq!(compared, 36_000);
    assert!(capped > 1_000, "{capped} were capped");
}
