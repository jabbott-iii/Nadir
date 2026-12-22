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

//! The tests of tooltips, modal windows and context menus.

use super::*;
use crate::anchor::Anchor;

fn keys(press: impl FnOnce(&mut UiInput<'static>)) -> UiInput<'static> {
    let mut input = input();
    press(&mut input);
    input
}

/// Two buttons of 22 by 14 in a column, at y 0 and 14, each with a
/// tooltip.
fn gauges(pass: &mut UiPass<'_>) {
    pass.open(pass.id("c"), Container::column());
    pass.button("Hull");
    pass.tooltip("Hull: 80");
    pass.button("Fuel");
    pass.tooltip("Fuel: 12");
    pass.close();
}

fn tip_shown(ui: &Ui, text: &str) -> bool {
    texts(ui).iter().any(|(_, shown)| shown == text)
}

#[test]
fn a_tooltip_shows_after_the_pointer_rests_for_the_delay_below_its_widget() {
    let mut ui = Ui::new();
    let on_hull = pointer(Vec2::new(5.0, 5.0), Press::NONE);
    for _ in 1..TOOLTIP_DELAY {
        run(&mut ui, &on_hull, gauges);
    }
    assert!(!tip_shown(&ui, "Hull: 80"));
    run(&mut ui, &on_hull, gauges);
    // "Hull: 80" is 32 wide and 8 high, in padding of 3, 2 below the button.
    let tip = rect(0.0, 16.0, 38.0, 14.0);
    let drawn = drawn(&ui);
    let scale = UiView::new(style().scale);
    assert_eq!(
        drawn[drawn.len() - 2..],
        [
            Drawn::Sprite(tip, WHITE_UV, colors().panel, scale),
            Drawn::Text(
                Vec2::new(3.0, 19.0),
                "Hull: 80".into(),
                colors().text,
                scale
            ),
        ],
        "the tooltip is drawn over the rest"
    );
    run(&mut ui, &on_hull, gauges);
    assert!(
        tip_shown(&ui, "Hull: 80"),
        "it stays while the pointer does"
    );

    let on_fuel = pointer(Vec2::new(5.0, 20.0), Press::NONE);
    run(&mut ui, &on_fuel, gauges);
    assert!(!tip_shown(&ui, "Hull: 80") && !tip_shown(&ui, "Fuel: 12"));
    for _ in 1..TOOLTIP_DELAY {
        run(&mut ui, &on_fuel, gauges);
    }
    assert!(tip_shown(&ui, "Fuel: 12"), "the count starts again");
    run(
        &mut ui,
        &pointer(Vec2::new(5.0, 20.0), Press::PRESSED),
        gauges,
    );
    assert!(!tip_shown(&ui, "Fuel: 12"), "a held click hides it");
}

#[test]
fn a_tooltip_shows_for_the_focus_and_the_pointer_s_widget_wins() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), gauges);
    run(&mut ui, &keys(|input| input.down = Press::PRESSED), gauges);
    for _ in 1..TOOLTIP_DELAY {
        run(&mut ui, &input(), gauges);
    }
    assert_eq!(ui.focused(), Some(UiId::ROOT.with("c").with("Hull")));
    assert!(tip_shown(&ui, "Hull: 80"));
    // The pointer rests on Fuel, which takes the focus, and then up gives
    // it back to Hull: the pointer's tooltip shows all along.
    let on_fuel = pointer(Vec2::new(5.0, 20.0), Press::NONE);
    run(&mut ui, &on_fuel, gauges);
    let up = UiInput {
        up: Press::PRESSED,
        ..on_fuel
    };
    run(&mut ui, &up, gauges);
    assert_eq!(ui.focused(), Some(UiId::ROOT.with("c").with("Hull")));
    for _ in 2..TOOLTIP_DELAY {
        run(&mut ui, &on_fuel, gauges);
    }
    assert!(tip_shown(&ui, "Fuel: 12"));
    assert!(!tip_shown(&ui, "Hull: 80"));
}

#[test]
fn a_tooltip_goes_above_where_there_is_no_room_below_and_stays_inside_the_ui() {
    let mut ui = Ui::new();
    let corner = |pass: &mut UiPass<'_>| {
        pass.open(
            pass.id("c"),
            Container::column().anchored(Anchor::point(Vec2::new(300.0, 166.0), Vec2::ZERO)),
        );
        pass.button("Hull");
        pass.tooltip("Hull: 80");
        pass.close();
    };
    let on_hull = pointer(Vec2::new(305.0, 170.0), Press::NONE);
    for _ in 0..TOOLTIP_DELAY {
        run(&mut ui, &on_hull, corner);
    }
    // 38 by 14, above the button at y 166, and back from the right edge.
    assert!(boxes(&ui).contains(&(rect(282.0, 150.0, 38.0, 14.0), colors().panel)));
    assert!(texts(&ui).contains(&(Vec2::new(285.0, 153.0), "Hull: 80".into())));
}

