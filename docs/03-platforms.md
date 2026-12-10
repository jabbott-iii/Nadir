# 03 — Platforms

This file collects every OS-specific decision. Code for all of it lives in
`nadir-sys` (declarations) and `nadir-platform` (behavior). The GPU
backends live in `nadir-gfx`.

## Targets

| OS | Rust target(s) | Minimum version | Toolchain notes |
| :- | :- | :- | :- |
| Windows | `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc` | Windows 10 1809 | MSVC build tools and Windows SDK (also supply `rc.exe`, `signtool.exe`). Every MSVC build links the C runtime statically (`.cargo/config.toml`) |
| macOS | `aarch64-apple-darwin`, `x86_64-apple-darwin` → universal via `lipo` for the game's packages | macOS 12 | Xcode command-line tools (`codesign`, `notarytool`, `lipo`, `iconutil`, `hdiutil`); full Xcode not required |
| Linux | `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | glibc 2.31 (Ubuntu 20.04 era) for the game's packages; the engine's releases need 2.34 | Build the game's release binaries in the oldest supported distro container to set the glibc floor |

The aarch64 Windows and Linux targets joined with the release pipeline
(ADR-0036). Every crate passes clippy for all six targets, and a release
builds and runs its programs on a runner of each, but `cargo xtask ci`
runs on x86_64 Linux and Windows and arm64 macOS only. The engine's
releases build on `ubuntu-24.04`, whose symbols set their glibc floor
(2.34 on 2026-11-01); the 2.31 floor above is the game's packages'
(M11.1).

## Development order

**Linux → Windows → macOS** for every OS-facing milestone.

- Linux comes first because CI headless rendering (Mesa llvmpipe) and Claude
  Code sessions run there.
- Each milestone's exit criteria require all three OSes, so no platform falls
  more than one milestone behind.

---

## Windows

### Window and event loop

- Call `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`
  at startup, before the first window: the window's backend does, and so
  does the error dialog's message box, which can come first, as the crash
  notice of the next launch does (ADR-0071). Also declare it in the
  embedded manifest, so it applies even before code runs.
- Create the window with `RegisterClassExW` and `CreateWindowExW` (UTF-16
  strings via a small `wide()` helper).
- Pump messages with `PeekMessageW(PM_REMOVE)`, then `TranslateMessage` and
  `DispatchMessageW`.
- The window procedure forwards to a per-window state struct, stored with
  `SetWindowLongPtrW(GWLP_USERDATA)`. The backend keeps the state in an
  `Rc`, not a `Box`: a `Box` claims sole access to what it holds whenever
  it moves, which would leave the window's pointer invalid.
- The window procedure is sound to enter again while it runs, as
  `RegisterClassExW` requires (ADR-0090): `SetWindowPos`, `ShowWindow`,
  `SetCapture` and `PeekMessageW`, which `nadir-sys` declares safe, send it
  messages from inside. It borrows its state only shared, changes it
  through cells, and holds no cell borrowed across such a call.
- **Modal loop problem.** Dragging or resizing the window makes
  `DefWindowProcW` enter a modal loop, so our `PeekMessageW` loop stops.
  - On `WM_ENTERSIZEMOVE`, start a `SetTimer` at about 1 ms.
  - On `WM_TIMER`, run one engine iteration through a callback registered by
    the facade.
  - On `WM_EXITSIZEMOVE`, stop the timer.
  - If this proves insufficient, the fallback design is to run the game loop
    on a second thread with the message pump on the main thread. Record that
    as an ADR if it's needed.
- Handle `WM_DPICHANGED` by resizing to the suggested rect and emitting
  `Event::ScaleFactorChanged`.
- Fullscreen is borderless: switch to `WS_POPUP` covering the monitor rect
  from `MonitorFromWindow` + `GetMonitorInfoW`. Exclusive fullscreen is not
  supported (ADR-0001 notes).
- Cursor: `ShowCursor` for hide/show; `ClipCursor` for confinement.
- `SetTimer` makes 1 ms into at least 10 ms, and the system clock rounds
  that up, so modal frames come every 10 to 16 ms.
- The window procedure catches panics, which must not unwind into Windows,
  and the pump resumes them after `DispatchMessageW` returns.
- A DPI change while fullscreen keeps the monitor's rectangle; the
  suggested one is for a framed window.
- `WM_SYSCOMMAND` with `SC_KEYMENU` is swallowed: Alt or F10 alone would open
  the window menu and stop the game until it closed. Alt+F4 still closes.

### Input

- **Keyboard:** handle `WM_KEYDOWN`/`WM_KEYUP`/`WM_SYSKEYDOWN`/`WM_SYSKEYUP`.
  - The physical key comes from the scan code: `lParam` bits 16–23, plus the
    extended flag in bit 24. A table maps it to `nadir_core::Key` (USB HID
    usage based), following Microsoft's scan code table. Key messages give
    Num Lock as `0xE045` and Pause as `0x45`.
  - Windows keeps the press of Print Screen for itself and posts only the
    release. A release with no press is reported as a press and a release.
  - While a mouse button is down the window holds the capture, so that the
    release arrives even outside it.
  - Text comes from `WM_CHAR`, which `TranslateMessage` posts after the
    key's `WM_KEYDOWN`. Join UTF-16 surrogate pairs. Leave `WM_SYSCHAR`
    (Alt's, the window menu's) and `WM_DEADCHAR` to `DefWindowProcW`. A
    character typed with Control held and no Alt, or with the Windows key,
    as `GetKeyState` gives them for the message, is a shortcut's and not
    text (with Alt, Control is Alt Gr's). A `WM_KEYDOWN` whose `wParam` is
    `VK_PROCESSKEY` is a key an input method editor took: it is still
    reported, by its scan code, so that gameplay keeps its keys.
- **Mouse:** position and buttons from `WM_MOUSEMOVE`, the button messages and
  `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL`. Relative motion (for future aim modes)
  uses Raw Input, `RegisterRawInputDevices` on usage page 0x01, usage 0x02.
- **Gamepads:** XInput, built in M8.2 as described here (ADR-0094), in
  `crates/platform/src/windows/xinput.rs`. It is loaded with
  `LoadLibraryExW("xinput1_4.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)`, or
  `xinput9_1_0.dll` where that fails: from the system's folder alone, so
  that a DLL of that name beside the game is never loaded in its place.
  Without either, there are no pads, and a warning says why.
  - Poll `XInputGetState` for each slot that holds a pad, each frame. Any
    error there, not only `ERROR_DEVICE_NOT_CONNECTED`, means the pad was
    unplugged: it is put at rest, then disconnected.
  - **Polling a disconnected slot is slow.** Re-probe disconnected slots at
    most once per second; after the first poll, which reads all four, at
    most one a frame, so that the cost is spread over the frames.
  - Every pad is of the Xbox family, and is named "XInput controller" and
    its slot's number, as XInput gives no name. The sticks, -32768 to 32767
    with +Y up, become -1 to 1 with +Y down, each side in a straight line;
    the triggers, 0 to 255, become 0 to 1. `XInputGetState` has no bit for
    the Guide button (only the undocumented `XInputGetStateEx` has), so it
    is never reported.
  - XInput only covers Xbox-protocol pads. DualSense and Switch Pro on
    Windows need HID; that's backlog.

### GPU (OpenGL)

Built in M2.6 as described here, with the choices of ADR-0092: the
extensions are loaded once a process, a driver without them fails with
`PlatformError::GlTooOld` rather than falling back to a legacy context,
and `create_headless_gl` makes a hidden window of its own.

1. Create a hidden dummy window with a legacy context (`ChoosePixelFormat`,
   `SetPixelFormat`, `wglCreateContext`), make it current, and load
   `wglCreateContextAttribsARB` and `wglChoosePixelFormatARB`.
2. Destroy the dummy. A window's pixel format can be set only once, which is
   why a dummy window is needed.
3. On the real window, pick the format with `wglChoosePixelFormatARB` and
   create a 3.3 core context with `WGL_CONTEXT_PROFILE_MASK_ARB = CORE`.
4. Load GL functions with `wglGetProcAddress`. It returns null (or 1, 2, 3,
   −1) for GL 1.1 functions; load those from `opengl32.dll` with
   `GetProcAddress`.
5. Set vsync with `wglSwapIntervalEXT(1)` when `WGL_EXT_swap_control` is
   present.

### Audio (WASAPI, shared mode, event-driven)

Built in M6.4 as described here (ADR-0093), in
`crates/platform/src/windows/wasapi.rs`, to the contract that
"Cross-platform invariants" below lists (ADR-0047, one audio contract for
every system). The audio thread, `nadir-audio`, makes every COM call,
and `open_audio` and the stream's drop each wait for it 2 s at most:

1. `CoInitializeEx(COINIT_MULTITHREADED)` on the audio thread, which then
   joins the Multimedia Class Scheduler Service's `Games` task with
   `AvSetMmThreadCharacteristicsW` from `avrt.dll`, so that its priority
   rises. Where the system refuses, the thread plays at its normal
   priority.
2. `CoCreateInstance(CLSID_MMDeviceEnumerator)` →
   `GetDefaultAudioEndpoint(eRender, eConsole)` → `Activate(IAudioClient)`.
   A failure here, as `E_NOTFOUND` (`0x80070490`) where there is no output
   device, means there is no device.
3. `Initialize` with `AUDCLNT_SHAREMODE_SHARED`,
   `AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM |
   AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, a buffer of the config's
   latency, and a `WAVEFORMATEXTENSIBLE` of 32-bit float samples
   (`KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`) at its rate and channels, on the
   speakers that Windows gives that many channels (`KSAUDIO_SPEAKER_STEREO`
   for two, `KSAUDIO_SPEAKER_5POINT1_SURROUND` for six). The system converts
   them to the device's own format, with its better resampler, so the mixer
   gets what it asked for. `GetBufferSize` gives the buffer, which holds at
   least the latency asked for.
4. An event that resets itself (`CreateEventW`), for `SetEventHandle`,
   then `GetService(IAudioRenderClient)`.
5. Fill the whole buffer (render, `GetBuffer`, a copy, `ReleaseBuffer`),
   then `Start`. Then, in a loop: `WaitForSingleObject(event, 20)`, so that
   the stop flag is seen within 20 ms; `GetCurrentPadding`, the frames not
   played yet; render the room, the buffer less the padding; and hand it
   over. WASAPI reports no underrun to a shared-mode stream, so the thread
   reads the padding again just before it hands frames over: a buffer found
   empty then, because the wake or the render came late, is
   `AudioRender::underrun`, before the next render.
6. The device is lost on any call that fails, as all do with
   `AUDCLNT_E_DEVICE_INVALIDATED` once it is unplugged or disabled, or when
   it takes no frames for 2 s. The thread stops and releases it, logs a
   warning with the reason (WASAPI's own errors by name, the rest in the
   system's words, each with its code in hex), and renders on in time while
   it opens the default device again every second, as on Linux. It logs
   again when one opens, or when one opens but refuses the format, once
   until that changes. Where step 2 fails, or `Initialize` fails with
   `AUDCLNT_E_DEVICE_INVALIDATED`, `AUDCLNT_E_DEVICE_IN_USE` (another
   program holds the device in exclusive mode),
   `AUDCLNT_E_ENDPOINT_CREATE_FAILED` or `AUDCLNT_E_SERVICE_NOT_RUNNING`,
   there is no device, which is tried again quietly. Any other failure from
   `Initialize` on, as `AUDCLNT_E_UNSUPPORTED_FORMAT`, is a refusal, which
   at the start fails `open_audio`.
7. Dropping the stream sets the stop flag and joins the thread, waiting up
   to 2 s; `Stop` and the releases drop what was not played, and the event
   is closed after the stream. However the thread ends, even by a panic,
   `latency()` is `None` from then.

A stream stays on the device that was the default when it opened: making
another device the default, in Windows' settings, moves it only once the
first is lost. `IMMNotificationClient`, to follow the default as it
changes, is in the roadmap's backlog.

COM interfaces are hand-written `#[repr(C)]` vtable structs: only the methods
we call, with the full slot ordering preserved.

### Timing

- `std::time::Instant` uses `QueryPerformanceCounter`, so it's fine.
- For the frame limiter, `precise_sleep` sleeps with `std::thread::sleep`,
  which uses `CreateWaitableTimerExW(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)`
  (Windows 10 1803+), then spins through the last millisecond.

### Paths

- Config: `%APPDATA%\<Studio>\<Game>\`
- Data/saves/logs: `%LOCALAPPDATA%\<Studio>\<Game>\`
- Resolve them with `SHGetKnownFolderPath` (`FOLDERID_RoamingAppData`,
  `FOLDERID_LocalAppData`). Free the result with `CoTaskMemFree`.

### Release specifics

- Release builds use `#![windows_subsystem = "windows"]`, so no console
  window appears.
- Embed the manifest (DPI awareness, `activeCodePage` UTF-8) from `build.rs`
  with `cargo:rustc-link-arg=/MANIFEST:EMBED` and
  `/MANIFESTINPUT:<path>`.
- The icon and version info are compiled by `rc.exe` during `xtask` packaging.

---

## macOS

### Objective-C runtime glue (in `nadir-sys::macos::objc` + `nadir-platform::macos`)

- Use `objc_getClass`, `sel_registerName` (cache selectors in a struct
  initialized once), and `objc_msgSend` **cast to the exact function pointer
  type for each call site**. Varargs-style calls are undefined behavior on
  arm64.
- **Struct returns:** on x86_64, methods returning structs larger than 16
  bytes (e.g. `NSRect`) need `objc_msgSend_stret`. On arm64 there is no
  `_stret`. The `msg_send!` macro selects per architecture; layout tests
  cover `NSRect`/`NSPoint`/`NSSize`.
- Build classes at runtime (`objc_allocateClassPair`, `class_addMethod`,
  `class_addIvar`, `objc_registerClassPair`) for:
  - the app delegate
  - the window delegate
  - a content `NSView` subclass that returns `YES` from
    `acceptsFirstResponder` and receives key events

  Each class name ends with `_` and the address of a static of
  `nadir-platform`'s, so that two copies of the crate in one program, of
  two versions, never share a class whose methods read the other's state.
  Each object points at the backend's state, which the backend keeps in an
  `Rc`, as on Windows.
- Push and pop an autorelease pool around every loop iteration
  (`objc_autoreleasePoolPush` / `objc_autoreleasePoolPop`) via an RAII guard.

### Window and event loop

- Startup:
  - `NSApplication sharedApplication`
  - `setActivationPolicy: NSApplicationActivationPolicyRegular`
  - a minimal main menu (Quit item with ⌘Q)
  - `finishLaunching`
- Poll with
  `nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate distantPast] inMode:NSDefaultRunLoopMode dequeue:YES`
  followed by `sendEvent:`.
- `windowShouldClose:` emits `Event::CloseRequested` and returns `NO`; the
  engine decides when to close.
- **Live resize** blocks our poll loop while the user drags. The window
  delegate's `windowDidResize:` runs the same engine callback used on
  Windows while `inLiveResize`, once per resize step. Accept a reduced frame
  rate during live resize. Moving a window does not block the loop.
- The window can only be made on the main thread; elsewhere `Platform::new`
  returns `PlatformError::NotMainThread`.
- HiDPI:
  - set `wantsBestResolutionOpenGLSurface = YES` (GL)
  - for Metal, set `contentsScale` on the layer
  - read `backingScaleFactor` and emit `Event::ScaleFactorChanged` from
    `windowDidChangeBackingProperties:`
- Fullscreen: native `toggleFullScreen:` (separate Space). Borderless
  fullscreen in the current Space is a later option.

### Input

- **Keyboard:**
  - `keyDown:`/`keyUp:` provide `keyCode`, a hardware virtual key code
    (`kVK_*` from HIToolbox `Events.h`), which maps to `Key`.
  - Modifiers arrive only through `flagsChanged:`; diff the flags to produce
    press and release events. The device bits of `IOLLEvent.h` tell the left
    key from the right. Caps Lock reports only a change of its state, so
    each change is a press and a release.
  - The pump reads key and mouse events itself, before `sendEvent:`: AppKit
    does not pass a key's release to the view while ⌘ is held. The view
    swallows key events, so that AppKit does not beep.
  - Print Screen, Scroll Lock, Pause, Menu and F21–F24 have no key code. On
    ISO keyboards `kVK_ISO_Section` and `kVK_ANSI_Grave` come out swapped
    compared with ANSI; putting them back needs the keyboard type from
    HIToolbox (as SDL does), which is not done yet.
  - Text comes from `characters`, read by the pump after the key press,
    without Apple's function-key characters (U+F700 to U+F7FF; U+F8FF, the
    Apple logo, is typed). Nothing is typed with ⌘, or with Control without
    Option, as the press's `modifierFlags` say. Full IME through
    `NSTextInputClient` is backlog, and whether `characters` composes dead
    keys is to be checked on a Mac.
