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

//! Drag and drop's tests: three slots of 16 in a row, at x 0, 16 and 32.

use super::*;

/// What the tests carry: an item, and the slot it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cargo {
    item: u8,
    slot: usize,
}

const SLOT: Vec2 = Vec2::new(16.0, 16.0);

/// An item's look, 8 by 8.
fn crate_sprite() -> SpriteDraw {
    SpriteDraw::new(handle(9), Vec2::new(50.0, 50.0), Vec2::new(8.0, 8.0))
}

/// A row of a slot for each of `held`, which the third takes items under
/// 5 into alone: the slot dropped on and what was dropped.
fn bay(pass: &mut UiPass<'_>, held: &[Option<u8>; 3]) -> Option<(usize, Dropped<Cargo>)> {
    pass.open(pass.id("bay"), Container::row());
    let mut dropped = None;
    for (slot, held) in held.iter().enumerate() {
        let item = held.map(|item| Item {
            payload: Cargo { item, slot },
            sprite: crate_sprite(),
        });
        if let Some(drop) = pass.slot(slot, SLOT, item, |cargo| slot != 2 || cargo.item < 5) {
            dropped = Some((slot, drop));
        }
    }
    pass.close();
    dropped
}

fn slot_id(slot: usize) -> UiId {
    UiId::ROOT.with("bay").with(slot)
}

fn center(slot: usize) -> Vec2 {
    Vec2::new(8.0 + 16.0 * slot as f32, 8.0)
}

fn keys(press: impl FnOnce(&mut UiInput<'static>)) -> UiInput<'static> {
    let mut input = input();
    press(&mut input);
    input
}

/// The item's sprite drawn with its middle at `at`, in `color`.
fn item_at(at: Vec2, color: Color) -> Drawn {
    let sprite = crate_sprite();
    Drawn::Sprite(
        Rect::from_min_size(at - Vec2::splat(4.0), sprite.size),
        sprite.uv,
        color,
        UiView::new(style().scale),
    )
}

/// Picks slot 0's item up with the pointer, dragged to `to`.
fn drag_from_0(ui: &mut Ui, held: &[Option<u8>; 3], to: Vec2) {
    run(ui, &input(), |pass| bay(pass, held));
    run(ui, &pointer(center(0), Press::PRESSED), |pass| {
        bay(pass, held)
    });
    run(ui, &pointer(to, Press::HELD), |pass| bay(pass, held));
}

#[test]
fn a_pointer_drag_picks_up_past_drag_start_and_drops_where_it_is_accepted() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    run(&mut ui, &input(), |pass| bay(pass, &held));
    run(&mut ui, &pointer(center(0), Press::PRESSED), |pass| {
        bay(pass, &held)
    });
    let short = center(0) + Vec2::new(DRAG_START - 0.5, 0.0);
    run(&mut ui, &pointer(short, Press::HELD), |pass| {
        bay(pass, &held)
    });
    assert_eq!(
        ui.carried::<Cargo>(),
        None,
        "less than DRAG_START is a click"
    );
    let far = center(0) + Vec2::new(DRAG_START, 0.0);
    run(&mut ui, &pointer(far, Press::HELD), |pass| bay(pass, &held));
    let cargo = Cargo { item: 3, slot: 0 };
    assert_eq!(ui.carried::<Cargo>(), Some(cargo));
    assert_eq!(ui.carried::<u8>(), None, "a payload is carried as its type");
    assert_eq!(ui.carried_from(), Some(slot_id(0)));

    run(&mut ui, &pointer(center(1), Press::HELD), |pass| {
        bay(pass, &held)
    });
    assert!(boxes(&ui).contains(&(rect(16.0, 0.0, 16.0, 16.0), colors().accepts)));
    let drawn = drawn(&ui);
    let mut dimmed = crate_sprite().color;
    dimmed.a /= 2;
    assert!(
        drawn.contains(&item_at(center(0), dimmed)),
        "the source dims it"
    );
    assert_eq!(
        drawn.last(),
        Some(&item_at(center(1), crate_sprite().color)),
        "the item is drawn at the pointer, over the rest"
    );

    let dropped = run(&mut ui, &pointer(center(1), Press::RELEASED), |pass| {
        bay(pass, &held)
    });
    assert_eq!(
        dropped,
        Some((
            1,
            Dropped {
                payload: cargo,
                from: slot_id(0)
            }
        ))
    );
    assert_eq!(ui.carried::<Cargo>(), None);
}

#[test]
fn a_slot_shows_its_verdict_only_while_the_pointer_carries_over_it() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    drag_from_0(&mut ui, &held, center(1));
    assert!(boxes(&ui).contains(&(rect(16.0, 0.0, 16.0, 16.0), colors().accepts)));
    // Off every slot, slot 1 keeps the focus but shows no verdict.
    run(
        &mut ui,
        &pointer(Vec2::new(200.0, 100.0), Press::HELD),
        |pass| bay(pass, &held),
    );
    assert_eq!(ui.focused(), Some(slot_id(1)));
    let verdicts = [colors().accepts, colors().refuses];
    let boxes = boxes(&ui);
    assert!(
        !boxes.iter().any(|(_, color)| verdicts.contains(color)),
        "{boxes:?}"
    );
}