/// A button, and while `asking`, a modal window of two buttons, 18 and 14
/// wide, in the middle of the UI: whether the button was activated, and the
/// answer.
fn quit(pass: &mut UiPass<'_>, asking: bool) -> (bool, Option<bool>) {
    let quit = pass.button("Quit");
    let mut answer = None;
    if asking {
        pass.modal(pass.id("ask"), Container::column());
        if pass.button("Yes") {
            answer = Some(true);
        }
        if pass.button("No") {
            answer = Some(false);
        }
        pass.close();
    }
    (quit, answer)
}

fn ask() -> UiId {
    UiId::ROOT.with("ask")
}

#[test]
fn a_modal_holds_the_focus_and_the_pointer_while_it_shows() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| quit(pass, false));
    run(&mut ui, &input(), |pass| quit(pass, true));
    assert_eq!(ui.scope(), ask());
    assert_eq!(ui.focused(), Some(ask().with("Yes")));
    let on_quit = Vec2::new(5.0, 5.0);
    run(&mut ui, &pointer(on_quit, Press::PRESSED), |pass| {
        quit(pass, true)
    });
    let clicked = run(&mut ui, &pointer(on_quit, Press::RELEASED), |pass| {
        quit(pass, true)
    });
    assert_eq!(clicked, (false, None), "the click outside reaches nothing");
    assert_eq!(ui.focused(), Some(ask().with("Yes")));
    let down = keys(|input| input.down = Press::PRESSED);
    run(&mut ui, &down, |pass| quit(pass, true));
    assert_eq!(ui.focused(), Some(ask().with("No")));
    run(&mut ui, &down, |pass| quit(pass, true));
    assert_eq!(
        ui.focused(),
        Some(ask().with("Yes")),
        "the keys go round the modal's widgets alone"
    );
    let confirm = keys(|input| input.confirm = Press::PRESSED);
    assert_eq!(
        run(&mut ui, &confirm, |pass| quit(pass, true)),
        (false, Some(true))
    );

    run(&mut ui, &input(), |pass| quit(pass, false));
    assert_eq!(ui.scope(), UiId::ROOT, "the modal let go");
    run(&mut ui, &pointer(on_quit, Press::PRESSED), |pass| {
        quit(pass, false)
    });
    let clicked = run(&mut ui, &pointer(on_quit, Press::RELEASED), |pass| {
        quit(pass, false)
    });
    assert_eq!(clicked, (true, None));
}

#[test]
fn a_modal_draws_over_a_shade_of_the_whole_ui() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| quit(pass, true));
    run(&mut ui, &input(), |pass| quit(pass, true));
    // The column is 18 by 28, in the middle of 320 by 180.
    assert_eq!(
        boxes(&ui),
        [
            (rect(0.0, 0.0, 22.0, 14.0), colors().widget),
            (rect(0.0, 0.0, 320.0, 180.0), colors().shade),
            (rect(151.0, 76.0, 18.0, 28.0), colors().panel),
            (rect(151.0, 76.0, 18.0, 14.0), colors().focus),
            (rect(151.0, 76.0, FOCUS_BAR, 14.0), colors().accent),
            (rect(151.0, 90.0, 14.0, 14.0), colors().widget),
        ]
    );
}

#[test]
fn back_reaches_the_game_while_a_modal_shows() {
    let mut ui = Ui::new();
    run(&mut ui, &input(), |pass| quit(pass, true));
    let back = keys(|input| input.back = Press::PRESSED);
    assert!(run(&mut ui, &back, |pass| {
        quit(pass, true);
        pass.back()
    }));
}

/// Two buttons of 22 by 14 in a column, at y 0 and 14; the first has a
/// context menu of two rows, 34 by 32 with its padding of 2.
fn ships(pass: &mut UiPass<'_>, at: Vec2) -> (Option<usize>, bool) {
    pass.open(
        pass.id("c"),
        Container::column().anchored(Anchor::point(at, Vec2::ZERO)),
    );
    pass.button("Hull");
    let chosen = pass.context_menu(["Repair", "Scrap"]);
    let fuel = pass.button("Fuel");
    pass.close();
    (chosen, fuel)
}

fn hull() -> UiId {
    UiId::ROOT.with("c").with("Hull")
}

fn menu() -> UiId {
    hull().with("#menu")
}

fn menu_press(at: Option<Vec2>) -> UiInput<'static> {
    UiInput {
        pointer: at,
        menu: Press::PRESSED,
        ..input()
    }
}