- **Mouse:** `mouseMoved:`/`mouseDragged:`/`scrollWheel:`. Enable
  `acceptsMouseMovedEvents`. Flip Y: Cocoa's origin is bottom-left; ours is
  top-left. The content view returns `YES` from `isFlipped`, and points are
  multiplied by `backingScaleFactor`.
  - A trackpad scrolls in points: 10 of them count as one wheel line. The
    direction is reported as the device moved, whatever the user's natural
    scrolling setting.
- **Gamepads:** `GameController.framework`.
  - Observe `GCControllerDidConnectNotification` and
    `GCControllerDidDisconnectNotification`.
  - Read `extendedGamepad` element values each frame.
  - This covers Xbox, PlayStation and Switch Pro controllers on supported
    macOS versions.

### GPU

- **OpenGL (M2–M9):**
  - `NSOpenGLPixelFormat` with `NSOpenGLPFAOpenGLProfile = NSOpenGLProfileVersion3_2Core`
    (yields a 4.1 core context), `NSOpenGLPFADoubleBuffer` and
    `NSOpenGLPFAAccelerated`.
  - Load functions with `dlopen("/System/Library/Frameworks/OpenGL.framework/OpenGL")`
    + `dlsym`.
  - Vsync via `NSOpenGLContextParameterSwapInterval`.
  - OpenGL is deprecated on macOS (frozen at 4.1). Silence deprecation only at
    the binding site.
