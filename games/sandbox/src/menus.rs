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

//! The field's menus (roadmap M9.2, ADR-0076), made with the engine's menu
//! kit, `nadir::menu`, on the game states:
//!
//! - `Boot` goes on to `MainMenu`, whose page has Play, which loads the
//!   field (`Loading("field")`, then `InGame`), Settings and Quit. Once
//!   the field's slot has a save (`level.rs`), Play is New game, and
//!   Continue, above it, loads the save.
//! - Walking out through the field's gate wins: the game goes to
//!   `MainMenu`, which opens at the win page, whose one button goes on to
//!   the main page.
//! - In the game, the pause action (Escape, or the pad's Start) pauses it;
//!   so does the Pause button at the top-right, for the mouse, which shows
//!   while the pointer moves and hides once it has rested
//!   [`POINTER_REST_TICKS`]. The pause page has Resume, which the pause
//!   action and back do too, Settings, Main menu and Quit.
//! - Settings leads to Display (fullscreen and vsync, which the engine
//!   applies), Audio (each bus's volume) and Controls (each gameplay
//!   binding, rebound by the next press; `controls.rs`).
//!
//! Every page is used with the keys, a pad or the mouse alone: each has a
//! Back button besides the back action, and its last line says which keys
//! or buttons choose and go back, as the pad last used prints them
//! (`ButtonPrompts`). The settings live in the engine's resources,
//! `DisplaySettings`, `Volumes` and the `ActionMap`, so the engine keeps
//! them in its settings file from one run to the next (roadmap M9.3,
//! ADR-0077): the menus save nothing themselves.
//!
//! Their look, the font, colors, row height and gap, is a UI style file,
//! `assets/data/ui/menu.jsonc` (roadmap M16.4, ADR-0131), which they ask
//! for each frame: under `cargo dev`, an edit of it shows at once.
//!
//! The menus read their actions in ticks, so a recording replays a menu
//! used with the keys or a pad; the pointer is not recorded, so a click
//! does not replay.

use std::error::Error;
use std::fmt::Write as _;

use nadir::assets::Scope;
use nadir::input::{Device, Rebound};
use nadir::log::warn;
use nadir::menu::{Menu, MenuActions, MenuInput, MenuPage, MenuStyle};
use nadir::prelude::*;
use nadir::render::{Align, Font, TextDraw, UiScale, UiView};
use nadir::ui::UiStyle;
use nadir::{DisplaySettings, Quit, UiTheme, VirtualResolution, WindowSize};

use crate::controls::{self, Placed, ROWS};
use crate::{Act, FIELD_LEVEL, level};

/// The menus' actions, among the sandbox's.
pub(crate) const MENU_ACTIONS: MenuActions<Act> = MenuActions {
    up: Act::Up,
    down: Act::Down,
    left: Act::Left,
    right: Act::Right,
    confirm: Act::Confirm,
    back: Act::Back,
    click: Act::Click,
};

/// The menus' look, `assets/data/ui/menu.jsonc` cooked. It names their font,
/// `assets/fonts/menu.fnt` cooked (`make_font.py`), and its atlas, where the
/// white image the boxes are drawn of is too.
const THEME: &str = "data/ui/menu.kbj";

/// How long the pointer rests before the Pause button over the game hides:
/// 3 s of ticks.
pub(crate) const POINTER_REST_TICKS: u32 = 180;

/// The rows' top, on most pages and on the controls page, which has the
/// most rows.
const TOP: f32 = 48.0;
const CONTROLS_TOP: f32 = 12.0;

/// A page of the menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Main,
    Pause,
    Settings,
    Display,
    Audio,
    Controls,
    /// The win: every gem found, and out through the gate.
    Won,
}

impl Page {
    const COUNT: usize = 7;
}

/// What a page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Stay,
    /// A page further in, its focus on its first item.
    Open(Page),
    /// The page before, its focus where it was.
    Back(Page),
    Play,
    /// Loads the field's save.
    Continue,
    Resume,
    MainMenu,
    Quit,
    /// A rebinding of the row of [`ROWS`] at this index.
    Listen(usize),
    Defaults,
}

/// The styles the menus are drawn in, made of the one the theme gives.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Styles {
    /// The main menu's, whose backdrop hides what is behind.
    main: MenuStyle,
    /// The pause menu's, which lets the paused world show through.
    pause: MenuStyle,
    /// The Pause button's, at the top-right.
    button: MenuStyle,
}

