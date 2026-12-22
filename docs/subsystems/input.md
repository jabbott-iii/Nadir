# Subsystem: `nadir-input`

Turns platform events into per-tick **action state**. Gameplay code never
reads keys or buttons directly.

Built so far: keyboard and mouse bindings, latching, text mode, rebind
conflict detection, and replays (M3.1); a UI's events, typed text
(`Event::Text`) among them, and capture of the keyboard or the mouse
(M7.9, ADR-0057); gamepad bindings, deadzones, the pads held back in the
background, and the active device (M8.4, ADR-0073). Button prompts for each
family of pad are the facade's: its `Gamepads` resource keeps each pad's
family, and its `ButtonPrompts` asset each family's labels (M8.5,
ADR-0074). Rebinding, where the next press becomes a binding, is
`Input::begin_rebind` (M9.2, ADR-0076), which the facade's menu kit and the
sandbox's controls menu use. Replays of format version 2 also hold each
tick's player commands: the changes the player asks for through a game's
UI, which the pointer and typed text, not being actions, would not replay
(M16.3, ADR-0130).

## Layers

1. **Device state.** Fed by `platform::Event` through `Input::handle`:
   - keyboard: a `Key` → down set
   - mouse: position, buttons, wheel accumulator
   - gamepads: buttons and raw axes per `GamepadId`, merged into codes
     that are down while any pad has them down (below)
2. **Edge accumulation.** Between ticks, every change to a key or button is
   kept in order.
3. **Latch per fixed tick.** `Input::latch(&map, &mut state)` produces the
   `ActionState` for the tick and starts the next one.
4. **Action map.** The latch reads the changes through the current bindings
   of an `ActionMap`.

## Edge latching (why it matters)

At 144 Hz rendering and a 60 Hz simulation, a quick tap can go down and back
up between two ticks. If you only sample the "is down" state at tick time,
the tap is lost. So each button tracks:

```rust
struct ButtonTrack { down: bool, presses: u16, releases: u16 }
// at latch:
//   just_pressed  = presses  > 0
//   just_released = releases > 0
//   held          = down || just_pressed      // a tap still counts as held for one tick
//   presses = 0; releases = 0
```

As built, the latch keeps the changes themselves rather than counts, because
counts per button lose their order:

- For each action, it starts from the keys and buttons that were down at the
  last latch, and takes the changes in order.
- The action is just pressed when it goes from none of its bound inputs down
  to some, and just released when it goes from some to none. Held is as
  above.
- With one binding, this is exactly the `ButtonTrack` above, and a property
  test checks it against that model.
- With several, the action goes down when the first input goes down and up
  when the last goes up. Clicking a second binding while the first is held
  is no new press, and rolling from one bound key to another is neither a
  press nor a release.
- Key repeats are ignored, and so are a press of a key that is down and a
  release of one that is up.
- Bindings changed between two latches apply to the whole tick. A key bound
  while it is held reads as held, with no edge, as latching the device state
  through the new bindings gives.
- If the changes are never latched, they stop at 1024. Then the oldest half
  is folded into the starting state, and its edges are lost.
- Call `latch` once a tick, with one map: it starts the next tick. A second
  reader, such as one that runs per frame, needs an `Input` of its own, fed
  the same events.

Focus loss resets every track (`down = false`), using the platform's
synthetic releases. `Input` also releases anything still down on
`Focused(false)`. The pads, which the platform reads in the background
too, are held back from every action instead, until `Focused(true)`: what
they hold then, and what is pressed in the background, stays hidden until
it is let go, so getting the focus back presses nothing (SDL's default;
ADR-0073).

## Actions