- **Metal (M10):**
  - `MTLCreateSystemDefaultDevice`.
  - A `CAMetalLayer` set as the view's layer (`wantsLayer = YES`).
  - Compile MSL at runtime with `newLibraryWithSource:options:error:`, so no
    Xcode toolchain is needed at build time.
  - Per frame: `nextDrawable` per frame, command buffer, render encoder,
    `presentDrawable:`, `commit`.
  - Vsync via `displaySyncEnabled`.

### Audio (AudioUnit)

1. `AudioComponentFindNext` with `{kAudioUnitType_Output, kAudioUnitSubType_DefaultOutput, kAudioUnitManufacturer_Apple}`.
2. `AudioComponentInstanceNew`.
3. Set `kAudioUnitProperty_StreamFormat` (input scope, element 0) to
   interleaved `f32` at the rate and channels of `AudioOutputConfig`
   (48 kHz stereo by default).
4. Set `kAudioUnitProperty_SetRenderCallback`.
5. `AudioUnitInitialize`, then `AudioOutputUnitStart`.

The render callback runs on CoreAudio's real-time thread. It calls our mixer
directly: no locks that can block, and no allocation.

### Paths

- Config and data: `~/Library/Application Support/<Game>/`.
- Logs: `~/Library/Logs/<Game>/`.
- `~` is `HOME`, or the user database's entry if it is unset or empty. In a
  sandboxed app `HOME` is the app's container.