impl Styles {
    fn of(style: &UiStyle) -> Self {
        let mut pause = MenuStyle::of(style);
        pause.top = TOP;
        let mut main = pause;
        main.colors.backdrop = Color::rgb(12, 16, 26);
        let mut button = pause;
        button.align = Align::Right;
        button.top = 4.0;
        button.width = 44.0;
        button.padding = 4.0;
        button.colors.backdrop = Color::TRANSPARENT;
        button.colors.panel = Color::TRANSPARENT;
        Self {
            main,
            pause,
            button,
        }
    }
}

/// The menus: their styles, each page's state, and the controls page's
/// rebinding.
pub(crate) struct Menus {
    /// The file their look is read from, and the styles it gave last.
    theme: Handle<UiTheme>,
    styles: Styles,
    /// The page shown, and the page Settings goes back to.
    pub(crate) page: Page,
    settings_from: Page,
    pub(crate) pages: [Menu; Page::COUNT],
    /// The Pause button over the game, and whether it shows.
    pub(crate) button: Menu,
    pub(crate) button_shown: bool,
    /// Where the pointer was, and the ticks it has rested there.
    pointer: Vec2,
    rest: u32,
    /// The row a rebinding listens for, and what the last one did.
    pub(crate) listening: Option<usize>,
    pub(crate) note: &'static str,
    /// Whether the field's slot had a save to continue as the main menu
    /// opened, or as a save or a load of it failed there.
    pub(crate) can_continue: bool,
    /// Whether the game was won, for the main menu to open at the win page:
    /// the level sets it as it goes there.
    pub(crate) won: bool,
    /// The pads' labels, unless they did not load.
    prompts: Option<Handle<ButtonPrompts>>,
    /// A row's value, written each tick.
    value: String,
}

/// Adds the menus to the field: their look, with its font and white image,
/// now, the pads' labels, and their systems.
///
/// # Errors
///
/// If the look, its font or its atlas cannot be loaded: it says to cook the
/// assets.
pub(crate) fn add(app: App) -> Result<App, Box<dyn Error>> {
    let menus = Menus::load(&app)?;
    Ok(app
        .insert_resource(menus)
        .on_enter(StateKind::Boot, "to_main_menu", to_main_menu)
        .on_enter(StateKind::MainMenu, "open_main_menu", open_main_menu)
        .on_enter(StateKind::Paused, "open_pause_menu", open_pause_menu)
        .add_fixed_system_in_with(
            StateKind::MainMenu,
            FixedStage::Gameplay,
            "main_menu",
            run_menus,
            run_menus_access(),
        )
        .add_fixed_system_in_with(
            StateKind::Paused,
            FixedStage::Gameplay,
            "pause_menu",
            run_menus,
            run_menus_access(),
        )
        .add_fixed_system_in_with(
            StateKind::InGame,
            FixedStage::Gameplay,
            "pause",
            pause,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads_resource::<Input>()
                .reads_resource::<WindowSize>()
                .reads_resource::<VirtualResolution>()
                .writes_resource::<Menus>()
                .writes_resource::<StateMachine>(),
        )
        .add_frame_system_with(
            FrameStage::Ui,
            "menu_look",
            follow_theme,
            Access::new()
                .reads_resource::<AssetServer>()
                .writes_resource::<Menus>(),
        )
        .add_frame_system_in_with(
            StateKind::MainMenu,
            FrameStage::Ui,
            "draw_main_menu",
            draw_menus,
            draw_access(),
        )
        .add_frame_system_in_with(
            StateKind::Paused,
            FrameStage::Ui,
            "draw_pause_menu",
            draw_menus,
            draw_access(),
        )
        .add_frame_system_in_with(
            StateKind::InGame,
            FrameStage::Ui,
            "draw_pause_button",
            draw_pause_button,
            draw_access(),
        )
        .add_frame_system_in_with(
            StateKind::Loading,
            FrameStage::Ui,
            "loading_screen",
            loading_screen,
            draw_access().reads_resource::<VirtualResolution>(),
        ))
}

/// What [`run_menus`] reads and writes, on whichever page.
fn run_menus_access() -> Access {
    Access::new()
        .reads_resource::<ActionState<Act>>()
        .reads_resource::<WindowSize>()
        .reads_resource::<VirtualResolution>()
        .reads_resource::<Gamepads>()
        .reads_resource::<AssetServer>()
        .reads_events::<SaveEvent>()
        .writes_resource::<Menus>()
        .writes_resource::<StateMachine>()
        .writes_resource::<Input>()
        .writes_resource::<ActionMap<Act>>()
        .writes_resource::<Saves>()
        .writes_resource::<DisplaySettings>()
        .writes_resource::<Volumes>()
        .writes_resource::<Quit>()
}