```rust
pub enum ActionKind { Button, Axis1, Axis2 }

pub trait ActionSet: Copy + Eq + Debug + 'static {
    const ALL: &'static [Self];           // in index order
    fn index(self) -> usize;              // position in ALL
    fn name(self) -> &'static str;        // for settings files and replays
    fn kind(self) -> ActionKind;
    fn ui_allowed(self) -> bool { false } // stays live in text mode
    fn from_name(name: &str) -> Option<Self>;   // provided
}

pub struct ActionMap<A> { /* SLOTS = 4 bindings per action */ }
impl<A: ActionSet> ActionMap<A> {
    pub fn new() -> Result<Self, InputError>;   // checks the set's rules
    pub fn bind(&mut self, a: A, slot: usize, b: Binding) -> Result<Option<Binding>, InputError>;
    pub fn unbind(&mut self, a: A, slot: usize) -> Option<Binding>;
    pub fn bindings(&self, a: A) -> &[Option<Binding>; SLOTS];
    pub fn conflict(&self, a: A, slot: usize, b: &Binding) -> Option<(A, usize)>;
}

pub enum Binding {
    Key(Key),
    MouseButton(MouseButton),
    KeyComposite2 { up: Key, down: Key, left: Key, right: Key },   // WASD -> Axis2, normalized
    PadButton(GamepadButton),                         // as a key
    PadAxis { axis: GamepadAxis, sign: AxisSign },    // half an axis: a Button or an Axis1
    PadStick(Stick),                                  // Axis2, with a radial deadzone
}

pub struct ActionState<A> { /* per action: held, just_pressed, just_released, value */ }
impl<A: ActionSet> ActionState<A> {
    pub fn pressed(&self, a: A) -> bool;
    pub fn just_pressed(&self, a: A) -> bool;
    pub fn just_released(&self, a: A) -> bool;
    pub fn value(&self, a: A) -> f32;             // Axis1, 0..1 for buttons; an Axis2's length
    pub fn axis2(&self, a: A) -> Vec2;            // length ≤ 1
}
```

- **The game defines actions** as an enum implementing `ActionSet`.
  - The name, kind and `ui_allowed` of an action belong to the code, so
    they are on the trait.
  - Bindings are data, in the `ActionMap`. A game binds its defaults in
    code, and the facade's settings file keeps the player's (roadmap task
    M9.3, ADR-0077; "Rebinding and settings", below). A table of defaults
    in a data file, which a crate that can read JSON would load (`input`
    depends on `core` and `platform` only), is not built.
- **Bindings and kinds:** a key, mouse button or pad button drives a
  `Button` or an `Axis1`, which it holds at 1. A half of a pad's axis drives
  a `Button` or an `Axis1` too. A composite or a pad's stick drives an
  `Axis2`. Anything else is refused, and so is a trigger's negative half,
  which never moves (`BindErrorKind::NoNegativeHalf`).
- **Every pad as one:** the game is single-player, so a pad binding reads
  every connected pad. A button is down while any pad holds it, a half of
  an axis is the largest any pad gives, and a stick is the one pushed
  furthest.
- **Slots:** each action has four slots, so that the columns of a controls
  menu keep their places.
- **Values:**
  - A `Button` is 1 while held, whatever drives it. An `Axis1` is 1 while a
    key or button holds it, down or tapped; otherwise it is the largest of
    its halves of axes at the latch, after their deadzones.
  - An `Axis2` is the sum of its composites' directions and its sticks'
    directions at the latch, scaled down to length 1 if it is longer. +Y is
    down, for the pad's axes too.
  - A stick or trigger moved and let go between two ticks is held for that
    tick, with a value of 0: its value is the one at the latch.
  - In a composite, a key counts while it is down, or for the tick in
    which it was tapped. So an `Axis2` can have a direction in a tick in
    which it is just released and not held: W held, then D tapped while W
    goes up, moves along D for that tick.
  - Values are stored as `i16` steps of 1/32767, rounded toward zero. A
    direction is shortened by a step if rounding left it longer than 1.
    Replays store the same steps, so a replayed state equals the live one.