### Release specifics

- Universal binary via `lipo -create`.
- Assemble the `.app` bundle with a hand-written `Info.plist`:
  - `CFBundleIdentifier`
  - `NSHighResolutionCapable = true`
  - `LSMinimumSystemVersion = 12.0`
- `codesign` with hardened runtime, then `notarytool submit --wait`, then
  `stapler staple`. See `docs/05-release.md`.

---

## Linux

### Window and event loop (X11 via `dlopen("libX11.so.6")`)

- Setup:
  - `XOpenDisplay`
  - choose the EGL config first, then create the window with the matching
    visual (`EGL_NATIVE_VISUAL_ID` → `XGetVisualInfo`)
  - `XCreateWindow`, `XSelectInput`, `XMapWindow`
- Window close: `XInternAtom("WM_DELETE_WINDOW")` + `XSetWMProtocols`, then
  watch for `ClientMessage`.
- Poll with `XPending` / `XNextEvent`. Handle `ConfigureNotify` (resize),
  `FocusIn`/`FocusOut`, key, button and motion events.
- Ignore a `FocusIn` or `FocusOut` whose mode is `NotifyGrab` or
  `NotifyUngrab`. A window manager takes a keyboard grab for its own
  shortcuts, and that is not a change of focus.
- Title: set `_NET_WM_NAME` (UTF-8) and the older `WM_NAME`.
- Size limits go in `WM_NORMAL_HINTS`. A window of fixed size has its
  minimum equal to its maximum. The limits come off while the window is
  fullscreen, because a window manager will not make a fixed-size window
  fullscreen.