/// What each system that draws the menus reads and writes.
fn draw_access() -> Access {
    Access::new()
        .reads_resource::<Menus>()
        .writes_resource::<RenderFrame>()
}

impl Menus {
    /// Loads the look, with its font, atlas and page, and the pads' labels,
    /// which may fail with a warning.
    fn load(app: &App) -> Result<Self, Box<dyn Error>> {
        let cook = "run `cargo xtask cook` to cook `assets/` into `target/cooked`";
        let mut server = app.world().resource_mut::<AssetServer>();
        let mut ctx = FinalizeCtx::new();
        let theme =
            UiTheme::load_now_in(&mut server, THEME, Scope::Global, &mut ctx).map_err(|error| {
                format!("the menus' look, `{THEME}`, cannot be loaded: {error}; {cook}")
            })?;
        let styles = server
            .get(theme)
            .and_then(|theme| theme.style(&server))
            .map(|style| Styles::of(&style))
            .ok_or("the menus' look did not load")?;
        let prompts = match server.load_now::<ButtonPrompts>(ButtonPrompts::PATH, &mut ctx) {
            Ok(prompts) => Some(prompts),
            Err(error) => {
                warn!(
                    "the pads' labels, `{}`, cannot be loaded: {error}; the menus name the pads' \
                     buttons as the engine does",
                    ButtonPrompts::PATH
                );
                None
            }
        };
        Ok(Self {
            theme,
            styles,
            page: Page::Main,
            settings_from: Page::Main,
            pages: Default::default(),
            button: Menu::new(),
            button_shown: false,
            pointer: Vec2::ZERO,
            rest: POINTER_REST_TICKS,
            listening: None,
            note: "",
            can_continue: false,
            won: false,
            prompts,
            value: String::new(),
        })
    }

    /// The menus' font, which the field's HUD writes in too.
    pub(crate) fn font(&self) -> Handle<Font> {
        self.styles.main.font
    }

    /// The style a state's page is drawn in, its rows' top that of `page`.
    fn style(&self, main: bool, page: Page) -> MenuStyle {
        let mut style = if main {
            self.styles.main
        } else {
            self.styles.pause
        };
        if page == Page::Controls {
            style.top = CONTROLS_TOP;
        }
        style
    }
}

/// The menus' look, as its file has it now: under `dev` it may have
/// changed, and while it cannot be drawn, the last one stays.
fn follow_theme(world: &World, _frame: &Frame) {
    let mut menus = world.resource_mut::<Menus>();
    let server = world.resource::<AssetServer>();
    let theme = server.get(menus.theme);
    if let Some(style) = theme.and_then(|theme| theme.style(&server)) {
        menus.styles = Styles::of(&style);
    }
}

/// `Boot` goes on to the main menu: the game's assets were loaded at
/// setup.
fn to_main_menu(world: &World, _transition: &Transition) {
    world
        .resource_mut::<StateMachine>()
        .set(GameState::MainMenu);
}

/// The main menu opens at its first page, or at the win page after a win,
/// its first item focused, with no rebinding, and Continue offered if the
/// field's slot has a save: asked here, as the menu opens, so that its
/// ticks ask the disk nothing.
fn open_main_menu(world: &World, _transition: &Transition) {
    let mut menus = world.resource_mut::<Menus>();
    menus.page = if std::mem::take(&mut menus.won) {
        Page::Won
    } else {
        Page::Main
    };
    menus.pages[Page::Main as usize].reset();
    menus.pages[Page::Won as usize].reset();
    menus.can_continue = world.resource::<Saves>().exists(level::SLOT);
    stop_listening(world, &mut menus);
}

/// The pause menu opens at its first page, Resume focused.
fn open_pause_menu(world: &World, _transition: &Transition) {
    let mut menus = world.resource_mut::<Menus>();
    menus.page = Page::Pause;
    menus.pages[Page::Pause as usize].reset();
    stop_listening(world, &mut menus);
}

fn stop_listening(world: &World, menus: &mut Menus) {
    if menus.listening.take().is_some() {
        world.resource_mut::<Input>().cancel_rebind();
    }
    menus.note = "";
}