#[test]
fn the_menu_press_opens_a_context_menu_that_returns_the_row_chosen() {
    let mut ui = Ui::new();
    let at = Vec2::ZERO;
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(&mut ui, &menu_press(Some(Vec2::new(5.0, 5.0))), |pass| {
        ships(pass, at)
    });
    assert_eq!(ui.scope(), menu());
    assert_eq!(ui.focused(), Some(menu().with(0_usize)));
    run(&mut ui, &input(), |pass| ships(pass, at));
    assert_eq!(ui.layout().rect(menu()), Some(rect(5.0, 5.0, 34.0, 32.0)));
    run(
        &mut ui,
        &keys(|input| input.down = Press::PRESSED),
        |pass| ships(pass, at),
    );
    assert_eq!(ui.focused(), Some(menu().with(1_usize)));
    let confirm = keys(|input| input.confirm = Press::PRESSED);
    assert_eq!(
        run(&mut ui, &confirm, |pass| ships(pass, at)),
        (Some(1), false)
    );
    assert_eq!(ui.scope(), UiId::ROOT);
    assert_eq!(ui.focused(), Some(hull()), "the focus is back where it was");
    run(&mut ui, &input(), |pass| ships(pass, at));
    assert_eq!(ui.layout().rect(menu()), None, "the menu closed");
}

#[test]
fn a_context_menu_opens_below_a_focused_widget_and_stays_inside_the_ui() {
    let mut ui = Ui::new();
    let at = Vec2::ZERO;
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(
        &mut ui,
        &keys(|input| input.down = Press::PRESSED),
        |pass| ships(pass, at),
    );
    run(&mut ui, &menu_press(None), |pass| ships(pass, at));
    run(&mut ui, &input(), |pass| ships(pass, at));
    assert_eq!(ui.layout().rect(menu()), Some(rect(0.0, 14.0, 34.0, 32.0)));

    let mut ui = Ui::new();
    let at = Vec2::new(290.0, 160.0);
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(
        &mut ui,
        &menu_press(Some(Vec2::new(300.0, 165.0))),
        |pass| ships(pass, at),
    );
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(&mut ui, &input(), |pass| ships(pass, at));
    assert_eq!(
        ui.layout().rect(menu()),
        Some(rect(286.0, 148.0, 34.0, 32.0))
    );
}

#[test]
fn a_context_menu_closes_on_back_the_menu_press_a_click_outside_or_unshown() {
    let back = keys(|input| input.back = Press::PRESSED);
    let outside = pointer(Vec2::new(200.0, 100.0), Press::PRESSED);
    for (closer, name) in [
        (back, "back"),
        (menu_press(None), "the menu press"),
        (outside, "a click outside"),
    ] {
        let mut ui = Ui::new();
        let at = Vec2::ZERO;
        run(&mut ui, &input(), |pass| ships(pass, at));
        run(&mut ui, &menu_press(Some(Vec2::new(5.0, 5.0))), |pass| {
            ships(pass, at)
        });
        let (chosen, backed) = run(&mut ui, &closer, |pass| (ships(pass, at).0, pass.back()));
        assert_eq!((chosen, backed), (None, false), "{name}");
        assert!(
            !texts(&ui).iter().any(|(_, text)| text == "Repair"),
            "{name}: not drawn in the pass it closes"
        );
        assert_eq!(ui.scope(), UiId::ROOT, "{name}");
        run(&mut ui, &input(), |pass| ships(pass, at));
        assert_eq!(ui.layout().rect(menu()), None, "{name}");
    }

    let mut ui = Ui::new();
    let at = Vec2::ZERO;
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(&mut ui, &menu_press(Some(Vec2::new(5.0, 5.0))), |pass| {
        ships(pass, at)
    });
    run(&mut ui, &input(), |pass| pass.button("Other"));
    assert_eq!(ui.scope(), UiId::ROOT, "a pass that does not show it");
    run(&mut ui, &input(), |pass| ships(pass, at));
    assert_eq!(ui.layout().rect(menu()), None);
}

#[test]
fn an_open_context_menu_holds_the_pointer() {
    let mut ui = Ui::new();
    let at = Vec2::ZERO;
    run(&mut ui, &input(), |pass| ships(pass, at));
    run(&mut ui, &menu_press(Some(Vec2::new(5.0, 5.0))), |pass| {
        ships(pass, at)
    });
    run(&mut ui, &input(), |pass| ships(pass, at));
    // Fuel, at y 14 to 28, is outside the menu at x 2.
    let on_fuel = Vec2::new(2.0, 20.0);
    run(&mut ui, &pointer(on_fuel, Press::PRESSED), |pass| {
        ships(pass, at)
    });
    assert_ne!(ui.focused(), Some(UiId::ROOT.with("c").with("Fuel")));
    let released = run(&mut ui, &pointer(on_fuel, Press::RELEASED), |pass| {
        ships(pass, at)
    });
    assert_eq!(released, (None, false), "the click closed the menu alone");
    // A click on a row chooses it.
    run(&mut ui, &menu_press(Some(Vec2::new(5.0, 5.0))), |pass| {
        ships(pass, at)
    });
    run(&mut ui, &input(), |pass| ships(pass, at));
    let on_scrap = Vec2::new(10.0, 25.0);
    run(&mut ui, &pointer(on_scrap, Press::PRESSED), |pass| {
        ships(pass, at)
    });
    let chosen = run(&mut ui, &pointer(on_scrap, Press::RELEASED), |pass| {
        ships(pass, at)
    });
    assert_eq!(chosen, (Some(1), false));
}
