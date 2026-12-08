# nadir-platform

The OS layer of the Nadir engine: a window and its events, gamepads, OpenGL
contexts, audio output, the user's folders, an error dialog, what system it
runs on and a precise sleep, with one safe API on Linux, Windows and macOS.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine for
top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. It wraps the raw declarations of
[nadir-sys](https://crates.io/crates/nadir-sys). Games use it through
[nadir_engine](https://crates.io/crates/nadir_engine), which opens the
window and runs the loop with it, and re-exports its `Event` as
`nadir::Event`; depend on it directly to use it on its own, for a window and
its events without the rest of the engine.

## Status

Version 0.5: the API will change before 1.0.

Built today:

- A window (`Platform`): borderless fullscreen (native fullscreen on
  macOS), the title, hiding the pointer, size limits, and the scale factor.
- Its events, polled without waiting: close requests, resizes, scale
  factors, focus, physical keys with repeats, typed text, mouse motion,
  buttons and the wheel. When the window loses the focus, every key and
  button still down gets a release right after.
- On Linux and Windows, gamepads (`poll_gamepads`, `gamepad_state`): pads
  plugged in and unplugged while the game runs, their buttons by their
  place on the pad, their sticks from -1 to 1 and their triggers from 0 to
  1, with no dead zone; and each pad's family (`GamepadState::family`:
  Xbox, PlayStation, Nintendo or another), for button prompts. On Linux
  they are read from the kernel's event devices, each pad's family comes
  from its driver or its vendor id, and the pads Steam tells a game to skip
  are skipped, as SDL skips them. On Windows they are read through XInput,
  which reads Xbox pads and pads that act as one, four at most.
- Typed text (`Event::Text`), a character at a time after the key press
  that typed it, composed characters included: on Linux from an X input
  method, on Windows from `WM_CHAR`, on macOS from a key press's
  `characters`, with no input method there yet.
- Frames while Windows drags or resizes the window, or macOS resizes it
  (`set_modal_frame_callback`).
- On Linux and Windows, an OpenGL 3.3 core context for the window, and one
  that draws offscreen with no display (`create_headless_gl`), which can
  wait until the GPU has done the work sent to it (`HeadlessGl::finish`).
- On Linux and Windows, audio output (`open_audio`): an audio thread that
  feeds the default device from a callback, through ALSA on Linux and
  WASAPI on Windows, counts underruns, and opens the device again when it
  is lost.
- `user_dirs`, the folders for settings, saves and logs; `show_error_dialog`;
  `os_description`, the system on one line (on Linux with the distribution
  and the kernel's version); `program_load_address`, where the program is
  in memory, for crash reports (Linux and Windows so far); `precise_sleep`,
  for a frame limiter.
- On Windows, a minidump of each crash that no panic reports, such as a
  stack overflow (`set_crash_dump_handler`), which a thread of its own
  hands the game's handler to write. On Linux and macOS it does nothing:
  the system keeps such crashes.
- With the `dev` feature, an allocation counter.

Not yet: OpenGL on macOS (roadmap task M2.7), audio
output on macOS (M6.5), gamepads on macOS (M8.3), Metal
(M10.1), showing a text being composed, an input method on macOS, noticing
that the window was minimized, holding the pointer inside the window, and
native Wayland.

## Usage

```toml
[dependencies]
nadir-platform = "0.5"
nadir-core = "0.5"
```

`nadir-core` has the `UVec2` of the window's size, the `Key` of a key
event, the `GamepadButton` of a pad's and the log. Open a window and run
until it is closed, or Escape or a pad's Start is pressed:

```rust,no_run
use std::time::{Duration, Instant};

use nadir_core::log::info;
use nadir_core::{GamepadButton, Key, UVec2};
use nadir_platform::{Event, Platform, PlatformError, WindowConfig, precise_sleep};

fn main() -> Result<(), PlatformError> {
    let mut platform = Platform::new(&WindowConfig {
        title: "My game".to_string(),
        size: UVec2::new(640, 360),
        min_size: UVec2::new(320, 180),
        resizable: true,
        fullscreen: false,
        vsync: true,
    })?;
    let mut events = Vec::new();
    let mut next_frame = Instant::now();
    loop {
        events.clear();
        platform.pump_events(&mut events);
        platform.poll_gamepads(&mut events);
        for &event in &events {
            match event {
                Event::CloseRequested => return Ok(()),
                Event::Key { key: Key::Escape, pressed: true, .. } => return Ok(()),
                Event::GamepadButton { button: GamepadButton::Start, pressed: true, .. } => {
                    return Ok(());
                }
                Event::Resized(size) => info!("{}x{} physical pixels", size.x, size.y),
                _ => {}
            }
        }
        // Run a frame here, then wait for the next one.
        next_frame += Duration::from_micros(16_667);
        precise_sleep(next_frame);
    }
}
```

Find the folders where a game keeps what it writes. Nothing is created:
make a folder before writing into it.

```rust
use nadir_platform::{PlatformError, user_dirs};

fn main() -> Result<(), PlatformError> {
    let dirs = user_dirs("My Studio", "My Game")?;
    assert!(dirs.config.ends_with("My Game"));
    assert!(dirs.data.ends_with("My Game"));
    assert!(dirs.logs.ends_with("My Game"));

    // A name must be a valid folder name on all three systems.
    let invalid = user_dirs("My Studio", "Game?");
    assert!(matches!(invalid, Err(PlatformError::InvalidName { .. })));
    Ok(())
}
```

## Features

- `dev`: the allocation counter. The global allocator of every binary that
  links this crate counts each thread's allocations and the process's, and
  `thread_alloc_counts` and `process_alloc_counts` read them. No other crate
  in the binary may declare a global allocator. Turn it on only from a
  `[features]` table or a `[dev-dependencies]` entry, so that no release
  build carries it. `nadir_engine`'s own `dev` feature turns it on.
- `headless-test` is for the workspace's own tests, which need an EGL
  driver.

## Platforms

- **Linux** (X11): all of the above works, and was checked by hand on
  XWayland. Gamepads were checked with a wired Xbox pad, and with virtual
  pads, made through the kernel's uinput, for the layouts of Sony's pads
  and of an Xbox pad over Bluetooth (roadmap task M8.1). A DualSense and
  a Switch Pro Controller are still to be checked by hand. Xlib
  (`libX11.so.6`) and EGL (`libEGL.so.1`) are loaded while the program
  runs, not linked, so a machine without them
  gets an error that says which library or function is missing. A Wayland
  session runs the window through XWayland; without XWayland, the error
  says how to turn it on. The window draws with OpenGL 3.3 core through
  EGL, and `create_headless_gl` needs the surfaceless platform
  (`EGL_MESA_platform_surfaceless`), which Mesa and NVIDIA have. The scale
  factor is read once, from `Xft.dpi`, when the window opens.
- **Windows** 10 and later: a Win32 window, aware of each monitor's DPI,
  with scale-factor changes, borderless fullscreen and an error message
  box. It builds and passes its tests in CI, and was checked by hand
  (roadmap task M1.5). The window's context and `create_headless_gl`
  are OpenGL 3.3 core through WGL (Windows' own OpenGL interface), which
  needs a driver with `WGL_ARB_create_context`,
  `WGL_ARB_create_context_profile` and `WGL_ARB_pixel_format`: without
  them, both fail with `PlatformError::GlTooOld`. Audio plays to the
  default output device through WASAPI (the Windows Audio Session API) in
  shared mode, which converts the format to the device's; once that
  device is lost, the stream opens the new default (M6.4). Gamepads
  are read through XInput, loaded from the system's folder while the
  program runs, and were checked with a pad (M8.2).
- **macOS** 12 and later: an AppKit window, opened on the main thread only,
  with Retina scale factors, native fullscreen and an error alert. It
  builds and passes its tests in CI, but still awaits its checks by hand
  (M1.6). It has no OpenGL context yet (M2.7): its GPU surface has no
  functions, and swapping fails with `PlatformError::Unsupported`, as does
  `create_headless_gl`.

On any other system, opening a window, `user_dirs` and `create_headless_gl`
return `PlatformError::Unsupported`.

## Documentation

- API reference: https://docs.rs/nadir-platform
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/sys-and-platform.md
- Each system's details: https://github.com/jabbott-iii/Nadir/blob/main/docs/03-platforms.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