/// In the game: pauses on the pause action, or a click of the Pause
/// button, which shows while the pointer moves.
fn pause(world: &World, _tick: &Tick) {
    let mut menus = world.resource_mut::<Menus>();
    let menus = &mut *menus;
    let pointer = world.resource::<Input>().pointer();
    if pointer == menus.pointer {
        menus.rest = menus.rest.saturating_add(1);
    } else {
        menus.pointer = pointer;
        menus.rest = 0;
    }
    let style = menus.styles.button;
    let input = MenuInput::read(world, &MENU_ACTIONS, style.scale).pointer_only();
    menus.button_shown = input.pointer.is_some() && menus.rest < POINTER_REST_TICKS;
    let clicked = menus.button_shown && menus.button.begin(&input, &style).button("Pause");
    if clicked
        || world
            .resource::<ActionState<Act>>()
            .just_pressed(Act::Pause)
    {
        world.resource_mut::<StateMachine>().set(GameState::Paused);
    }
}

/// The main menu's or the pause menu's page, for this tick: reads the
/// menus' actions, takes what a rebinding heard, runs the page shown, and
/// does what it asks.
fn run_menus(world: &World, _tick: &Tick) {
    let main = world.resource::<StateMachine>().is(StateKind::MainMenu);
    let mut menus = world.resource_mut::<Menus>();
    let menus = &mut *menus;
    let style = menus.style(main, menus.page);
    let mut input = MenuInput::read(world, &MENU_ACTIONS, style.scale);
    // While a rebinding listens, and in the tick it hears, the page acts on
    // no press: the press is the binding's.
    if let Some(row) = menus.listening {
        input = input.quiet();
        heard(world, menus, row);
    }
    let pause_pressed = world
        .resource::<ActionState<Act>>()
        .just_pressed(Act::Pause);
    let Menus {
        page,
        settings_from,
        pages,
        listening,
        note,
        can_continue,
        value,
        prompts,
        ..
    } = menus;
    // A Continue whose save did not load leaves the game here, and the last
    // play's save can fail to be written once the game is here.
    if main {
        for event in world.resource::<Events<SaveEvent>>().tick_events() {
            *note = match event {
                SaveEvent::LoadFailed { .. } => "The save could not be loaded",
                SaveEvent::SaveFailed { .. } => "The save could not be written",
                _ => continue,
            };
            *can_continue = world.resource::<Saves>().exists(level::SLOT);
        }
    }
    let mut menu = pages[*page as usize].begin(&input, &style);
    let go = match *page {
        Page::Main => main_page(&mut menu, *can_continue),
        Page::Won => won_page(&mut menu),
        Page::Pause => pause_page(&mut menu, pause_pressed && listening.is_none()),
        Page::Settings => settings_page(&mut menu, *settings_from),
        Page::Display => display_page(&mut menu, &mut world.resource_mut::<DisplaySettings>()),
        Page::Audio => audio_page(&mut menu, &mut world.resource_mut::<Volumes>()),
        Page::Controls => {
            let server = world.resource::<AssetServer>();
            let prompts = prompts.and_then(|prompts| server.get(prompts));
            let family = pad_family(world);
            let map = world.resource::<ActionMap<Act>>();
            controls_page(&mut menu, &map, *listening, (prompts, family), value)
        }
    };
    // The last line: what the last rebinding did, if it said, or else the
    // hint. The controls page has no room for a row of space before it.
    if note.is_empty() {
        hint(world, *prompts, value);
    } else {
        value.clear();
        value.push_str(note);
    }
    if *page != Page::Controls {
        menu.space();
    }
    menu.text(value);
    drop(menu);
    match go {
        Go::Stay => {}
        Go::Open(next) => {
            if next == Page::Settings {
                *settings_from = *page;
            }
            *note = "";
            *page = next;
            pages[next as usize].reset();
        }
        Go::Back(to) => {
            *note = "";
            *page = to;
        }
        Go::Play => world
            .resource_mut::<StateMachine>()
            .set(GameState::Loading(LevelId::new(FIELD_LEVEL))),
        Go::Continue => world.resource_mut::<Saves>().load(level::SLOT),
        Go::Resume => world.resource_mut::<StateMachine>().set(GameState::InGame),
        Go::MainMenu => world
            .resource_mut::<StateMachine>()
            .set(GameState::MainMenu),
        Go::Quit => world.resource_mut::<Quit>().request(),
        Go::Listen(row) => {
            let kind = ROWS[row].1.listens_for();
            world.resource_mut::<Input>().begin_rebind(kind);
            *listening = Some(row);
            *note = "Press a key or a button: Escape or a click cancels";
        }
        Go::Defaults => {
            *world.resource_mut::<ActionMap<Act>>() =
                crate::actions().expect("the sandbox's bindings fit");
            *note = "The controls are back to the defaults";
        }
    }
}