#[test]
fn a_pointer_drop_on_a_slot_that_refuses_returns_the_payload() {
    let mut ui = Ui::new();
    let held = [Some(7), None, None];
    drag_from_0(&mut ui, &held, center(2));
    assert_eq!(ui.carried::<Cargo>(), Some(Cargo { item: 7, slot: 0 }));
    assert!(boxes(&ui).contains(&(rect(32.0, 0.0, 16.0, 16.0), colors().refuses)));
    let dropped = run(&mut ui, &pointer(center(2), Press::RELEASED), |pass| {
        bay(pass, &held)
    });
    assert_eq!(dropped, None);
    assert_eq!(ui.carried::<Cargo>(), None);
}

#[test]
fn a_pointer_drop_on_no_slot_or_on_its_own_returns_the_payload() {
    for at in [Vec2::new(200.0, 100.0), center(0) + Vec2::new(0.0, 4.0)] {
        let mut ui = Ui::new();
        let held = [Some(3), None, None];
        drag_from_0(&mut ui, &held, at);
        assert!(ui.carried::<Cargo>().is_some(), "carried to {at:?}");
        let dropped = run(&mut ui, &pointer(at, Press::RELEASED), |pass| {
            bay(pass, &held)
        });
        assert_eq!(dropped, None, "dropped at {at:?}");
        assert_eq!(ui.carried::<Cargo>(), None, "dropped at {at:?}");
    }
}

#[test]
fn a_pad_drag_picks_up_on_confirm_moves_with_the_focus_and_drops_on_confirm() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    let right = keys(|input| input.right = Press::PRESSED);
    let confirm = keys(|input| input.confirm = Press::PRESSED);
    run(&mut ui, &input(), |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    assert_eq!(ui.focused(), Some(slot_id(0)));
    run(&mut ui, &confirm, |pass| bay(pass, &held));
    assert_eq!(ui.carried::<Cargo>(), Some(Cargo { item: 3, slot: 0 }));
    run(&mut ui, &right, |pass| bay(pass, &held));
    assert_eq!(ui.focused(), Some(slot_id(1)));
    assert!(boxes(&ui).contains(&(rect(16.0, 0.0, 16.0, 16.0), colors().accepts)));
    assert_eq!(
        drawn(&ui).last(),
        Some(&item_at(center(1), crate_sprite().color)),
        "the item is drawn on the focused slot"
    );
    let dropped = run(&mut ui, &confirm, |pass| bay(pass, &held));
    assert_eq!(
        dropped,
        Some((
            1,
            Dropped {
                payload: Cargo { item: 3, slot: 0 },
                from: slot_id(0)
            }
        ))
    );
    assert_eq!(ui.carried::<Cargo>(), None);
    assert_eq!(
        ui.focused(),
        Some(slot_id(1)),
        "the focus stays where it dropped"
    );
}