- **Auto-repeat:** call `XkbSetDetectableAutoRepeat(display, True, ...)` so
  held keys don't generate fake release/press pairs.
- Fullscreen: `_NET_WM_STATE_FULLSCREEN` via a `ClientMessage` to the root
  window.
- Hide the cursor with a blank 1×1 pixmap cursor (avoids an Xfixes
  dependency).
- DPI: read `Xft.dpi` from `XResourceManagerString`; default 96. Under
  XWayland, scaling depends on the compositor. Document the behavior and
  support an in-game UI scale setting.
- **Wayland:** native support is backlog (ADR-0009).
  - On Wayland sessions the game runs through XWayland.
  - If `DISPLAY` is unset and `WAYLAND_DISPLAY` is set, fail with a message
    explaining how to enable XWayland.

### Input

- **Keyboard:**
  - Key events carry X keycodes. On XKB servers these are evdev codes + 8.
    Map evdev codes to `Key` with a table: physical, layout-independent.
  - Text uses `Xutf8LookupString` with an input context (`XOpenIM` /
    `XCreateIC`). Full IME (preedit) is backlog.
    - Set `LC_CTYPE` from the environment (`setlocale(LC_CTYPE, "")`) if it
      is still "C", as GLFW does, and back to "C" if `XSupportsLocale`
      fails: in "C", Xlib composes from `iso8859-1/Compose`, Latin-1 only.
      This happens once in the process, for the first window, before the
      audio thread starts: a later window leaves the locale alone.
    - Try the input method `XMODIFIERS` names (`XSetLocaleModifiers("")`),
      then Xlib's own (`"@im=none"`). Set `XNDestroyCallback`: after it is
      called, Xlib has freed the input method and its contexts. Create the
      context with `XIMPreeditNothing | XIMStatusNothing`, and add its
      `XNFilterEvents` to the window's event mask.
    - Decode each event before `XFilterEvent`: Xlib's own input method sets
      the keycode of the press that ends a Compose sequence to 0 when it
      takes it, and puts a copy back, which is the text's. A key it takes is
      still a key.
    - An input method server sends a press it took back, as the same event:
      drop a press it did not take whose time is not after the last taken
      press of that keycode (GLFW's rule, by server time, which wraps at 32
      bits).
    - `XSetICFocus` and `XUnsetICFocus` on focus changes outside a grab.
    - Text is nothing with Control, Mod1 (Alt) or Mod4 (Super) in the
      press's state; Mod5 is Alt Gr, which types.
    - Xlib's locale and input-method state is process-wide, and not locked
      without `XInitThreads`: one window at a time has an input method.