/// Takes what the rebinding of `row` heard, if it heard: places the
/// binding, and says what it did. A click of the left mouse button, the
/// menus' click, cancels, as Escape does.
fn heard(world: &World, menus: &mut Menus, row: usize) {
    let mut input = world.resource_mut::<Input>();
    let Some(rebound) = input.rebound() else {
        if !input.is_rebinding() {
            menus.listening = None;
        }
        return;
    };
    menus.listening = None;
    let binding = match rebound {
        Rebound::Canceled | Rebound::Bound(Binding::MouseButton(MouseButton::Left)) => {
            menus.note = "Canceled";
            return;
        }
        Rebound::Bound(binding) => binding,
    };
    let mut map = world.resource_mut::<ActionMap<Act>>();
    menus.note = match controls::rebind(&mut map, ROWS[row].1, binding) {
        Placed::Bound | Placed::Same => "",
        Placed::Swapped(_) => "Swapped with the row that had it",
        Placed::Taken(_) => "Taken by a row that cannot swap: unchanged",
        Placed::KeysOnly => "A key moves: unchanged",
    };
}

/// The family of the pad last used, or of the first pad connected, for
/// its labels: an Xbox pad's where there is none.
fn pad_family(world: &World) -> GamepadFamily {
    let gamepads = world.resource::<Gamepads>();
    let active = match world.resource::<Input>().active_device() {
        Device::Gamepad(id) => gamepads.family(id),
        _ => None,
    };
    active
        .or_else(|| gamepads.iter().next().map(|(_, family)| family))
        .unwrap_or(GamepadFamily::Xbox)
}

/// Writes the last line of each page into `out`: which keys or buttons
/// choose and go back, as the device last used names them.
fn hint(world: &World, prompts: Option<Handle<ButtonPrompts>>, out: &mut String) {
    out.clear();
    // Writing to a `String` cannot fail.
    let Device::Gamepad(id) = world.resource::<Input>().active_device() else {
        let _ = write!(out, "Enter: choose   Escape: back");
        return;
    };
    let family = world
        .resource::<Gamepads>()
        .family(id)
        .unwrap_or(GamepadFamily::Other);
    let server = world.resource::<AssetServer>();
    let _ = match prompts.and_then(|prompts| server.get(prompts)) {
        Some(prompts) => write!(
            out,
            "{}: choose   {}: back",
            prompts.button(family, GamepadButton::A),
            prompts.button(family, GamepadButton::B)
        ),
        None => write!(out, "A: choose   B: back"),
    };
}

/// The main page: Play, or Continue and New game when the field's slot
/// has a save (`can_continue`); Settings; and Quit.
fn main_page(menu: &mut MenuPage<'_>, can_continue: bool) -> Go {
    menu.title("Sandbox");
    menu.text("A walk in a field");
    menu.space();
    let mut go = Go::Stay;
    if can_continue && menu.button("Continue") {
        go = Go::Continue;
    }
    if menu.button(if can_continue { "New game" } else { "Play" }) {
        go = Go::Play;
    }
    if menu.button("Settings") {
        go = Go::Open(Page::Settings);
    }
    if menu.button("Quit") {
        go = Go::Quit;
    }
    go
}

/// The win page, which goes on, or back, to the main page.
fn won_page(menu: &mut MenuPage<'_>) -> Go {
    menu.title("You win");
    menu.text("Every gem found, and out through the gate");
    menu.space();
    let mut go = if menu.back() {
        Go::Back(Page::Main)
    } else {
        Go::Stay
    };
    if menu.button("Main menu") {
        go = Go::Back(Page::Main);
    }
    go
}

/// The pause page: `resume` when the pause action was pressed again.
fn pause_page(menu: &mut MenuPage<'_>, resume: bool) -> Go {
    menu.title("Paused");
    menu.space();
    let mut go = if resume || menu.back() {
        Go::Resume
    } else {
        Go::Stay
    };
    if menu.button("Resume") {
        go = Go::Resume;
    }
    if menu.button("Settings") {
        go = Go::Open(Page::Settings);
    }
    if menu.button("Main menu") {
        go = Go::MainMenu;
    }
    if menu.button("Quit") {
        go = Go::Quit;
    }
    go
}