- **Gamepad deadzones** (`Deadzones`, on `Input`; ADR-0073): a deadzone is
  the part of a stick's or trigger's travel that reads as 0, so that a stick
  at rest, rarely at exactly 0, does not move anything.
  - Sticks: radial (judged by the distance from the center, so a diagonal
    is cut no more than a straight push), inner 0.2 and outer 0.95, the
    length between rescaled to 0..1. The outer edge is there because real
    sticks stop short: M8.1's wired Xbox pad reached -0.97 up.
  - Triggers: 0 up to 0.1, then rescaled to 0..1.
  - A half of an axis's value is its stick's direction's x or y after the
    radial deadzone, or the trigger's value.
  - Bound to a `Button`, a half of an axis presses at 0.5 and lets go below
    0.4, so that a value that hovers at the press point does not flicker.
  - `Input::set_deadzones` sets them, and refuses a set out of order or
    range (`InputError::Deadzones`). The facade's settings file sets them
    as the game starts (M9.3, ADR-0077), one set for every pad, since the
    game is single-player. A set from the file that breaks these rules
    keeps the defaults, with a warning.
- **The pads' codes:** latching works on presses and releases, so a pad's
  button, each half of an axis past the press point, each half past its
  deadzone, and each stick out of its deadzone are codes in the change log,
  down while any pad has them down. A tap between two ticks, several
  bindings of one action, text mode and the bound on changes work for pads
  as they do for keys.
- **Active device** (`Input::active_device`, `Device`): the keyboard and
  mouse after a key's or mouse button's press or a turn of the wheel, but
  not after a pointer move, so a nudge of the mouse does not flip the
  prompts; a pad after its button's press or its stick or trigger moved
  past its deadzone, while the window has the focus; the keyboard and mouse
  again when that pad disconnects. It drives UI prompts, such as showing
  "A" or "Space". It is live, not latched, and replays do not hold it.