- **Mouse:** `ButtonPress` 4/5/6/7 are wheel events; motion from
  `MotionNotify`.
- **Gamepads:** evdev, reading `/dev/input/event*` directly (M8.1,
  ADR-0065).
  - Detect gamepads with `ioctl(EVIOCGBIT)`: they have `EV_ABS` and
    `BTN_SOUTH`/`BTN_GAMEPAD`.
  - Read axis ranges with `EVIOCGABS`.
  - Read `struct input_event` records non-blocking. On `SYN_DROPPED`, drop
    the records to the next `SYN_REPORT`, then everything read or still
    queued (drain the device, as libevdev does), and read the state again
    (`EVIOCGABS`, `EVIOCGKEY`). Every such record is older than the state,
    and `EVIOCGKEY` flushes the queued key records from the kernel's queue:
    one applied after it can leave a button stuck. `ENODEV` means
    unplugged.
  - Hotplug: `inotify` on `/dev/input`. Watch `IN_CREATE` **and**
    `IN_ATTRIB`, because udev applies permissions after creating the node.
  - Modern kernel drivers (`xpad`, `hid-playstation`, `hid-nintendo`) report
    standard gamepad codes, so the mapping table stays small, but for the
    face buttons:
    - The kernel's `gamepad.rst` reports them by place, and
      `hid-playstation` and `hid-nintendo` do: `BTN_NORTH` (0x133) is the
      top button, `BTN_WEST` (0x134) the left.
    - `xpad`, and an Xbox pad over Bluetooth, report them by their Xbox
      labels: X, on the left, as `BTN_X`, which is 0x133 too, and Y as
      `BTN_Y`, 0x134.
    - So read 0x133 and 0x134 by place for the PlayStation and Nintendo
      families, and by label for every other pad, as SDL does for Sony's
      vendor id (ADR-0074, which amends ADR-0065's rule of Sony's and
      Nintendo's vendor ids alone).
  - A pad's family is its driver's, the basename of the link
    `/sys/class/input/eventN/device/device/driver`, if it is `xpad` or
    `microsoft` (Xbox), `playstation` or `sony` (PlayStation), or
    `nintendo` (Nintendo), and else its vendor id's: Microsoft's (0x045e),
    Sony's (0x054c), Nintendo's (0x057e), or none of the three. The drivers
    tell what the vendor ids cannot: `xpad` takes over fifty other makers'
    Xbox pads, PDP's (0x0e6f) among them, and `hid-nintendo` Hori's (0x0f0d)
    Switch pads (ADR-0074).
  - Triggers are `ABS_Z`/`ABS_RZ` on `xpad` (0 to 255, or to 1023 on the
    Xbox One) and `hid-playstation` (0 to 255, which also reports
    `BTN_TL2`/`BTN_TR2`), and only `BTN_TL2`/`BTN_TR2` on the Switch Pro
    Controller. The d-pad is a hat on all three (`xpad` gives
    `BTN_DPAD_*` with `dpad_to_buttons`). Sticks: -32768 to 32767 (`xpad`), 0
    to 255 at rest at 128 (`hid-playstation`), -32767 to 32767
    (`hid-nintendo`), negative left and up, as `gamepad.rst` asks.
  - An Xbox pad over Bluetooth, through `hid-generic` or `hid-microsoft`
    (which remaps no axis), has no `ABS_RX`/`ABS_RY`: its right stick is
    `ABS_Z`/`ABS_RZ` (0 to 65535) and its triggers `ABS_BRAKE` (left) and
    `ABS_GAS` (right), as SDL's database maps it. Read a pad without
    `ABS_RX` and `ABS_RY` that way.
  - Steam Input reads a PlayStation or Switch pad itself and makes a
    virtual Xbox pad of it, leaving the physical node open: a game is to
    skip the vendor and product ids Steam lists in
    `SDL_GAMECONTROLLER_IGNORE_DEVICES`, or every pad but those in
    `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` where that lists any, and
    Steam's virtual pad (0x28de/0x11ff) unless
    `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD` is true. Done as SDL
    does it, in M8.5 (ADR-0074).
  - Device access normally relies on the desktop seat's `uaccess` udev
    rules (`ID_INPUT_JOYSTICK` devices, in systemd's `70-uaccess.rules`).
    If a gamepad the first poll finds, by sysfs, cannot be opened, log a
    hint.

### GPU (EGL + OpenGL)

- `dlopen("libEGL.so.1")`.
- `eglGetPlatformDisplay(EGL_PLATFORM_X11_KHR, display)`, falling back to
  `eglGetDisplay`. It is EGL 1.5: look it up with `eglGetProcAddress` once
  `eglQueryString(EGL_NO_DISPLAY, EGL_VERSION)` reports 1.5 or later (an
  older library returns null there).
  - Fall back only for an older library. After `eglGetPlatformDisplay`
    returns `EGL_NO_DISPLAY`, `eglGetDisplay` with an Xlib display crashes in
    a Wayland session: it takes the display for a Wayland one.
  - Under XWayland, NVIDIA's EGL takes no X display without PRIME offload.
    libglvnd then tries Mesa.
- `eglBindAPI(EGL_OPENGL_API)` before every `eglCreateContext`: the API is a
  setting of each thread, and starts as OpenGL ES.
- Choose a config with `EGL_RENDERABLE_TYPE = EGL_OPENGL_BIT`.
  - Ask for `EGL_SURFACE_TYPE`, and for 8 bits of red, green and blue, but
    not for alpha. Take the first config in EGL's order with exactly 8
    bits of each, whose X visual is of depth 24 and class `TrueColor`.
  - Mesa lists 10-bit configs first. On NVIDIA every config with alpha has a
    visual of depth 32, which a compositor blends with what is behind the
    window.
- Create the window with that visual and a colormap of it (`AllocNone`).
  Pass `CWColormap`, which a visual other than the root's needs, and
  `CWBorderPixel`, which a depth other than the root's needs (24 on a root
  of 30). The server refuses the window otherwise.
- Create the context with major 3, minor 3,
  `EGL_CONTEXT_OPENGL_PROFILE_MASK = EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT`.
  Then check `GL_MAJOR_VERSION`, `GL_MINOR_VERSION` and the core bit of
  `GL_CONTEXT_PROFILE_MASK`. Mesa gives 4.6, and NVIDIA exactly 3.3.
- The window surface asks for `EGL_GL_COLORSPACE_SRGB` (ADR-0013), and is
  linear, with a warning, if the driver refuses.
- Load GL with `eglGetProcAddress`, falling back to `dlsym` on
  `libOpenGL.so.0`. libglvnd gives a stub for every name that starts with
  `gl`, so a pointer that is not null proves nothing.
- Vsync with `eglSwapInterval(1)`, if the config's
  `EGL_MIN_SWAP_INTERVAL`..`EGL_MAX_SWAP_INTERVAL` allows it. llvmpipe
  allows only 1, and paces nothing. Under XWayland (COSMIC, 144 Hz), an
  interval of 1 held swaps to about 288 a second with iris and NVIDIA,
  which is not the display's rate.
- Teardown: release the context, destroy the surface and the context, then
  the window, then `eglTerminate`, then `XCloseDisplay`. Without the
  terminate, a later window gets the old display for a new connection at
  the same address, and Mesa's iris breaks.
- **Headless (CI):**
  - Use EGL with `EGL_MESA_platform_surfaceless` and a context with no
    surface (`EGL_KHR_surfaceless_context`), or a 1×1 pbuffer, rendering
    into an FBO. The config needs `EGL_SURFACE_TYPE = EGL_PBUFFER_BIT`:
    there are no window configs on that platform.
  - The surfaceless display is shared by the whole process and is never
    terminated.
  - Golden tests run this way on Mesa llvmpipe, with
    `LIBGL_ALWAYS_SOFTWARE=1` in CI. Where libglvnd also has NVIDIA's EGL,
    NVIDIA takes the surfaceless platform and ignores that variable. Choose
    Mesa with
    `__EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json`.

### Audio (ALSA via `dlopen("libasound.so.2")`)

Built in M6.3 (ADR-0047), in `crates/platform/src/linux/alsa.rs`. The audio
thread, `nadir-audio`, makes every ALSA call, and `open_audio` and the
stream's drop each wait for it 2 s at most:

1. `snd_pcm_open(&pcm, name, SND_PCM_STREAM_PLAYBACK, SND_PCM_NONBLOCK)`,
   where `name` is `default`, or `NADIR_ALSA_DEVICE` when it is set and not
   empty (such as `plughw:CARD=Device`). A blocking open waits for ever on
   a device that another program holds; this one fails with `-EBUSY`. A
   plugin's open, as PipeWire's, can still wait for a server that does not
   answer: `open_audio` returns after 2 s, and the stream starts without
   the device, which the thread goes on opening.
2. `snd_pcm_set_params(FLOAT_LE, RW_INTERLEAVED, channels, rate,
   soft_resample=1, latency_us)`, 2, 48,000 and 30,000 by default, then
   `snd_pcm_get_params` for the buffer and the period (1,440 and 360
   frames). `set_params` fails unless the device takes exactly the rate
   and channels asked for, so the mixer gets what it asked for.
3. A period at a time: render it, then `snd_pcm_writei` what fits,
   counted in the channels the PCM was set up with, which it keeps (a
   write counted in others is refused with `-EINVAL`, so alsa-lib never
   reads past the samples). On `-EAGAIN`, or 0 frames taken,
   `snd_pcm_wait(pcm, 20)`, and look at the stop flag after each wait. A blocking `snd_pcm_writei` on a plugin,
   which `default` always is, waits for ever on a sound server that stops
   taking samples: alsa-lib polls again after each timeout. A device that
   never makes the thread wait, as `null`, which takes samples as fast as
   they come, is held to the clock: the thread sleeps while it is more than
   a buffer ahead.
4. `-EPIPE` (an underrun, from the write or the wait) is
   `AudioRender::underrun`, then `snd_pcm_recover`; `-ESTRPIPE` and
   `-EINTR` are recovered too. `snd_pcm_recover` waits, a second at a
   time, for a suspended system to resume. Its messages, which it prints
   when it cannot prepare the device again, are silenced as in step 5.
5. The device is lost on any error that `snd_pcm_recover` does not handle
   (`-ENODEV` for one unplugged), on four errors in a row, or when it takes
   no frames for 2 s. The thread closes it, logs a warning with ALSA's
   reason, and renders on in time with no device (sleeping a period at a
   time), so that voices end and sounds go back to the main thread, while
   it tries to open the device again every second, with alsa-lib's own
   stderr messages silenced on that thread (`snd_lib_error_set_local`,
   looked up apart, as older libraries lack it). It logs again when the
   device opens, or when a try opens it but it refuses the format, once
   until that changes. A device that does not open at the start is treated
   the same way; only one that opens and refuses the format, within the
   2 s, fails `open_audio`. The reason for an error code below
   `SND_ERROR_BEGIN` (500000), a C library error number, comes from std,
   which uses the thread-safe `strerror_r`, not from `snd_strerror`, which
   would call `strerror`; alsa-lib's own codes come from `snd_strerror`.
6. Dropping the stream sets the stop flag and joins the thread, waiting
   up to 2 s for it and for the render's own drop; past that (a suspend
   that does not end, or a plugin's open that hangs) the thread is left to
   end with the process. `snd_pcm_close` drops what was not played. However
   the thread ends, even by a panic, `latency()` is `None` from then.

On modern distros, `default` routes to PipeWire or PulseAudio through their
ALSA plugins. Then unplugging a device moves the stream to another device,
and ALSA never reports it: the recovery of step 5 runs on a device opened
past the server, such as `NADIR_ALSA_DEVICE=plughw:CARD=<name>` while the
server leaves the card alone, or when the server itself stops. A native
PipeWire backend is backlog.

### Paths

- Config: `$XDG_CONFIG_HOME/<game>/`, default `~/.config/<game>/`.
- Data/saves/logs: `$XDG_DATA_HOME/<game>/`, default `~/.local/share/<game>/`.
- An `XDG_` variable that is empty or not an absolute path counts as unset,
  as the XDG Base Directory specification says.
- `~` is `HOME`, or the user database's entry if `HOME` is unset or empty.
  A relative `HOME` is an error, unless both variables are set.

### Release specifics

- Build in the oldest supported distro container to fix the glibc floor.
- Ship a `.tar.gz` with the binary and the pack file. AppImage (via
  `appimagetool`) is optional.
- For Steam, target the Steam Linux Runtime container.
- Never link X11/EGL/ALSA at build time; `dlopen` with clear errors.

---

## Cross-platform invariants (tested on every OS)

- The same `Event` sequence for the same physical action: key codes and mouse
  coordinates in physical pixels, top-left origin.
- `ScaleFactorChanged` delivered before the first frame and on every monitor
  or DPI change.
- Closing the window produces `CloseRequested`. The OS window never vanishes
  without the engine agreeing.
- Focus loss releases all held keys and buttons (a synthetic release event for
  each, right after `Focused(false)`), so nothing sticks "held".
- The audio device opens at the rate and channels of `AudioOutputConfig`
  (48 kHz stereo by default), in `f32`, or the backend converts, and the
  mixer gets what it asked for.
- Audio output keeps one contract on every system (`nadir_platform::open_audio`,
  ADR-0047), which M6.5 must keep too, and which the tests check on Linux
  and Windows (M6.3, M6.4):
  - `AudioRender::render` fills a buffer of any length, which can change
    from one call to the next, in frames that follow those of the call
    before;
  - `AudioRender::underrun` hears of each underrun the system reports:
    `-EPIPE` on ALSA; on WASAPI, which reports none, a buffer found empty
    as frames are handed to it (ADR-0093); on macOS, the processor-overload
    notification, which comes on another thread and reaches the next
    callback through an atomic;
  - with no device, the backend goes on rendering in time while it tries
    to open one again every second, and logs once when it loses one and
    once when one opens;
  - a render that panics ends the stream: nothing more plays, and the
    panic hook reports it (in a callback of the system's, the backend
    catches the panic, as unwinding out of it aborts);
  - `open_audio` waits for the device 2 s at most, then starts without it
    (checked on Linux only, with a device slow to open: no test can make
    Windows' default device slow);
  - `AudioStream` is `Send` and `Sync`, and its drop waits for the thread
    at most 2 s.