fn settings_page(menu: &mut MenuPage<'_>, from: Page) -> Go {
    menu.title("Settings");
    menu.space();
    let mut go = if menu.back() {
        Go::Back(from)
    } else {
        Go::Stay
    };
    for (label, page) in [
        ("Display", Page::Display),
        ("Audio", Page::Audio),
        ("Controls", Page::Controls),
    ] {
        if menu.button(label) {
            go = Go::Open(page);
        }
    }
    if menu.button("Back") {
        go = Go::Back(from);
    }
    go
}

/// Fullscreen and vsync, which the engine applies after the frame.
fn display_page(menu: &mut MenuPage<'_>, display: &mut DisplaySettings) -> Go {
    menu.title("Display");
    menu.space();
    let mut go = if menu.back() {
        Go::Back(Page::Settings)
    } else {
        Go::Stay
    };
    menu.toggle("Fullscreen", &mut display.fullscreen);
    menu.toggle("Vsync", &mut display.vsync);
    if menu.button("Back") {
        go = Go::Back(Page::Settings);
    }
    go
}

/// Each bus's volume, in tens of percent: the engine moves the bus to a
/// change after the frame, over 50 ms.
fn audio_page(menu: &mut MenuPage<'_>, volumes: &mut Volumes) -> Go {
    menu.title("Audio");
    menu.space();
    let mut go = if menu.back() {
        Go::Back(Page::Settings)
    } else {
        Go::Stay
    };
    for (label, bus) in [
        ("Music", Bus::Music),
        ("Effects", Bus::Sfx),
        ("Interface", Bus::Ui),
        ("Ambience", Bus::Ambience),
    ] {
        let mut percent = i32::from(volumes.get(bus));
        if menu.slider(label, &mut percent, 0, 100, 10) {
            volumes.set(bus, u8::try_from(percent).unwrap_or(100));
        }
    }
    if menu.button("Back") {
        go = Go::Back(Page::Settings);
    }
    go
}

/// Each row of [`ROWS`] with its binding, or "Press..." while it listens;
/// Defaults; and Back. Its last line says what the last rebinding did.
fn controls_page(
    menu: &mut MenuPage<'_>,
    map: &ActionMap<Act>,
    listening: Option<usize>,
    (prompts, family): (Option<&ButtonPrompts>, GamepadFamily),
    value: &mut String,
) -> Go {
    menu.title("Controls");
    let mut go = if menu.back() {
        Go::Back(Page::Settings)
    } else {
        Go::Stay
    };
    for (row, &(label, place)) in ROWS.iter().enumerate() {
        value.clear();
        if listening == Some(row) {
            value.push_str("Press...");
        } else {
            controls::name(place.get(map), prompts, family, value);
        }
        if menu.binding(label, value) {
            go = Go::Listen(row);
        }
    }
    if menu.button("Defaults") {
        go = Go::Defaults;
    }
    if menu.button("Back") {
        go = Go::Back(Page::Settings);
    }
    go
}

/// Draws the page shown, over the world: the main menu hides it, the pause
/// menu darkens it.
fn draw_menus(world: &World, _frame: &Frame) {
    let main = world.resource::<StateMachine>().is(StateKind::MainMenu);
    let menus = world.resource::<Menus>();
    let style = menus.style(main, menus.page);
    let mut out = world.resource_mut::<RenderFrame>();
    menus.pages[menus.page as usize].draw(&mut out.ui, &style);
}

/// Draws the Pause button over the game while it shows.
fn draw_pause_button(world: &World, _frame: &Frame) {
    let menus = world.resource::<Menus>();
    if menus.button_shown {
        let mut out = world.resource_mut::<RenderFrame>();
        menus.button.draw(&mut out.ui, &menus.styles.button);
    }
}

/// The loading screen: a line in the middle of a dark screen.
fn loading_screen(world: &World, _frame: &Frame) {
    let menus = world.resource::<Menus>();
    let style = menus.styles.main;
    let mut out = world.resource_mut::<RenderFrame>();
    out.clear = style.colors.backdrop;
    out.ui.set_view(UiView::new(UiScale::Pixel(1)));
    let size = world.resource::<VirtualResolution>().0.as_vec2();
    let mut text = TextDraw::new(style.font, size * 0.5);
    text.pivot = Vec2::splat(0.5);
    text.color = style.colors.dim;
    out.ui.text(text, "Loading the field...");
}

#[cfg(test)]
mod tests;