- **Aim:** for twin-stick, the mouse world position (via
  `Renderer::screen_to_world`) or the right stick, chosen by active device.
  The facade does not expose this as an `AimState` yet; a game can read
  `Input::active_device` and bind the right stick itself.
  - The pointer and the wheel are not actions: `Input::pointer()` and
    `Input::wheel()` (the last tick's total) are for the UI and for aiming.
  - Text mode does not hide them, and replays do not hold them.

## Rebinding and settings

- Bindings are saved in the `input.bindings` section of `settings.jsonc`
  (M9.3, ADR-0077), by action name (`ActionSet::name`):
  - Each action is an array of its four slots, each `null` (empty) or an
    object whose member says what it is: `{"key": "W"}`,
    `{"mouse": "Left"}`,
    `{"keys": {"up": "W", "down": "S", "left": "A", "right": "D"}}`,
    `{"pad": "A"}`, `{"pad_axis": "RightTrigger", "sign": "+"}`, or
    `{"stick": "Left"}`. Keys, buttons, and axes go by their names in
    nadir-core (`Key::name`, `MouseButton::name`, `GamepadButton::name`,
    `GamepadAxis::name`), which are the variants' and case-sensitive.
  - `App::run` puts the file's bindings in the game's `ActionMap` as the
    game starts, over the map the game gave `App::add_actions`. A slot
    that is not a binding, or that the action's kind does not take
    (`ActionMap::bind` refuses it), keeps the game's default, with a
    warning. The bindings of an action the game does not have, a renamed
    one say, stay in the file as they were.
  - `App::run` writes the map after each frame that changed it, so a
    controls menu saves nothing itself.
- **Rebind flow** (M9.2, ADR-0076; named `begin_rebind`, not the
  `begin_capture` planned here, as `set_capture` means something else):

  ```rust
  pub enum Rebound { Bound(Binding), Canceled }
  impl Input {
      pub fn begin_rebind(&mut self, kind: ActionKind);  // listen for the next press
      pub fn rebound(&mut self) -> Option<Rebound>;      // once heard, taken once
      pub fn cancel_rebind(&mut self);                   // stop, and forget what was heard
      pub fn is_rebinding(&self) -> bool;                // listening, nothing heard yet
  }
  ```

  1. The UI calls `begin_rebind` with the kind of the action it rebinds,
     and keeps the action and the slot itself.
  2. The next press among the events after the call, of any device,
     becomes the binding: a key, a mouse button or a pad's button going
     down, or a half of a pad's stick or trigger reaching the press point.
     Something held when it begins counts once it is let go and pressed
     again. For a `Button` or an `Axis1` it is a `Key`, `MouseButton`,
     `PadButton` or `PadAxis`; for an `Axis2`, a stick pushed, as a
     `PadStick`, and no key or button (a menu rebinds a composite a key at
     a time, as buttons). Escape cancels. Shift, Control, Alt and Super
     are passed over, and so is a press a capture holds back, or a pad's
     while the window lacks the focus.
  3. The press reaches the actions too: a menu reading its own actions
     ignores them in the tick it takes the binding. Only the live events
     are heard, never a replay's.
  4. The UI looks for a conflict with `ActionMap::conflict`, and decides
     whether to swap or reject. The sandbox swaps, among its gameplay
     bindings alone, and rejects a swap the other slot cannot take.
- `ActionMap::conflict` finds that conflict now. It returns the first other
  slot, of any action or of the same one, whose binding reads a key or
  button the new binding reads. A composite shares each of its four keys.
- `bind` itself refuses no conflict, so a default table may share a key on
  purpose: Escape for both pause and a menu's back.

## Text input mode

- When a text field is focused (debug console, name entry), the input crate
  enters text mode (`Input::set_text_mode`), in order with the events:
  - `Event::Text` goes to the text consumer: the UI reads it from its
    `UiEvents` (below); `Input` ignores it
  - gameplay actions read as released
  - only actions flagged `ui_allowed` stay live
- Leaving text mode does not generate phantom presses for keys still held.
- As built:
  - Text mode covers mouse buttons as well as keys.
  - A gameplay action held when text mode begins is just released on the
    next tick.
  - Keys and buttons held then, and those pressed during text mode, stay
    hidden from gameplay actions until they are released.
  - A press just before text mode begins, in the same tick, is a tap.

## Capture (M7.9, ADR-0057)

```rust
pub struct Capture { pub keyboard: bool, pub mouse: bool }   // NONE, KEYBOARD, MOUSE, ALL
impl Input {
    pub fn set_capture(&mut self, capture: Capture);   // in order with the events
    pub fn capture(&self) -> Capture;
}
```

- For a UI that has the keyboard or the pointer, such as the debug UI's
  `wants_keyboard` and `wants_mouse` (M7.10).
- A captured device's keys or buttons, held when its capture begins or
  pressed while it lasts, are hidden from every action until released,
  `ui_allowed` ones too: Escape that leaves a debug field does not pause the
  game. An action held when it begins is just released on the next tick;
  ending it presses nothing.
- While the mouse is captured, the wheel's turns are not added to
  `Input::wheel`. The pointer stays.
- Text mode is unchanged. A key or button is hidden if either hides it.
- Replays are not captured: while one plays, the actions come from it.

## A UI's events (M7.9, ADR-0057)

```rust
pub enum UiEvent {
    PointerMoved(Vec2),                          // physical pixels
    Button { button: MouseButton, pressed: bool },
    Wheel(Vec2),                                 // lines
    Key { key: Key, pressed: bool, repeat: bool },   // repeats included
    Text(char),
    FocusLost,
}
pub struct UiEvents { /* … */ }
impl UiEvents {
    pub fn new() -> Self;
    pub fn handle(&mut self, event: &Event);
    pub fn events(&self) -> &[UiEvent];
    pub fn clear(&mut self);
}
```

- A UI owns one, feeds it the same events as `Input`, and clears it every
  frame, also while it is hidden. It holds nothing back.
- It keeps what `Input` leaves out, the keys' repeats and typed text, and the
  mouse among them, so that a click and typing in one frame keep their
  order.
- A move right after a move replaces it. The platform reports the loss of
  the focus before the releases of what was held, so `FocusLost` comes
  before them and a held widget is let go with no click.
- Past 4096 events, the oldest half is dropped: the bound of a reader that
  never clears it, which would then lose releases.

## Replays

- `ActionState` for each tick serializes compactly: bitsets for buttons,
  quantized axes as `i16`.
- `InputRecorder` writes the per-tick stream. `InputPlayer` replaces live
  latching with recorded states.
- This powers determinism tests and bug reproductions.
- A pad's analog values reach a replay only through `Axis1` and `Axis2`
  actions, which format version 1 already stores; a `Button` stays 0 or 1.
  So pads needed no new version (ADR-0073), and a recording walked with a
  stick replays to the same world hash.
- The facade plays one with `App::play_replay` (M4.7, ADR-0025):
  - It reads one tick ahead, so its `Replay` resource is `Ended` as soon
    as the last tick has run; the ticks after it are latched live.
  - While it plays, the live input is latched into a set of its own:
    `Input` keeps its ticks, and nothing reaches the actions. The pointer
    and the wheel stay live: fixed systems read input only through the
    `ActionState` if they are to replay. What a click, a drag or typed
    text changes in the game replays as a player command (below).
  - At the handover the live ticks' edges are the live keys' alone: an
    action held in the replay's last tick is not just released, and a key
    held through it is held but not just pressed. `ActionState` has no
    public way to latch from a given state.
- The sandbox records with `--record FILE`, writing each tick as it comes,
  and plays with `--replay FILE`, in the window or `--headless`. Both log
  the ticks and the world's hash after them: a recording when its window
  is closed, a replay when it ends.
- Format version 1, little endian:
  - The header:
    - the magic `NRPL`, the version (`u16`) and the action count (`u16`)
    - a `u64` FNV-1a hash of each action's name, a 0 byte and its kind byte,
      in index order
    - one kind byte per action: 0 button, 1 `Axis1`, 2 `Axis2`
  - Then one record per tick, to the end of the file:
    - three bits per action: held, just pressed, just released, from the
      least significant bit of the first byte
    - an `i16` per `Axis1` and two per `Axis2`, in index order
    - a button's value is 1 while it is held, so it is not stored
- Format version 2 (M16.3, ADR-0130) is version 1 with each tick's record
  followed by the tick's player commands: a `u32` count of bytes, then
  those bytes, which nadir-input does not read. The facade's
  `PlayerCommands` writes them, each command as a `u32` length and the
  bytes of the game's own `PlayerCommand::encode`, and reads them back.
  - `InputRecorder::new` writes version 1, so a recording with no
    commands keeps its bytes, as the determinism fixture's does.
    `InputRecorder::with_commands` writes version 2: `record_with` takes a
    tick's commands, `record` writes none, and a version 1 recorder
    panics on `record_with`.
  - `InputPlayer` reads both. `next_tick_with_commands` gives each tick's
    command bytes, `None` for version 1, and `next_tick` skips them.
- There is no tick count: a replay cut short at the end of a tick plays the
  ticks before the cut.
- The player reads strictly. Each error has a byte offset:
  - a cut-short header or tick, or a tick's commands, or their count
  - another magic, version, action count, kind, or names
  - flag bits no action uses
  - just pressed without held, or held and just released without just
    pressed, which latching never gives
  - an `Axis1` below 0, an `i16::MIN`, or a direction longer than 1
  - from the facade, a tick's commands that the game's `PlayerCommand`
    type does not read (`UnreadableCommands`), at the command's offset
- `xtask` may depend only on `core` and `codec`, so the player has no fuzz
  target. Property tests stand in: a replay cut inside its header or a tick
  fails where it ends, one cut at the end of a tick plays the ticks before
  the cut, and damaged ones never panic, each of version 1 and 2.

## Tests

- Tap between ticks registers exactly one tick with `just_pressed &&
  just_released && pressed`.
- Holding across N ticks gives `just_pressed` only on the first tick.
- Composite WASD diagonals are normalized to length 1. Opposite keys cancel.
- Deadzone math (property test, M8.4): output is in 0..1 and monotonic in
  input magnitude, for random deadzones, directions and lengths.
- A half of an axis bound to a button presses at the press point and
  hovers without flickering; pads merge; a pad that disconnects lets go;
  pads are held back in the background and in text mode; the active device
  switches as above.
- Rebind conflicts are detected.
- Replay round-trip is bit-identical, with commands and without, and a
  replay of version 2 gives each tick's commands back.