#[test]
fn a_pad_drop_on_a_slot_that_refuses_returns_the_payload_and_the_focus() {
    let mut ui = Ui::new();
    let held = [Some(7), None, None];
    let right = keys(|input| input.right = Press::PRESSED);
    let confirm = keys(|input| input.confirm = Press::PRESSED);
    run(&mut ui, &input(), |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    run(&mut ui, &confirm, |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    assert_eq!(ui.focused(), Some(slot_id(2)));
    assert!(boxes(&ui).contains(&(rect(32.0, 0.0, 16.0, 16.0), colors().refuses)));
    assert_eq!(run(&mut ui, &confirm, |pass| bay(pass, &held)), None);
    assert_eq!(ui.carried::<Cargo>(), None);
    assert_eq!(ui.focused(), Some(slot_id(0)));
}

#[test]
fn a_click_on_an_item_picks_it_up_and_a_click_on_a_slot_drops_it() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    let click = |ui: &mut Ui, slot: usize| {
        run(ui, &pointer(center(slot), Press::PRESSED), |pass| {
            bay(pass, &held)
        });
        run(ui, &pointer(center(slot), Press::RELEASED), |pass| {
            bay(pass, &held)
        })
    };
    run(&mut ui, &input(), |pass| bay(pass, &held));
    assert_eq!(click(&mut ui, 1), None, "an empty slot gives nothing");
    assert_eq!(ui.carried::<Cargo>(), None);
    assert_eq!(click(&mut ui, 0), None);
    assert_eq!(ui.carried::<Cargo>(), Some(Cargo { item: 3, slot: 0 }));
    assert_eq!(
        click(&mut ui, 1),
        Some((
            1,
            Dropped {
                payload: Cargo { item: 3, slot: 0 },
                from: slot_id(0)
            }
        ))
    );
    assert_eq!(ui.carried::<Cargo>(), None);
}

#[test]
fn back_returns_the_payload_and_is_taken() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    let right = keys(|input| input.right = Press::PRESSED);
    let confirm = keys(|input| input.confirm = Press::PRESSED);
    let back = keys(|input| input.back = Press::PRESSED);
    run(&mut ui, &input(), |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    run(&mut ui, &confirm, |pass| bay(pass, &held));
    run(&mut ui, &right, |pass| bay(pass, &held));
    let backed = run(&mut ui, &back, |pass| {
        bay(pass, &held);
        pass.back()
    });
    assert!(!backed, "back returned what was carried");
    assert_eq!(ui.carried::<Cargo>(), None);
    assert_eq!(ui.focused(), Some(slot_id(0)));
    assert!(
        run(&mut ui, &back, |pass| pass.back()),
        "back is the game's again"
    );
}

#[test]
fn let_go_and_a_source_emptied_end_the_carry() {
    let mut ui = Ui::new();
    let held = [Some(3), None, None];
    drag_from_0(&mut ui, &held, center(1));
    ui.let_go();
    assert_eq!(ui.carried::<Cargo>(), None);
    drag_from_0(&mut ui, &held, center(1));
    run(&mut ui, &pointer(center(1), Press::HELD), |pass| {
        bay(pass, &[None, None, None])
    });
    assert_eq!(ui.carried::<Cargo>(), None, "the game took the item away");
}

#[test]
fn a_slot_of_another_payload_type_refuses_the_carried_one() {
    let mut ui = Ui::new();
    let mut asked = false;
    let mixed = |pass: &mut UiPass<'_>, asked: &mut bool| {
        pass.open(pass.id("bay"), Container::row());
        let cargo = Item {
            payload: Cargo { item: 3, slot: 0 },
            sprite: crate_sprite(),
        };
        pass.slot(0usize, SLOT, Some(cargo), |_| true);
        let fuel = pass.slot(1usize, SLOT, None::<Item<u16>>, |_| {
            *asked = true;
            true
        });
        pass.close();
        fuel
    };
    run(&mut ui, &input(), |pass| mixed(pass, &mut asked));
    run(&mut ui, &pointer(center(0), Press::PRESSED), |pass| {
        mixed(pass, &mut asked)
    });
    run(&mut ui, &pointer(center(1), Press::HELD), |pass| {
        mixed(pass, &mut asked)
    });
    assert!(boxes(&ui).contains(&(rect(16.0, 0.0, 16.0, 16.0), colors().refuses)));
    let fuel = run(&mut ui, &pointer(center(1), Press::RELEASED), |pass| {
        mixed(pass, &mut asked)
    });
    assert_eq!(fuel, None);
    assert!(!asked, "accepts is asked only of a payload of its type");
    assert_eq!(ui.carried::<Cargo>(), None);
}
