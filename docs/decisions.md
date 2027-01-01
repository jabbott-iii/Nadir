# Architecture decision records

New ADRs are appended at the end using the template below; `/record-decision`
does this for you. Never edit an accepted ADR's decision. Supersede it with a
new ADR and set the old one's status to `Superseded by ADR-NNNN`.

Task and milestone numbers here are the roadmap's, which the user had put in
order on 2026-12-30. Every ADR took the new numbers that day, and no decision
changed. An ID after "then", as in "then M13.2", is an old number, kept where
a task has since left the roadmap. "Old task numbers" in `docs/roadmap.md`
maps the others, which commits from before that day use.

```markdown
## ADR-NNNN — <title>

- **Status:** Proposed | Accepted | Superseded by ADR-NNNN
- **Date:** YYYY-MM-DD
- **Context:** <forces at play, constraints, what prompted this>
- **Decision:** <what we will do>
- **Consequences:** <good and bad results, follow-up work>
- **Alternatives considered:** <option — why not>
- **Revisit when:** <a concrete trigger>
```

---

## ADR-0001 — Desktop-only targets: Windows, macOS, Linux

- **Status:** Accepted; ADR-0036 adds aarch64 Windows and Linux to its targets
- **Date:** 2026-10-12
- **Context:** Web/WASM, Android, iOS and consoles each impose architecture
  constraints:
  - an inverted event loop
  - no blocking
  - no threads, or restricted threads
  - mobile surface loss
  - NDA SDKs
  
  These dominate engine design while serving no current product goal.
- **Decision:**
  - Support Windows 10+ x64, macOS 12+ (universal) and Linux x64 (X11,
    with XWayland on Wayland sessions).
  - Nothing else.
- **Consequences:**
  - The engine owns a simple polling main loop.
  - Plain `std` threads and channels; no async runtime.
  - `std::time::Instant` works everywhere.
  - No surface-loss handling.
  - Borderless fullscreen only; exclusive fullscreen is not supported, which
    avoids mode-switch bugs on all three OSes.
  - Porting to a new platform later would be a major project.
- **Alternatives considered:** keep web as Tier 2. Rejected: it forces async
  asset I/O and loop inversion, and the user removed it from scope.
- **Revisit when:** a business case for another platform appears.

## ADR-0002 — Build it ourselves; zero third-party runtime crates

- **Status:** Accepted; ADR-0079 counts Lunite's crates, the user's own
  Lua in Rust, as first party, and ADR-0084 every crate that only the
  user's accounts own and publish
- **Date:** 2026-10-12
- **Context:** The project goal is to own the whole stack and minimize
  external code. The user's rule: a dependency is acceptable only if the
  solution cannot reasonably be built in-house.
- **Decision:**
  - The approved third-party crate set is empty.
  - Exceptions follow the test and process in
    `docs/02-dependency-policy.md`, and require user approval.
  - Enforced by `xtask deps`.
- **Consequences:**
  - Much more code to write and test: OS bindings, GPU backends, codecs,
    ECS, mixer, UI.
  - Testing harnesses (property tests, golden images, fuzz smoke,
    benchmarks) are part of the engine.
  - Full understanding of and control over the stack.
  - No transitive supply-chain risk.
  - Small binaries and fast clean builds.
- **Alternatives considered:**
  - The previous design: `winit`, `wgpu`, `bevy_ecs`/`hecs`, `kira`,
    `egui`, `serde`. Faster to start, but a large dependency tree.
  - A hybrid: adopt only `winit` + `wgpu`. Rejected: per the user's rule,
    both can reasonably be built for a 2D, desktop-only scope.
- **Revisit when:** a switch trigger in the register fires.

## ADR-0003 — Hand-written OS bindings, isolated in `nadir-sys`

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** Zero dependencies rules out `windows-sys`, `objc2` and
  `x11-dl`. We call a bounded set of OS functions, likely a few hundred in
  total.
- **Decision:**
  - Declare exactly what we call in `nadir-sys`, with header citations
    and layout assertions.
  - Load optional libraries with `dlopen`/`LoadLibraryW`.
  - Wrap everything safely in `nadir-platform`.
- **Consequences:**
  - ABI and layout errors are the main risk, mitigated by layout tests, the
    FFI review checklist and the `/add-ffi-binding` procedure.
  - The objc `msg_send!` must handle `_stret` on x86_64.
- **Alternatives considered:** the generated binding crates. Kept as
  register fallbacks, each with a trigger.
- **Revisit when:** declarations exceed about 1,500, or ABI bugs recur.

## ADR-0004 — Own RHI: OpenGL 3.3 core everywhere first, Metal on macOS later

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:**
  - A 2D renderer needs textured instanced quads, a few render targets and
    blending.
  - GL 3.3 core is available on all three desktop OSes and min-spec
    hardware.
  - macOS GL is deprecated (frozen at 4.1) but still present.
  - Vulkan is far more code than 2D needs, and isn't native on macOS.
- **Decision:**
  - A small RHI (`nadir-gfx`) with a GL 3.3 core backend from M2.
  - A Metal backend from M10 becomes the macOS default.
  - No D3D or Vulkan backends unless triggered.
- **Consequences:**
  - One backend to debug for most of development.
  - Windows relies on vendor GL drivers. Generally fine on current hardware,
    but a known risk for some older Intel drivers; the min-spec check
    covers it.
  - The RHI is designed around Metal's model (baked pipeline state) from
    day one, so adding Metal doesn't reshape the API.
- **Alternatives considered:**
  - `wgpu`: excluded by ADR-0002.
  - Vulkan + MoltenVK: a third-party layer on macOS and a heavy API.
  - D3D11 + Metal + GL: three backends from the start, too much early
    surface.
- **Revisit when:**
  - Apple announces removal of OpenGL (pull M10 forward).
  - Windows GL driver defects affect players (add a D3D11 backend).
  - A need arises for compute.

## ADR-0005 — Hand-written shaders per backend (GLSL 330 + MSL)

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** Shader cross-compilation (`naga`, SPIRV-Cross) is a large
  dependency. A 2D engine needs about 7 small shader programs.
- **Decision:**
  - Write each shader twice: GLSL 330 and MSL.
  - A Rust interface constant per shader, plus a parity test, keeps
    attribute locations and uniform layouts in sync.
  - Golden tests per backend check visual parity.
- **Consequences:** duplicated shader logic (small); the parity test is
  essential.
- **Alternatives considered:** our own tiny shader language translating to
  both. Rejected for now: more engineering than maintaining 7 pairs.
- **Revisit when:** there are more than about 20 programs, or divergence
  bugs recur.

## ADR-0006 — Own sparse-set ECS with a single-threaded, explicitly ordered schedule

- **Status:** Accepted; its "no parallel systems" is replaced by
  ADR-0128, in which the user chose on 2026-12-19 a parallel schedule a
  game may choose beside the single-threaded one (M16)
- **Date:** 2026-10-12
- **Context:**
  - Rust ownership punishes object graphs.
  - Our budget is ≤ 5,000 active entities.
  - Determinism (replays, tests) matters more than parallel throughput.
- **Decision:**
  - Sparse-set storage behind `RefCell`, with no `unsafe`.
  - Mutations drive iteration.
  - Deferred commands.
  - Stage plus insertion order.
  - No parallel systems.
- **Consequences:**
  - Simple, debuggable and deterministic.
  - Multi-component queries are lookups rather than archetype-dense scans,
    which is slower in theory and acceptable at this scale.
  - Borrow conflicts are runtime panics, caught by running every system in
    tests.
- **Alternatives considered:**
  - An archetype ECS: needs `unsafe` and is much more code.
  - No ECS (struct-of-arrays per entity type): less flexible for prefabs
    and the inspector.
- **Revisit when:** ECS overhead exceeds 25% of tick time at budget load.

## ADR-0007 — Reflection via `macro_rules!`; own JSONC and KBJ formats

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:**
  - Saves, prefabs, the inspector and settings need field-level reflection.
  - Proc macros realistically need `syn`/`quote`, and `serde` is a
    dependency.
- **Decision:**
  - `reflect_struct!` / `reflect_enum!` / `reflect_newtype!` define the type
    and its `Reflect` impl together.
  - `Value` (our JSON tree) is the interchange.
  - JSONC is for human-edited files; KBJ is for cooked data and saves.
- **Consequences:**
  - Component definitions use macro syntax.
  - No generics, and no data-carrying enums without hand-written impls.
  - One reflection path feeds saves, prefabs, the inspector and determinism
    hashing.
- **Alternatives considered:** hand-written impls for every type (tedious,
  error-prone); a hand-written proc-macro parser over `TokenStream` (large
  effort).
- **Revisit when:** macro limitations block more than 3 needed component
  shapes.

## ADR-0008 — Simple runtime formats; complex authoring formats parsed only by the cook tool

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:**
  - PNG, Vorbis and JSON level files are complex to parse safely.
  - Vorbis decoding in particular is a large build.
  - The shipped game should contain only small, fuzzable parsers.
- **Decision:**
  - The runtime loads QOI textures, QOA or PCM16 audio, KBJ data, KLZ-packed
    `.kpak` archives, and our level and font formats.
  - The cook tool parses PNG (own inflate), WAV, Aseprite JSON, LDtk JSON
    and BMFont.
- **Consequences:**
  - QOA music is larger than Vorbis: about 307 kbps at 48 kHz stereo,
    versus roughly 128–192 kbps. That's acceptable for a 2D game's
    soundtrack, so monitor download size.
  - The runtime attack surface is small.
  - The cook tool is required before running content.
- **Alternatives considered:** our own Vorbis decoder (large, intricate
  spec); shipping PNG decoding in the runtime (larger attack surface, slower
  loads).
- **Revisit when:** the download size budget is exceeded because of audio.

## ADR-0009 — Linux: X11 + EGL first; native Wayland deferred

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:**
  - Most Linux desktops default to Wayland, but ship XWayland.
  - Native Wayland needs `libwayland-client`, xdg-shell protocol handling,
    `libxkbcommon` keymaps and client-side decorations: a large OS surface.
- **Decision:**
  - Implement X11 (via `dlopen`) with EGL. It runs natively on X11 and via
    XWayland on Wayland.
  - Native Wayland is a backlog item with a trigger.
- **Consequences:**
  - On Wayland, XWayland may scale the game less crisply on fractional-scale
    setups, so an in-game UI scale setting is provided.
  - The game requires XWayland on Wayland sessions, with a clear error
    message if it's missing.
- **Alternatives considered:** Wayland first (more code, while X11 would
  still be needed for X11 sessions).
- **Revisit when:** a target distro ships without XWayland by default, or
  player reports call for it.

## ADR-0010 — Bitmap fonts only (TrueType deferred)

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** TrueType parsing and rasterization is a meaningful build.
  Pixel-art games usually use bitmap fonts, and BMFont-format generators are
  common external tools.
- **Decision:**
  - The runtime supports bitmap fonts (BMFont text format, cooked).
  - A TrueType-to-bitmap rasterizer inside the cook tool is backlog.
- **Consequences:**
  - Limited glyph coverage; localization into large scripts needs the
    backlog item.
  - No runtime font rasterization cost.
- **Alternatives considered:** a runtime TrueType rasterizer (more code at
  runtime, little benefit for pixel art).
- **Revisit when:** localization or design needs scalable or large-glyph-set
  text.

## ADR-0011 — Kinematic collision; no rigid-body physics

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** Top-down games rarely need dynamics. Kinematic movement is
  more controllable and deterministic.
- **Decision:**
  - AABB and circle colliders, a tile grid, a spatial hash, move-and-slide,
    sweeps, triggers and queries.
  - A* and flow fields for navigation.
- **Consequences:** pushable objects, knockback and similar effects are
  scripted kinematically.
- **Alternatives considered:** our own impulse-based physics (unneeded);
  `rapier2d` (a dependency).
- **Revisit when:** a game design needs stacking or physical dynamics.

## ADR-0012 — Use external content tools; no custom level editor

- **Status:** Accepted; superseded in part by ADR-0070, whose studio edits
  LDtk projects (M12.6) in place of "no custom level editor"
- **Date:** 2026-10-12
- **Context:** Building editors is the classic engine scope trap.
- **Decision:**
  - Levels are authored in LDtk; sprites and animations in Aseprite (or
    any PNG tool plus a sidecar); fonts with BMFont-compatible generators.
  - We parse their output files in the cook tool. These tools are not code
    dependencies.
  - In-engine tooling is limited to the debug inspector and console.
- **Consequences:**
  - The importers must track tool format versions (pin and record them).
  - Artists use familiar tools.
- **Alternatives considered:** a custom editor (huge); Tiled instead of LDtk
  (also viable; LDtk chosen for its entity-field model and auto-layers).
- **Revisit when:** level-iteration speed becomes the bottleneck (see the
  play-in-editor backlog item).

## ADR-0013 — Color pipeline: sRGB textures, linear blending

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** Correct blending happens in linear space, but artists judge
  colors in sRGB. Pixel art with hard edges is mostly unaffected; soft
  alpha edges and lights are affected.
- **Decision:**
  - Upload color textures as sRGB formats.
  - Render to sRGB targets with sRGB-aware blending (`GL_FRAMEBUFFER_SRGB`;
    `*_sRGB` pixel formats on Metal).
  - Vertex colors are given in sRGB and converted to linear on the CPU.
- **Consequences:**
  - Alpha-blended edges may look slightly different from the paint program
    preview.
  - Golden references are generated under this pipeline.
- **Alternatives considered:** blend in sRGB space (matches paint programs,
  but is physically wrong for lights and fades).
- **Revisit when:** art direction reports mismatches that can't be fixed in
  content. A `Caps` flag would switch modes.

## ADR-0014 — Subsystems are ECS-agnostic; the facade owns components and glue

- **Status:** Accepted
- **Date:** 2026-10-12
- **Context:** Coupling render, audio, collision and input to the ECS makes
  them harder to test, and ties every subsystem to ECS API churn.
- **Decision:**
  - `render`, `audio`, `collision`, `input` and `assets` expose plain Rust
    APIs.
  - `nadir` (the facade) defines the components and the systems that
    translate between the ECS and the subsystems (extract, emitters,
    collider sync).
- **Consequences:**
  - The facade is the largest integration crate.
  - Subsystems have focused unit tests and benchmarks.
  - Swapping the ECS later would touch only the facade and `scene`.
- **Alternatives considered:** each subsystem ships its own ECS plugin
  (tighter coupling across the dependency graph).
- **Revisit when:** the facade becomes unwieldy. Then split it into
  per-subsystem glue crates, still in layer 5.

## ADR-0015 — GlContext is an unsafe trait, with one OpenGL context per thread

- **Status:** Accepted
- **Date:** 2026-10-18
- **Context:**
  - `nadir-gfx` calls the GL functions that
    `GlContext::get_proc_address` returns, in `unsafe` blocks. Those calls
    are sound only if each pointer is the named function, and a 3.3 core
    context is current on the thread.
  - The API sketch made `GlContext` a safe trait. Safe code in any crate
    could then implement it to return any address, and gfx would call it.
  - Under libglvnd the GL functions are dispatch stubs. Every context gets
    the same addresses, and each call goes to whichever context is current
    on the thread. libglvnd also gives a stub for any name that starts with
    `gl` (seen on 2026-10-18 with Mesa and NVIDIA).
  - A context that is current on one thread cannot be made current on
    another until the first releases it: `EGL_BAD_ACCESS` on Mesa and
    NVIDIA.
- **Decision:**
  - `pub unsafe trait GlContext`. An implementor promises that whenever
    `get_proc_address` returns a pointer that is not null:
    - the pointer is that function, valid until the process exits, and
      callable through the type that `nadir_sys::gl` declares for it
    - the context is OpenGL 3.3 or later with the core profile, current on
      the thread that made the value, with no other context made current
      there while the value exists
    - the value is neither `Send` nor `Sync`

    Every method is sound to call at any time on that thread.
  - A thread has at most one context of `nadir-platform`'s: the window's
    (Linux, for now) or a `HeadlessGl`. A second fails with
    `PlatformError::GlContextExists`.
  - `HeadlessGl` is neither `Send` nor `Sync` on every system. A marker
    field ensures this, and `compile_fail` doctests check it.
- **Consequences:**
  - gfx's `SAFETY` comments can rest on these promises, and gfx can still
    write a mock context for its tests, with an `unsafe impl` of its own.
  - Only `nadir-sys`, `nadir-platform` and `nadir-gfx` can implement the
    trait, because every other crate denies `unsafe_code`.
  - A thread that holds the window cannot also make a headless context.
    libtest runs each test on its own thread.
  - A pointer that is not null does not prove that the driver has the
    function. The version check is what guards against a missing one.
  - WGL (M2.6) and NSOpenGL (M2.7) must keep the same promises.
- **Alternatives considered:**
  - A safe trait, as sketched: unsound, for the reason above.
  - A safe trait sealed by a private supertrait: sound, but gfx could not
    mock it. Its "a missing function is an error" path could then not be
    tested on Linux, where libglvnd gives a stub for every `gl` name.
  - `make_current` in the trait, or making the context current in every
    method: neither covers the GL calls that gfx makes directly through
    the stubs.
- **Revisit when:** something needs two OpenGL contexts on one thread,
  such as a second window or contexts that share objects for a loader
  thread.

## ADR-0016 — A gfx Device holds no borrow of its context

- **Status:** Accepted
- **Date:** 2026-10-18
- **Context:**
  - The main loop keeps `gfx::Device::new(platform.gpu_surface())` alive
    while it calls `platform.pump_events(&mut events)`. A `Device<'a>` that
    borrowed the surface would not compile there. The `'static` modal-frame
    callback (Windows, macOS) could not hold it either.
  - A device that borrows nothing must still prove, before every GL call,
    that its context exists and is current. Under libglvnd a call with no
    context does nothing, silently; on macOS it crashes.
  - The sketch in `gfx.md` had `Pass` methods return `()`. The acceptance
    of M2.3 needs a destroyed id to give `StaleHandle`, and a draw that
    would read outside a buffer must be refused, because GL does not
    always catch it.
  - `gfx.md` asked for `glGetError` after every call "in dev". The feature
    table gives `dev` to no such crate as `gfx`.
- **Decision:**
  - `nadir-platform` gives each of its contexts a `GlContextId` that is
    never reused. `GlContextId::is_current()` reads a thread-local, and is
    `true` while that context exists on this thread.
    `GlContext::context_id()` is a provided method, `None` by default. It
    extends ADR-0015's promise: with `Some(id)`, the function pointers stay
    callable while `id.is_current()`.
  - The per-thread claim of ADR-0015 holds the id, and moves to the shared
    `gpu.rs`, so that WGL (M2.6) and NSOpenGL (M2.7) take it too.
  - `Device` keeps the id and no borrow. Each call that would reach GL
    checks the id first, and fails with `GfxError::ContextLost` once the
    context is gone. A thread has at most one device
    (`GfxError::DeviceExists`).
  - `begin_frame` and `end_frame` take the surface: one for its drawable
    size, the other to swap.
  - `begin_pass`, the five `Pass` setters that take an id or data, and both
    draws return `Result`. `set_viewport` and `set_scissor` stay `()`.
  - `glGetError` is read after every call under `cfg(debug_assertions)`. In
    every build it is also read once a frame, before every draw, and after
    every call that allocates.
- **Consequences:**
  - The facade can keep the device beside the platform, and in the
    modal-frame callback's shared state.
  - Each call that reaches GL pays a thread-local read: about 1.5 ns,
    measured.
  - The device fails closed on a context that has no id: the stand-in of
    Windows and macOS until M2.6/M2.7, and any mock.
  - Render code adds a `?` to each pass call.
  - A future context that forgets to take the claim, or to override
    `context_id`, gets `NoContext` from gfx, not undefined behavior.
  - A context has one device. A device whose context is gone does not
    count, so a thread can make one for its next context.
  - The draw checks cover what the device binds. Shader code is trusted:
    an array index out of bounds in GLSL is undefined behavior that no check
    covers. GLSL sources may not use `#extension`.
- **Alternatives considered:**
  - `Device<'a>` borrowing the context. It is sound by the borrow checker,
    but the main loop does not compile, and `Platform` would need `&self`
    pumping on three systems.
  - A required liveness token on `GlContext`, built on an `Rc`/`Weak`
    pair. It is as sound, but it breaks the ADR-0015 trait, and every
    implementation changes.
  - Setters that return `()`, with errors at the draw or kept for a
    `finish` call. Errors would show up later than the call that caused
    them.
  - A `dev` feature on gfx, or a runtime switch, for per-call checks. The
    first changes the feature table, and the second costs a branch per
    call.
- **Revisit when:** a second context per thread is needed (see
  ADR-0015), or the per-call liveness check shows up in a profile.

## ADR-0017 — Golden scenes draw in GL test binaries; xtask compares their pixels with QOI references

- **Status:** Accepted
- **Date:** 2026-10-18
- **Context:**
  - The golden harness (`docs/04-quality.md`) needs three things: scenes
    drawn on an offscreen context, references stored as QOI, and a
    per-channel comparison that writes diff images.
  - The dependency matrix allows no crate to do all three. `nadir-gfx` and
    its tests may use `core`, `sys` and `platform`, so they can draw but
    cannot use `nadir-codec`. `xtask` may use only `core` and `codec`, so it
    can read and write QOI but cannot draw. `cargo xtask layers` checks
    dev-dependencies too.
  - `core.md` placed "golden comparison helpers (pure pixel diff)" in
    `nadir_core::testing`. With the comparison there, M2.4 would touch four
    crates.
- **Decision:**
  - Each golden scene is a test in the GL test binary of the crate that
    draws it: `crates/gfx/tests/headless/golden.rs` from M2.4, `render`'s
    from M3. A scene draws into a render target and reads it back. When
    `NADIR_GOLDEN_DIR` names a directory, it writes the raw RGBA8 pixels
    there as `<scene>.pam` (Netpbm PAM), with the renderer's name in a
    comment.
  - `cargo xtask golden` runs those tests with `cargo test`, setting the
    variable, then compares each PAM with `tests/golden/<scene>.qoi`. The
    comparison, the diff images and the QOI files belong to xtask; the
    comparison does not go into `nadir_core::testing`.
  - The user chose the comparison's place on 2026-10-18.
- **Consequences:**
  - No new edge in the dependency matrix. M2.4 touches codec, gfx (tests
    only) and xtask.
  - The scenes also run, writing nothing, in `cargo xtask ci`, so a scene
    that hits a GL error or fails its own pixel checks fails CI on every
    system that has a context.
  - The PAM writer (in the test binary) and reader (in xtask) are two
    copies of one small format. A unit test in xtask pins what the reader
    takes.
  - A scene that skips for want of a context writes nothing, and xtask
    reports its reference as not drawn: the run fails, it does not pass
    empty.
  - `render`'s scenes join by adding their test binary to xtask's list of
    scene commands. Their tests need a device without `platform`
    (`Device::new_headless`, noted for M3.2).
- **Alternatives considered:**
  - The comparison in `nadir_core::testing`, as `core.md` had it. It is
    usable by every crate, but only xtask compares, and it makes a
    four-crate task.
  - A QOI encoder copied into the gfx tests, so they could compare
    in-process. It is a second encoder to keep byte-identical.
  - A new crate for the scenes, depending on gfx, platform and codec. It
    needs a new row in the matrix.
  - Raw pixels with the size in the file name. That is about 10 lines
    shorter than PAM, but has no self-check, and image viewers cannot open
    it.
- **Revisit when:** a crate other than xtask needs to compare images
  in-process, for example a test that checks its own pixels against a
  reference.

## ADR-0018 — Pixel-perfect mode snaps sprite corners and rounds the zoom

- **Status:** Accepted
- **Date:** 2026-10-20
- **Context:**
  - `render.md` defined pixel-perfect mode as rendering the world into a
    render target of the virtual resolution, scaled up by a whole factor,
    with the camera snapped to whole virtual pixels. It said nothing of
    the sprites or the zoom.
  - A sprite's corner is its position less pivot × size. With the default
    pivot (0.5, 1), an odd-width sprite at a whole position has its corner
    on a half pixel. So does any sprite at a `.5` position. Its edges and
    its texel boundaries then fall on pixel centers. GL leaves both the
    edge coverage and the nearest-texel choice to the vendor there, so a
    13-pixel-wide sprite can draw a texel column twice and drop another,
    differently on each GPU, and moving sprites shimmer.
  - A non-integer zoom puts texel boundaries on pixel centers whatever is
    snapped: at zoom 1.5, a third of the pixel columns.
  - The design critique of M3.3 found this. The user chose both rules on
    2026-10-19.
- **Decision:**
  - In pixel-perfect mode, an unrotated sprite's top-left corner is moved
    to the nearest whole virtual pixel (halves up) when its instance is
    packed. Sorting still uses its exact y. Rotated sprites are not moved.
  - The zoom is rounded to a whole number, at least 1 (halves up; NaN is
    1).
  - The camera's origin, the view's top-left corner in virtual pixels,
    snaps the same way: `floor(x + 0.5)`, so each one-pixel move of the
    camera moves the view by one pixel, across zero too.
- **Consequences:**
  - Every texel of an unrotated sprite at whole-number zoom lands on whole
    pixels, the same on every GPU, which also makes goldens portable.
  - Motion is in whole virtual pixels. Sub-pixel smoothness belongs to the
    smooth-camera and native-resolution modes, which no task has built yet.
  - A fractional zoom is not available in pixel-perfect mode.
- **Alternatives considered:**
  - Snapping the camera only, as `render.md` had it. Pixels at texel
    boundaries then depend on the vendor, and odd sprites shimmer.
  - Allowing a fractional zoom and documenting that it is not exact. That
    leaves the shimmer in, in the mode named for having none.
  - Snapping in the vertex shader. It costs the same, but does it on the
    GPU, where the CPU-side tests cannot check it.
- **Revisit when:** the smooth-camera or native-resolution mode is built,
  or a game needs rotated sprites to stay on the pixel grid.

## ADR-0019 — Until the ECS, systems share a typed resource map; with no GPU device the game runs undrawn

- **Status:** Superseded by ADR-0022
- **Date:** 2026-10-21
- **Context:**
  - M3.4 makes the sandbox move a character. Its systems need shared state:
    the latched actions, the player's position, the textures and the
    frame to draw. Until then systems were closures `FnMut(&Tick)` and
    `FnMut(&Frame)` with no shared state but what they captured (M1.3).
  - The ECS `World` and its stages arrive in M4.4. Its resource calls are
    `resource`, `resource_mut` and `insert_resource` (`ecs.md`).
  - Windows and macOS have no OpenGL device until M2.6 and M2.7, so
    `Device::new` fails there.
  - The user chose both points below on 2026-10-21. The design critique
    of M3.4 added the rules for action sets and for render errors.
- **Decision:**
  - The facade has `Resources`, a map of one value per type behind
    `RefCell`, with the `World`'s resource calls. Systems become
    `FnMut(&Resources, &Tick)` and `FnMut(&Resources, &Frame)`: a break
    of the M1.3 signatures. A missing resource or a conflicting borrow
    panics, naming the type and the running system (or the engine step,
    such as `nadir::draw`).
  - The engine's own resources are `Input`, `AssetServer`, `RenderFrame`
    and `FrameStats`, plus `ActionMap<A>` and `ActionState<A>` from
    `App::add_actions`. The loop feeds every event to `Input`, latches
    once a tick before the fixed systems, empties the `RenderFrame` before
    the frame systems, then draws it and finalizes completed loads.
  - An app has one action set. `Input::latch` starts the next tick, so a
    second set's latch would see no edges. Adding another type panics;
    adding the same type again replaces its bindings.
  - When `Device::new` fails, `App::run` logs the error and runs the game
    without drawing. A failure of `Renderer::new` on a working device, or
    of a frame's drawing, ends the game with the error and the error
    dialog, as a failure to open the window does.
  - `Interpolated<T>` (`previous`, `current`, `snapshot`, `lerp`) is the
    interim interpolation. The game snapshots in its fixed system and
    lerps by `frame.alpha` in its frame systems.
  - `Config` gains `vsync`, `virtual_resolution` (a `UVec2`, as
    `RenderConfig` has it) and `assets` (the asset root).
- **Consequences:**
  - The sandbox moves, draws and is tested now, with M4.4's resource calls.
    M4.4 swaps `Resources` for `World`, systems from closures to `fn`
    items with stages, and `Interpolated` for `PrevTransform` and the
    snapshot system.
  - `ecs.md` names the borrows `Res` and `ResMut`; code that names
    `Ref` or `RefMut` changes then.
  - Every game's system closures changed signature. Only the sandbox and
    the facade's tests had any.
  - On Windows and macOS the sandbox shows an empty window until M2.6 and
    M2.7. Modal frames (a window drag or live resize) simulate but do not
    draw until `ModalFrame` carries a surface.
  - A frame system reads `ActionState` as the last tick left it: edges
    belong in fixed systems, as `App::add_actions` says.
  - `virtual_resolution` becomes an `Option` when the native-resolution
    mode is built (the API sketch in `01-architecture.md`).
- **Alternatives considered:**
  - Building M4.4's `World` now: the ECS crate (M4.1) does not exist.
  - Plain structs captured by `Rc<RefCell<_>>` in each closure: the
    roadmap's "plain structs" with no shared access path, and none of it
    survives M4.4.
  - Several action sets, each with its own `Input`: no game needs a second
    set yet, and the latch would have to be designed again for it.
  - Running undrawn on any render failure: a lost context or an
    out-of-memory error would then leave a frozen window with no message.
- **Revisit when:** M4.4 replaces `Resources` with the ECS `World`, or a
  game needs a second action set.

## ADR-0020 — Reflection takes a context argument, writes compact encodings, and leaves Handle and Entity to prefabs and saves

- **Status:** Accepted; ADR-0038 builds `Handle<T>` as its asset's path, through the context's asset server (M5.8); ADR-0068 builds `Entity` as its `SaveId`, through the context's map (M9.4)
- **Date:** 2026-10-25
- **Context:**
  - `docs/subsystems/scene.md` sketched `Reflect::to_value(&self)` and
    `apply_value(&mut self, v)`. With those signatures:
    - an unknown-field warning cannot name the file it comes from, which
      the spec asks for;
    - a `Handle<T>` cannot be written as its asset path, nor read back,
      without the asset server;
    - an `Entity` cannot be written as its `SaveId` without the world's
      map of them.
  - The spec named the built-in types, but not how `Vec2`, `IVec2`,
    `Color` and `Rect` are written. That is the on-disk format of prefabs,
    levels and saves.
  - The user decided all three points on 2026-10-25, in M4.2.
- **Decision:**
  - `to_value` and `apply_value` take a `&mut ReflectContext`. It holds the
    source's name, the path to the field at hand, and the warnings so far.
    Slots for the asset server and the `SaveId` map are added when prefabs
    and saves need them.
  - The encodings:
    - `Vec2` and `IVec2` are `[x, y]`.
    - `Color` is an sRGB hex string, `"#rrggbb"`, or `"#rrggbbaa"` when it
      is not opaque. Reading needs the `#`, and takes either case.
    - `Rect` is `{"min": [x, y], "max": [x, y]}`.
  - `Handle<T>` is reflected with prefabs and levels (M5.10), and `Entity`
    with saves (M9.4), where the asset server and the `SaveId` map exist.
    M4.2 builds every other built-in.
- **Consequences:**
  - Every `Reflect` impl takes the context, hand-written ones included. It
    also owns the path: `cx.field(name, …)` and `cx.index(i, …)` take the
    step off again whatever happens inside.
  - A warning names the file, the type, the field and the path. For
    example: prefabs/slime.jsonc: `Health` has no field `hp`, so it was
    left out (at `components.Health`). An error names the source and the
    path the same way.
  - `FromValue` is implemented per type, not for every `Default` type:
    `Color` has no `Default`, and `Entity` will have none either. The
    macros make a struct from its `Default` with the data applied, so a
    struct with a `Color` field needs a hand-written `Default`.
  - Two more encoding rules follow from `Value`:
    - A `u64` or `usize` too large for an `i64` is written as a string of
      digits.
    - Non-finite floats become `null` in JSON text, so they do not survive
      it.
  - ADR-0007 stands: the macros and `Value` are unchanged as the
    interchange.
- **Alternatives considered:**
  - The spec's signatures, with a thread-local holding the file name and,
    later, the asset server. Nothing would show when a call runs outside
    the scope.
  - `apply_value` returning the unknown fields for its caller to log. That
    names the file, but does not help handles and entities.
  - Named fields everywhere (`{"x": 1, "y": 2}`, `{"r", "g", "b", "a"}`):
    self-describing, but verbose in every prefab. Arrays everywhere
    (`[r, g, b, a]`, `[x0, y0, x1, y1]`): the most compact, and the least
    readable.
  - Building the `Handle` and `Entity` impls now, against test fakes. That
    designs the context before anything uses it.
- **Revisit when:** M5.10 or M9.4 adds the asset server or the `SaveId` map
  to the context. Also when a format needs a value the encodings cannot
  write, such as a non-finite float that must survive a save.

## ADR-0021 — Movement sweeps each axis and never goes deeper; colliders can move between rebuilds; tiles have a layer

- **Status:** Accepted
- **Date:** 2026-10-25
- **Context:**
  - `docs/subsystems/collision.md` says to move along X, then "resolve
    against the tile grid and solid colliders. Push out along X only",
    then the same along Y. It does not say what happens to a collider that
    starts inside a solid, such as one spawned in a wall or caught by a
    closing door.
  - The spec rebuilds the spatial hash once a tick. The facade moves
    entities one after another, so each later mover would be checked
    against where the earlier ones were at the start of the tick. Two
    movers walking into each other would end the tick overlapping by both
    their speeds.
  - The spec does not say how tiles relate to collision layers. The
    prefab example in `docs/subsystems/scene.md` gives masks such as
    `["World", "Player"]`.
  - The user decided these three points on 2026-10-25, in M4.3, and asked
    for a movement benchmark besides the required one.
- **Decision:**
  - Each axis of a move is a clamped sweep, not a move followed by a push
    out. A solid blocks the axis only if the motion goes toward its
    center. The mover stops where it would start to overlap the solid, or
    stays put if it already does.
    - So a mover that starts inside a solid can leave it toward the nearer
      side along the motion, and never goes deeper. An exact touch counts
      as ahead.
    - A solid that the mover overlaps across the axis by `EPSILON`
      (0.01 px) or less does not block it. This is what keeps seams
      between tiles from snagging.
    - A move longer than half the collider's smallest dimension is split
      into substeps, at most 16. Each axis is swept, so tunneling does not
      depend on the substeps.
  - `CollisionWorld::set_position(index, position)` moves a collider
    between rebuilds:
    - The hash keeps the bounds it was built with. Queries widen their
      region by the largest move since the rebuild, up to a quarter of a
      hash cell.
    - A collider moved further than that goes on a list that every query
      scans until the next rebuild. One fast projectile does not widen
      every query.
  - `TileGrid` has a `pub layer: LayerMask`, every layer by default. A
    mover or a cast collides with tiles when its mask has the grid's
    layer.
  - The `collision_slide_5k` benchmark times 5,000 `move_and_slide` calls
    a tick, beside the required `collision_hash_5k`.
  - Choices made in M4.3 where the spec was open:
    - Casts and `nearest` take an `ignore` collider, so that a cast from
      an entity's feet does not hit its own collider.
    - A trigger mover is stopped by tiles only: it detects colliders, and
      moves into them to do so.
    - Casts share `EPSILON`: a cast along an axis grazes a solid it
      overlaps across the motion by `EPSILON` or less, and one that passes
      within `EPSILON` of a circle's surface grazes it. So a cast along the
      wall a mover rests against passes, as the move would.
    - A cast along the seam between two solid tiles, or within `EPSILON`
      of it, is stopped, while one along the outside of a wall passes.
    - A mover no more than `EPSILON` either side of its center, across its
      motion, treats a tile and its solid neighbors as one wall, so it
      cannot slip along a seam.
    - A query whose region spans more cells than hold colliders walks the
      cells that do, so a query never costs more than the colliders'
      cells.
- **Consequences:**
  - The spec's invariant holds as "a mover that starts clear ends
    overlapping no solid by more than `EPSILON`". A mover that starts
    inside a solid stays inside it until it moves out; it is not pushed.
  - The bound is `EPSILON` give or take one f32 step at the mover's
    position: under 0.002 px within ±16,384 px of the origin, under
    0.008 px within ±65,536 px. A mover may end up to `EPSILON` into a
    solid it passes, so rounding can only add to that.
  - The facade calls `set_position` after each move (M4.4). A teleport
    should rebuild the world instead.
  - A level loader sets `grid.layer` to the layer its masks call "World"
    (M4.5, M5.10). A grid built in code collides with everything until then.
  - The query order is: colliders too big to hash, then colliders moved
    far, then cell by cell. The spec said "by cell, then by insertion".
  - On the i7-11800H, `collision_hash_5k` (rebuild and 5,000 queries) takes
    1.5 ms. `collision_slide_5k` takes 2.2 ms, for a crowd among walls in
    which one move in four is stopped. The M4 exit budget is 4 ms a tick
    for 5,000 entities, everything included, on the min-spec machine.
- **Alternatives considered:**
  - Push out along the shallower axis before moving. It ends clear, but it
    can pop several pixels in one tick, or into another solid in tight
    spaces.
  - Ignore any solid the mover starts inside. It can then walk straight
    through the wall it spawned in.
  - A snapshot for the whole tick, as the spec has it. It is a smaller
    API, but movers overlap by up to a tick's movement.
  - One drift for every moved collider. A single fast mover would widen
    every later query in the tick.
  - Tiles that always block, or tiles on layer 0 by default. The first
    leaves no way for a ghost to pass walls, and the second is easy to
    forget in scenes built in code.
- **Revisit when:**
  - A game needs colliders pushed out of solids, for example by moving
    platforms or crushers.
  - Profiling in M4.4 shows that the 5,000-entity tick misses its 4 ms
    budget on min-spec.
  - A level needs half-cell tiles or diagonal walls (backlog).

## ADR-0022 — The facade runs the game in a World of staged systems; the engine owns interpolation, movement, triggers, parents and sprite drawing

- **Status:** Accepted; that `Sprite` and `Collider` are registered with the world only is superseded by ADR-0038, which reflects both and registers them in the `TypeRegistry` (M5.8)
- **Date:** 2026-10-26
- **Context:**
  - ADR-0019 gave the facade an interim `Resources` map, closure systems
    with no stages, and `Interpolated<T>`. It said M4.4 swaps them for the
    ECS `World`, `fn` systems in stages, and `PrevTransform` with a
    snapshot system. Its revisit trigger was M4.4.
  - M4.4 asks for the components `Transform`, `PrevTransform`,
    `Velocity`, `Sprite`, `Collider`, `Player`, `Parent` and `SaveId`,
    and for glue systems: snapshot, movement and collision, triggers to
    events, parent offsets, and extract (ADR-0014).
  - The ECS schedule takes `fn(&World, &Tick)` and `fn(&World, &Frame)`
    pointers, and names only the systems it runs in its borrow panics.
  - `Component` is a nadir-ecs trait, so the facade cannot implement it
    for `nadir_collision::Collider`. Reflection has no encoding yet for
    `Handle` or `Entity` (ADR-0020), nor names for collision layers.
  - The M4 exit asks for 5,000 entities with collision at 4 ms a tick or
    less on min-spec. The M4.3 note and ADR-0021 give the profiling of
    that tick to M4.4.
  - The user decided three points on 2026-10-26: `Collider` stays
    unreflected until prefabs (M5.10); M4.4 adds a benchmark of the whole
    tick and a 5,000-entity stress scene; and if that tick misses its
    budget, a roadmap task follows to make collision faster. The design
    critique of M4.4 led to the rest.
- **Decision:**
  - Replaced from ADR-0019:
    - The `App` holds a `World`, a `Schedule` and the clock. Systems are
      `fn` pointers added to a stage with a name:
      `add_fixed_system(stage, name, system)` and
      `add_frame_system(stage, name, system)`. Closures that capture
      nothing coerce. `Resources`, `Interpolated` and `Lerp` are gone.
    - `App::update(elapsed, events)` is public. It runs one frame without
      drawing it: input, then each tick (latch, tick stages), then
      `TickStats`, then the frame stages. `App::run` calls it each frame.
      Tests, benchmarks and headless runs call it directly. The
      `profile` feature's scope records are drained at the end of each
      update, into a buffer the app keeps.
    - `App::new` adds the engine's systems, each first in its stage:
      - `nadir::snapshot` (tick `Input`): copies `Transform` into
        `PrevTransform`. It gives one at once to every entity with a
        `Sprite` that has none, and to the root of every drawn child, so
        a system can write it from an entity's first tick.
      - `nadir::movement` (tick `Movement`): rebuilds the `Collisions`
        world from the entities with a `Collider` and a `Transform`. It
        then moves each one that has a `Velocity` with `move_and_slide`
        and `set_position` (ADR-0021), in the collider storage's order,
        then the rest freely by `velocity × dt`.
      - `nadir::parent_offsets` (tick `PostMovement`): puts each child at
        the first entity up its chain of `Parent`s that has none, its
        root, plus the offsets on the way. The chain is limited to 8
        steps; a longer one, or a loop, leaves the child where it is,
        after one warning, and so does a root without a `Transform`.
      - `nadir::triggers` (tick `PostMovement`): copies every collider's
        position from its `Transform`, then sends `TriggerEnter` and
        `TriggerExit` events, which name entities.
      - `nadir::extract_sprites` (frame `Extract`): draws each `Sprite`
        at its interpolated `Transform`, and a child at its root's
        interpolated position plus its offsets.
    - Engine steps outside the schedule (input, latch, emptying the
      `RenderFrame`, drawing) show `(none)` as the system in a borrow
      panic. The schedule's system name is private to nadir-ecs, and the
      game cannot make those steps conflict.
  - The components:
    - `Transform { position }`, `Velocity(Vec2)` in pixels a second,
      `Player` and `SaveId(u64)` are reflected and in the `TypeRegistry`,
      which is a world resource.
    - `PrevTransform(Transform)` is the engine's own, and `Sprite` (a
      `Handle`), `Collider` (a newtype of the collision crate's) and
      `Parent { entity, offset }` (an `Entity`) are registered with the
      world only. `app.register_component::<T>()` adds a game's reflected
      component to both.
  - `Collisions` is the collision resource:
    - It holds the `CollisionWorld` (read-only outside the engine, plus
      the tile grid) and maps collider indices to entities and back.
    - A collider's id is its entity's generation and index. The last two
      rebuilds' maps are kept, so an exit can name an entity despawned
      since.
    - Its trigger pairs are not public: the events are the interface.
  - `TickStats` holds the frame's ticks and how long they took.
  - Kept from ADR-0019, unchanged:
    - An app has one action set: a second type panics, and the same type
      replaces its bindings. Until the game adds one, the loop latches
      into a private set, so that each tick ends and the wheel moves on.
    - When `Device::new` fails, the game runs undrawn after logging why.
      A failure of `Renderer::new` on a working device, or of a frame's
      drawing, ends the game with the error and the error dialog.
    - `Config` keeps `vsync`, `virtual_resolution` (a `UVec2`) and
      `assets`.
- **Consequences:**
  - A game's systems set velocities in `Gameplay`, react to moves after
    the engine's in `Movement` or `PostMovement`, and read trigger events
    after `nadir::triggers`.
    - A `Transform` written up to `nadir::triggers` reaches the triggers
      that tick.
    - One written after reaches the collision world at the next tick's
      rebuild.
    - Queries before `nadir::movement`, and in frames, see the last
      tick's colliders. An entity despawned since still answers: check
      `World::is_alive`.
  - To teleport an entity, a fixed system writes both its `Transform`
    and its `PrevTransform`.
  - A child's solid collider is in its parent's way when the child's
    layer is in the parent's mask. Give it another layer, or make it a
    trigger.
  - `move_and_slide`'s contacts are dropped. No contact event exists yet.
  - The whole 5,000-entity tick is measured:
    - `facade_tick_5k` in nadir-bench takes 6.3 ms on the i7-11800H.
    - The sandbox's `--scene stress-entities`, in release, reports 5.5 ms
      a tick.
    - The movement system is 6.5 of the 6.6 ms of a settled tick:
      0.3 ms of rebuild, 5.5 ms of `move_and_slide`, with 4,200 of the
      5,000 moves stopped in a jammed crowd, and about 0.6 ms from
      `set_position`.
    - This meets ADR-0021's revisit trigger. Roadmap task M4.8 makes
      collision faster before the M4 exit.
  - The facade gains nadir-ecs, nadir-scene and nadir-collision as
    dependencies, and nadir-bench gains the facade (both allowed by the
    matrix).
- **Alternatives considered:**
  - Engine steps outside the schedule for the snapshot and the extract,
    as the loop sketch in `01-architecture.md` had them: the schedule's
    printout would not show them, and game systems could not be placed
    around them.
  - `PrevTransform` added by the game: entities spawned from prefabs,
    levels and saves would not be interpolated, and a forgotten one
    jumps.
  - A public `Collisions::set_position(entity, ...)` for games that move
    colliders after the engine: every game would have to remember it,
    where copying from `Transform` before the triggers costs one pass
    over the colliders.
  - Hash maps from collider ids to entities, refilled each tick: every
    collider hashed each tick, where only the few pairs that begin or end
    need looking up.
  - Making nadir-ecs's system-name guard public, so that engine steps are
    named in panics: a change to a fourth crate, for steps the game cannot
    make conflict.
  - Changing nadir-collision in this task to meet the budget: the change
    would spread over four crates. The user chose a separate task.
- **Revisit when:** a game needs systems that capture state, a second
  action set, contact events, or plugins (the API sketch's
  `add_plugin`); or M4.8 changes what `nadir::movement` asks of the
  collision crate.

## ADR-0023 — Tile layers live in a store the game owns, which the renderer reads beside the frame; chunks rebuild by revisions unique to the process; the frame's time is a Duration from the simulation clock

- **Status:** Accepted
- **Date:** 2026-10-27
- **Context:**
  - M4.5 asks for tile chunks: the `tile_chunk` shader, a chunk cache,
    culling and animated tiles; tall tiles as y-sorted sprites; and a
    hand-built map with a collision grid.
  - `render.md` gives the layer data to the facade or scene, and the
    renderer `TileChunkSet` GPU caches keyed by layer ID. `RenderFrame`'s
    `tile_layers` are "references to cached chunk sets + layer/depth
    info". It does not say how the renderer reaches the data.
  - `Renderer::render(device, assets, frame, output)` sees only the frame
    and the asset server. The asset server (M3.2) cannot hold an asset
    made in code, nor hand one out to change. Systems see only the
    `World`, and the renderer lives in the facade's loop, which skips
    drawing on modal frames and when there is no GPU.
  - `render.md` gives `RenderFrame.time` as `f32` seconds. An `f32` holds
    milliseconds exactly only up to 2^24, about 4.6 hours.
  - `FrameStats` is a public struct with no `#[non_exhaustive]`, built as
    a literal in nadir-bench and the facade's tests.
  - The user decided four points on 2026-10-27: the store beside the
    frame; four crates, with the chunk benchmark that `04-quality.md`
    requires; the time as a `Duration` from the simulation clock; and the
    sandbox's field as a hand-built map, with `stress-entities`' walls as
    a tile layer. The design critique (46 of 51 findings survived their
    refuters) led to the rest.
- **Decision:**
  - nadir-render holds the CPU side as plain data:
    - `TileSet { texture, columns, rows }`: a grid of equal tiles,
      numbered row by row. Its `block_uv(index, size)` gives a tall tile's
      sprite region.
    - `Tile { index, frames, frame_ms, flip }`: an animation is
      consecutive tiles, picked in the shader from the frame's time.
    - `TileLayer`: square cells of `tile_size` world units from an
      origin, as `TileGrid`'s, cut into chunks of `TileLayer::CHUNK` = 32
      cells a side.
    - `TileLayers`, a generational store handing out `Handle<TileLayer>`.
    - `TileLayerDraw { tiles, layer, depth }` in the frame.
  - **Breaking:** `Renderer::render` takes `tiles: &TileLayers` beside the
    asset server. The facade inserts a `TileLayers` resource and passes it.
    A game adds its layers to the resource, and pushes a `TileLayerDraw`
    for each to draw in an `Extract` system.
  - **Revisions:** each chunk of a layer has a revision, a `u64` from one
    counter for the whole process. A new layer takes a fresh one, and each
    `set` that changes a cell gives its chunk a fresh one.
    - The renderer packs a chunk when the view first shows it, and again
      only when its revision differs from the one it built. Frames that are
      not drawn need nothing.
    - A layer replaced in place, or a store replaced whose handles come
      again, can never pass for the chunks already built.
    - The renderer frees a layer's chunks at its first frame after the
      layer leaves the store.
  - **GPU:**
    - Each non-empty chunk has a `Static` buffer of 1,024 tile instances,
      made when it first has tiles.
    - An instance is six `f32`s: the cell, then the tile's index, frames,
      frame length and flip bits.
    - The `TileLayer` uniform block packs the snapped origin, the tile
      size, the tile set's grid, a placeholder flag, and the time in
      milliseconds as a `uint` (bit-exact). It is set once per layer, and
      there is one draw per visible non-empty chunk.
    - The shader does the frame and tile arithmetic in `uint`.
  - **Culling:** the view's world rect, a tile wider all round, to the
    chunks whose cells overlap it. Touching its far edge does not count.
    For 16-pixel tiles at 480 × 270 that is at most 2 × 2 chunks per
    layer.
  - **Order:** a tile layer sorts as a sprite at `SortMode::Fixed(depth)`
    in its layer, before the sprites of the same layer and depth. It goes
    into the sorted sprites at its position, splitting a batch it falls
    in. The sprite program, buffers and texture are bound again after it.
    `FrameStats` gains `tiles` and `chunks`. Its `batches` counts the
    sprite draws made; `SpriteBatcher::stats` still counts before any
    split.
  - **Textures:** a layer whose tile set's texture is loading is not
    drawn. A failed one shows its placeholder, all of it in every tile,
    when the server shows placeholders, as sprites do.
  - **Time:** `RenderFrame.time` is a `Duration`, which `clear()` leaves
    alone. `App::update` sets it before the frame stages from the
    `FixedClock`: its ticks and `alpha`. So whatever slows or pauses the
    clock (M7.12) slows or pauses tile animation. The shader gets the
    milliseconds modulo 2^32, so they wrap after 49.7 days.
  - **Tall tiles:** these are sprites of a tile set's block, y-sorted by
    their feet. The sandbox spawns them as entities; the level importer
    (M5.10) will emit them.
  - **Crates:** nadir-render, the facade, the sandbox and nadir-bench,
    four crates with the user's agreement. nadir-bench adds
    `tile_chunk_rebuild`, which `TileLayer::pack_chunk` makes public.
- **Consequences:**
  - Steady frames allocate nothing. The facade's `steady_frames` test now
    draws a tile layer of animated tiles across a chunk corner.
  - A tile set must be a whole texture cut into equal tiles, with no
    margin or spacing. Pixel-perfect tiles need a whole tile size, and a
    texture whose size is a whole multiple of the grid, as for sprites.
  - `tile_chunk` has GLSL only; its MSL comes with M10.3, as for the other
    programs.
  - A layer's tile set and origin reach the shader only as uniforms, so a
    setter for either would need no repacking. There is none yet: they
    are fixed when a layer is made, and a new layer packs anew.
- **Alternatives considered:**
  - The store as a field of `RenderFrame` that `clear()` keeps: no
    signature change, but the frame would mix per-frame lists with state
    that lasts, and `clear()` would mean two things.
  - `Rc<RefCell<TileLayer>>` in each draw: shared mutable state in the
    frame.
  - Tile layers as assets: needs the asset server to take assets made in
    code and to hand them out to change, a fifth crate, before M5.3
    rewrites that server.
  - Revisions counted per layer from 0: a layer replaced in place, or a
    store replaced, filled in the same order, keeps drawing the old
    chunks.
  - One buffer per layer for every chunk: memory for chunks never shown,
    and a zero-size buffer for an empty layer.
  - `f32` seconds for the time: milliseconds drift after hours.
  - Wall-clock time: tile animation would not follow the simulation's
    pause and time scale.
- **Revisit when:** a tile set is cooked into a shared atlas page, or
  carries LDtk padding or spacing (M5.4, M5.10); a level's layers are too
  many to draw a layer at a time; or the asset server can hold layers.

## ADR-0024 — Clips live in a store the facade owns; an Animator plays one in a frame stage on the simulation clock; Facing mirrors a sprite that faces left

- **Status:** Accepted; what `nadir::animate` writes (a frame's size and pivot too), the flip about the quad's center, and clips only by handle, are superseded by ADR-0035; ADR-0038 reflects `Animator` as its clip's name (M5.8)
- **Date:** 2026-10-28
- **Context:**
  - M4.6 asks for the `Animator` component and clips, hand-defined until
    M5, a frame-stage system, and a flip by `Facing`.
  - `01-architecture.md` puts animation playback in frame stages. Events
    sent there reach only frame readers: a tick clears its buffer before
    fixed systems run (`ecs.md`).
  - The asset server cannot hold an asset made in code (ADR-0023). M5.6
    will import clips from Aseprite, and M5.10 names one in a prefab
    (`"Animator": { "clip": "anim/slime_idle" }`). M5.4 trims frames in
    the atlas.
  - `RenderFrame.time` follows the `FixedClock` (ADR-0023). Animated tiles
    pick their frame from it.
  - The user decided four points on 2026-10-28: clips in a store in the
    facade; clip time from the simulation clock; `Facing::Left` mirrors
    and the other ways unmirror; and the sandbox's people walking, with
    `Facing` in place of its hand-written flips. The design critique (37
    of 43 findings survived their refuters) led to the rest.
- **Decision:**
  - **Clips:** the facade has `Clip`, `ClipFrame`, `Playback` and
    `Clips`.
    - A `ClipFrame` is a region of a texture shown for a `Duration`. It is
      `#[non_exhaustive]` and made with `ClipFrame::new`, so that a trimmed
      frame's size and pivot can be added later.
    - A `Clip` is frames in order, and `Playback::Loop` or
      `Playback::Once`. `Clip::new` panics on no frames, a frame of zero,
      or frames longer than a `Duration` holds in all.
    - `Clip::frame_at(elapsed)` gives the frame shown at a time:
      half-open frames, wrapped by the duration for `Loop`, and the last
      from the end on for `Once`.
    - `Clips` is a generational store handing out `Handle<Clip>`, a
      resource that `App::new` adds. It is the only source of
      `Handle<Clip>`: a clip is never an asset of the asset server too,
      whose handles index another arena.
  - **Animator:** a component of a clip handle, a time into the clip, and
    whether a `Once` clip finished. `new`, `starting_at(clip, elapsed)`,
    `play(clip)` (which goes on if the clip is already playing) and
    `restart()`.
  - **`nadir::animate`**, first in the frame stage `Animate`:
    - Each frame it advances every animator by the change in
      `RenderFrame.time` since the last frame. So clips slow, stop and step
      with the clock, as tiles do. An animator that starts is advanced on
      its first frame by that frame's whole step.
    - It writes the shown frame's texture and uv into the entity's
      `Sprite`. An animator whose clip left `Clips` stays as it is, after
      one warning.
    - It sends `AnimationFinished { entity, clip }` once, on the step at
      which a `Once` clip reaches its end. It is sent again only after
      `restart`, or after `play` of another clip.
    - Then it sets `flip.x` of the Sprite of every entity with a `Facing`:
      true for `Left`, false otherwise. It leaves `flip.y` alone.
  - **Facing:** a reflected unit enum, `Down` (the default), `Up`, `Left`
    or `Right`. It is registered by `App::new`: simulation state, set in
    fixed systems. An entity with no `Facing` keeps the flip its game
    gives it.
  - **Frame state:** an animator's time and finished flag, and the
    texture, uv and flip that `nadir::animate` writes, move once a frame.
    Fixed systems may call `play` and `restart`, but must not decide
    gameplay by them.
  - **Crates:** the facade, the sandbox and nadir-bench.
    - The sandbox's people stand or walk four frames from a new sheet
      (`person.qoi`, 60 × 20) and the atlas, now 128 × 64.
    - nadir-bench adds `facade_frame_10k`.
- **Consequences:**
  - Steady frames allocate nothing: the real-loop `steady_frames` test
    animates its 10,000 walkers, and `steady_animation` sends and replays
    2,500 finishes a cycle in frames of fixed lengths.
  - A frame-stage send also fills the event's tick buffer until the next
    tick. Its peak is the finishes of the step of the last frame that ran
    a tick, and of the frames without a tick after it: less than a tick
    plus that step. That is up to two ticks' worth at 60 frames a second
    (a frame that straddles a tick runs none or two), and up to 250 ms and
    a tick of clips after a hitch.
  - After a hitch (a frame counts for at most 250 ms), early frames of a
    clip can be skipped, and a `Once` clip no longer than the step ends on
    its first frame.
  - An animator's phase counts from the frame that first sees it.
    `Animator::starting_at(clip, RenderFrame.time)` keeps a looping clip
    in step with tiles of the same frame lengths, to the millisecond
    their time is rounded to.
  - Readers of `AnimationFinished` run in frames. A spawn or despawn they
    make lands at a tick that depends on frame timing, so the world hash
    (M4.7) must leave such cosmetic entities out, or games time them in
    ticks.
  - `Animator` is not reflected: its clip is a handle (M5.10). Its time is
    transient: saves rebuild it (`scene.md`).
  - `Facing` mirrors only its own entity's Sprite, about the quad's center
    (render's flip): a `Parent`'s child needs its own `Facing`, and its
    offset is not mirrored.
- **Alternatives considered:**
  - Clips as assets, through a new `AssetServer::add`: a second crate now,
    and `Clip` would need an `Asset` impl that cannot decode until M5.6.
  - `&'static [ClipFrame]` clips: no store, but M5.6 could not load clips
    without breaking the API.
  - Advancing by `Frame::dt`: clips would keep playing while the
    simulation is paused, out of step with the tiles.
  - Advancing a new animator by zero on its first frame: frame 0 always
    shows, but every clip then lags the clock by a frame, and
    `starting_at` could not match the tiles.
  - Up and Down keeping the last flip: side-only art works with no game
    code, but the flip would depend on history, and asymmetric up and down
    art could come out mirrored.
  - Four phase-shifted copies of a walk clip for the crowds: three clips
    with nothing new in them, which an Aseprite export (M5.6) would not
    have.
- **Revisit when:** a clip's frames are trimmed in the atlas (per-frame
  size and pivot, and mirroring about the pivot, M5.4 and M5.6); a game
  needs held items that follow their root's `Facing`; or the asset server
  can hold assets made in code.

## ADR-0025 — The facade plays replays a tick ahead in place of the live input; the world hash is FNV-1a of the reflected components; the determinism test runs a game of its own against one hash file for every system

- **Status:** Accepted; ADR-0038 has the hash leave out what `nadir::animate` writes of every `Sprite`, through a context for a hash (M5.8); ADR-0106 lets tick systems turn by nadir-core's own `math::sin_cos`, the same bits on every system (M13.1)
- **Date:** 2026-10-28
- **Context:**
  - M4.7 asks for a headless run mode, input recording in the sandbox, a
    world hash through reflection, and `nadir/tests/determinism.rs` with a
    stored recording and hash sequence. The test must fail when a system
    is made nondeterministic.
  - `04-quality.md` scoped determinism to the same build and the same
    system.
  - The facts:
    - The sandbox is a binary crate, so the facade's tests cannot run its
      field.
    - nadir-input's `InputPlayer` borrows its bytes, and its end shows only
      on the read after its last tick.
    - `World` cannot list its entities.
    - KBJ is not built (M5.2).
    - The engine's tick systems use only exactly rounded float operations,
      but `min`, `max` and `clamp` may give either zero, and NaN bits vary,
      from one processor to another.
  - The user decided four points on 2026-10-28:
    - the test runs a game of its own, from the facade's public API;
    - three crates (nadir-scene, the facade and the sandbox), the App
      taking a `'static` player;
    - one stored hash file for all three systems;
    - the sandbox records, replays, and replays headless.
  - The design critique made 61 points, and 60 survived their refuters.
    They led to the rest.
- **Decision:**
  - **The world hash** is `TypeRegistry::hash_world(world, cx)`, with
    `Registration::each` (a type's components in storage order) under it.
    - It is a 64-bit FNV-1a of a byte form: for each type in registration
      order, its name; then for each component, the entity's index and
      generation and its `to_value` with `cx`.
    - Values are written as tag bytes and contents, with lengths and counts
      first. Floats count by their bits, but zeros of either sign count as
      one, and so do all NaNs.
    - It takes the `ReflectContext`, so that the asset server (M5.10) and
      the SaveId map (M9.4) can reach it without a break.
    - Components of types not registered, and resources, are not in it.
    - `nadir::world_hash(world)` takes it with the engine's context.
      `App::world_hash()`, the sandbox and the test's whole-world column
      call it, so later context slots reach them. The test's per-type
      columns build a context of their own, which must get the same
      slots.
  - **Replays:** `App::play_replay(InputPlayer<'static, A>)` comes after
    `add_actions::<A>`.
    - From the next tick on, each tick's `ActionState<A>` is the replay's
      next tick, swapped in from a state read one tick ahead. The live
      input is latched into a set of its own, so `Input` keeps its ticks
      and nothing of it reaches the actions.
    - The resource `Replay` says how far it got: `Playing { ticks }`,
      then `Ended { ticks }` as soon as the last tick has run, or
      `Failed { ticks, error }` when the next cannot be read (logged). The
      ticks after it are latched live.
    - `add_actions` while a replay plays panics. So does `play_replay`
      before the game's actions are added, or with another set.
    - The pointer and the wheel stay live: replays do not hold them.
  - **The headless run** is `App::update` in frames of one tick, with no
    window. It runs every frame stage, logs only to the standard error, and
    finishes no asset load: tick systems must not depend on load state.
  - **The test** (`crates/engine/tests/determinism.rs`):
    - The game: a player steered and dashing, 200 walkers on a walled grid
      of tiles, a tenth of them triggers, and pickups dropped near the
      player, all from one seeded `Pcg32` (now re-exported by the facade).
    - The fixtures: `tests/determinism/replay.nrpl` and `hashes.txt`, the
      hash before the first tick and after each, whole and by type. They
      come from a live run of a scripted input in frames of mixed lengths.
      `NADIR_BLESS=1` writes them, after it checks two live runs alike and
      their replay at three other pacings.
    - The checks:
      - two live runs in one process agree, so nondeterminism shows
        without the fixtures;
      - the live run matches the fixtures;
      - the replay matches them in frames of one tick, of seven (whose last
        runs live ticks past the end) and of mixed lengths, so the world
        cannot depend on how ticks fall into frames;
      - the run covers dashes, pickups, reused entity slots and trigger
        entries;
      - the walkers moving in another order give other hashes.
    - On a mismatch it names the first tick and the types that differ, and
      writes the hashes found under the build's test output, a file for
      each check.
  - **The sandbox:**
    - `--record FILE` writes each tick as it comes.
    - `--replay FILE` plays one in the window, then the keys take over.
    - `--headless` plays one with no window.
    - Recording and replaying each log the ticks and the world's hash after
      them.
  - **Crates:** nadir-scene, the facade, the sandbox.
- **Consequences:**
  - One `hashes.txt` serves Linux, Windows and macOS only while the tick
    path keeps these rules:
    - no `sin`, `cos`, `atan2`, `powf`, `exp` or the like (so not
      `Vec2::from_angle` or `angle`);
    - no iteration of a `FastHashMap` or `FastHashSet`, whose order is
      fixed per target only;
    - no state whose bits a zero's sign or a NaN could set.

    The sandbox's stress scenes use `sin` and `cos`, so their hashes hold
    on one system only. If a system's CI run disagrees, the fallback is
    files per target (`hashes.<os>-<arch>.txt`, chosen by
    `std::env::consts::{OS, ARCH}`), made from the hashes the failure
    prints: the differences named above come from the processor. CI runs
    x86_64 Linux and Windows and arm64 macOS; x86_64 macOS is not run.
  - A game replays alike at any frame rate only if its frame systems write
    no reflected state and spawn or despawn nothing, and its tick systems
    read nothing that frames set (an `Animator`'s time, the `Sprite` fields
    that `nadir::animate` writes, `TickStats`). A frame spawn shifts
    the entity slots, and through collider ids the trigger order, of later
    tick spawns. So leaving cosmetic entities out of the hash, which
    ADR-0024 offered, is not enough: games spawn them in ticks.
  - The handover from a replay to live keys loses edges: an action held
    in the replay's last tick is not just released, and a key held through
    it is held but not just pressed. nadir-input would need a way to latch
    from a given state.
  - Each new reflected type, or change to the simulation's results,
    changes `hashes.txt`: bless it again, and say why. An unchanged file
    shows that results stayed bit for bit.
  - The sandbox's `--record` hashes the world after each frame that ran a
    tick, which allocates and takes time (about 16 ms a frame for
    `stress-sprites` in a debug build), so a recording run's frame rate
    and allocations are not the scene's own. It logs its ticks and hash
    when the window is closed; after a crash or a kill its file keeps
    every tick, but nothing is logged. The replay plays in the scene it is
    given, as nothing in a replay names one.
- **Alternatives considered:**
  - The sandbox as a library, with the test in its crate: the test would
    replay the real field, but the Verify line and `04-quality.md` name the
    facade's test.
  - An `InputPlayer` that owns its bytes, in nadir-input: no leak, but a
    fourth crate.
  - Finding the end on the tick after the last: that tick runs live, so a
    headless hash would be one tick late.
  - Hashing only stored per-system hashes, or comparing on Linux alone:
    safer for CI, but nothing would catch a difference elsewhere.
  - Leaving cosmetic entities out of the hash by a tag: frame spawns still
    shift later ids.
  - A canonical entity numbering in the hash: independent of slots, but it
    would hide an id divergence until it changed a value. Saves (M9.4) may
    need it.
- **Revisit when:** CI disagrees with `hashes.txt` on another system;
  M5.10 reflects `Sprite`, whose frame-written fields must stay out of the
  hash; M8.4 changes the replay format or needs edges across a handover;
  or M9.4 compares a world across a save and a load.

## ADR-0026 — `move_and_slide` gathers a move's solids once and takes contacts from the first pass; hash entries hold their bounds; moves end where per-sweep queries put them

- **Status:** Accepted
- **Date:** 2026-10-29
- **Context:**
  - ADR-0022 measured the facade's 5,000-entity tick at 6.3 ms on the
    i7-11800H, against the M4 exit budget of 4 ms on min-spec. That met
    ADR-0021's revisit trigger. Roadmap task M4.8 makes collision cheaper
    and keeps ADR-0021's rules.
  - Counted in one jammed tick of `facade_tick_5k`:
    - 10,000 axis sweeps, of which 7,511 were stopped. Each stopped sweep
      asked for its solids a second time, for the contacts.
    - 16,438 hash queries returned 193,550 candidates, of which 49,218
      overlapped the mover across its motion.
  - M4.8 named three ways:
    - gather the hash's candidates once per move;
    - find the contacts in the first pass, or skip that pass;
    - re-bucket moved colliders, which needs an ADR because it changes
      ADR-0021's `set_position`.
  - A design critique, with each point checked by a refuter, found two
    gaps in the first design:
    - A margin scaled to the mover alone drops giants kept aside, whose
      edges round by pixels.
    - Negative sizes break the overlap argument.

    The critique also found that the existing tests and the determinism
    hashes caught none of nine planted bugs in the gather.
  - The user decided on 2026-10-29:
    - all three steps below;
    - an old defect in `CollisionWorld::candidates`, found by the
      critique, goes to the backlog.
- **Decision:**
  - **One query per move.** `move_and_slide` gathers, once, the solid
    colliders on its mask, other than its own, whose bounds overlap the
    box round the collider at both ends of the move.
    - The box is grown by a margin of 1 px plus 2^-16 (128 f32 steps) of
      the largest coordinate rounding could involve: the box's own, plus
      the widest collider in the hash. The hash records that width at each
      rebuild. It is usually under 1,024 cells, but cells past the `i32`
      range saturate, so a collider there can be any width.
    - Colliders kept aside, which can be wider, are all gathered.
    - A negative size counts as its absolute value.
    - Each sweep then scans its tiles, as before, and offers those
      colliders.
    - The gather holds up to 32, in a fixed array on the stack. A move
      with more near it asks the hash on each sweep, as before. So does a
      mover of negative or not-a-number size, or whose box is not finite.
  - **Contacts from the first pass.** A sweep remembers up to 16 solids
    that would stop it, and where. Those within `EPSILON` of where it stops
    are its contacts, in the order the second pass would have found them.
    A sweep that more than 16 would stop, anywhere along it, takes the
    second pass.
  - **Bounds in the hash.**
    - Each hash entry holds the bounds its collider was hashed with, so
      entries grow from 12 to 28 bytes.
    - `CollisionWorld::near_candidates` serves the gather. It passes over
      a hashed collider whose hull misses the region grown by the drift
      plus 2^-16 of it. A collider not moved far is within the drift of
      where it was hashed, up to rounding.
    - Other queries are unchanged.
  - **The contacts' order.** Within a sweep the tiles come row by row,
    then the colliders, in an order that is fixed but not specified. It
    may differ between a move with up to 32 solids near and one with more.
  - **No change to the public API**, nor to ADR-0021's rules or
    `set_position`.
  - **The moves end where per-sweep queries put them,** bit for bit, with
    two exceptions:
    - The sign of a zero coordinate can differ. The order of the solids
      can choose it when zero-width colliders meet at ±0, and the world
      hash takes zeros of either sign alike (ADR-0025).
    - Where rounding exceeds `EPSILON`, a sweep's own query, widened only
      by `EPSILON` and the drift, can miss a solid that its arithmetic
      stops at. The gather finds it and stops where the sweep's arithmetic
      says. Rounding exceeds `EPSILON` beyond about 2^17 px from the
      origin, or at a hashed solid whose half extent is 2^18 px or more
      (about 2^19 px wide), which cells over 512 px allow. This is the
      backlog's defect in `candidates`.
  - **Tests.** A crate-private `Shortcuts` turns each shortcut off, for:
    - a differential test of 15,000 random moves (`src/tests.rs`, about
      2 s in debug). Test-only counters show that moves fell back and that
      sweeps took a second pass.
    - giants kept aside, hashed in cells of 1e8 px, and hashed in one
      saturated cell, against the sweeps' own queries;
    - a solid whose edge rounds, to even, onto the gather's region at
      100,000 px. A margin of 0 would drop it; the margin's size rests on
      the argument above.
    - scenarios at the limits: a solid kept aside, 33 solids near with the
      stopper last, 17 stoppers at once, and a contact exactly `EPSILON`
      behind.
- **Consequences:**
  - On the i7-11800H, 2026-10-29: old and new runs interleaved, pinned to
    one core, medians of four rounds:

    | Benchmark | Old | New |
    | :- | :- | :- |
    | `facade_tick_5k` | 6.32–6.38 ms | 2.40–2.43 ms |
    | `collision_slide_5k` | 2.17–2.19 ms | 1.04–1.07 ms |
    | `collision_hash_5k` | 1.43–1.45 ms | 1.50–1.54 ms (about +4%) |

    - The hash bench is slower, by 3.7 to 7.5% round by round, because
      every query, and the rebuild, walk the larger entries.
    - In three full unpinned runs earlier that day, of the code before the
      review, every benchmark moved by up to ±12% from one run to the
      next. Those runs were not saved.
    - `bench/baseline.json` holds `facade_tick_5k` 2.39 ms and
      `collision_slide_5k` 1.05 ms, from a full run pinned to one core. In
      that run the other entries were 0.6% slower to 10.9% faster than
      their baselines, which were left as they were. `collision_hash_5k`
      read 0.4% slower.
  - Per step, as the critique measured `facade_tick_5k` on its prototype:
    the first-pass contacts alone gave about 4.0 ms; with the gather,
    3.2 ms; with bounds in the entries, 2.7 to 2.9 ms. For
    `collision_slide_5k`, the steps gave about 2.0, 1.7 and 1.4 ms. The
    code review's two changes took it the rest of the way:
    - all-zero fillers, so that the gather's array is filled by a
      memset;
    - a margin from the widest collider in the hash, rather than 1,024
      cells.
  - The sizes of the fixed arrays:
    - In a jammed tick, of the bench or of the stress scene, a move
      gathers at most 6 solids, and a sweep has at most 4 stoppers.
    - 1,000 dashes of 150 px in the bench's crowd gather up to 29, and
      take 5.8 ms against 13.6 ms before.
    - At 300 px, 621 of the 1,000 moves fall back, and 489 sweeps take a
      second pass. They take 11.5 ms against 19.5 ms.
    - Both arrays are zeroed each move and each sweep: the gather's by a
      memset, a sweep's by sixteen 16-byte stores. Nothing allocates:
      `steady_ticks` still counts 0.
  - `--scene stress-entities`, 12 s in release with `dev`:
    - Headless, timing 120 ticks after 120, 600 and 1,200 ticks of
      settling, `App::update` takes 2.50 to 2.63 ms a tick, against 5.81
      to 6.57 ms before.
    - In a window with `--no-vsync --fps 1000`, a tick takes 2.1 to
      2.3 ms. Before, it took 4.8 to 6.4 ms, settling near 5.7 ms.
    - With vsync at 60 frames a second, the old build reports 5.0 to
      5.5 ms after 8.0 ms in its first second. The new one swings from
      2.0 to 6.1 ms from one second to the next. The likely cause is
      Linux's `schedutil` governor lowering the clock under that light
      load. The clock was not recorded.
    - So a vsynced tick time measures the clock as much as the code.
      M11.6's min-spec measurement should say which governor ran.
  - The determinism test's `hashes.txt` is unchanged. Its game never
    reaches the cases the gather changes, so the differential test is
    what shows the moves unchanged.
  - The facade's `move_colliders` is untouched. ADR-0022's revisit trigger
    on what `nadir::movement` asks of the crate is not met.
- **Alternatives considered:**
  - Re-bucketing moved colliders: the drift, about 4.3 px in a jammed
    tick, now widens one query per move rather than up to four.
  - Smaller hash cells: with the gather, cells of 48 to 16 px were no
    faster than 64 px.
  - Skipping the contacts' pass when the caller wants none: an API change,
    for less than remembering the stoppers costs.
  - A scratch `Vec` behind a `RefCell`, which would make `CollisionWorld`
    not `Sync`, or a scratch argument, an API break, instead of fixed
    arrays with fallbacks.
  - Hashed bounds in a parallel array, or read from the hash's
    per-collider bounds: the critique measured both slower in the facade
    tick.
  - Turning a zero stop of -0.0 into +0.0: a single stopper at -0.0 would
    then differ from before instead.
  - A margin of the mover's scale alone: giants kept aside were dropped,
    as above.
- **Revisit when:** M11.6's min-spec machine measures `facade_tick_5k` or
  the stress scene over 4 ms a tick; a game's moves often fall back to
  per-sweep queries (more than 32 solids near, or more than 16 stopping a
  sweep); or the backlog fix to `candidates` lands, which ends the second
  exception.

## ADR-0027 — The PNG decoder reads every color type and depth, rejects damage libpng loads, rounds 16-bit samples, and reports the color chunks it ignores

- **Status:** Accepted; its rule that the cook warns for any chunk in `Image::ignored` is superseded by ADR-0031; its 120 s of CI fuzzing a target is superseded by ADR-0028 (30 s)
- **Date:** 2026-10-30
- **Context:**
  - M5.1 adds the cook tool's PNG decoder. The spec's subset left out
    grayscale at bit depths 1, 2 and 4. That is valid PNG, which every
    decoder must read, and optimizers (optipng, oxipng, pngcrush) write it
    for masks and two-tone art.
  - libpng 1.6, behind most tools artists use, loads several kinds of
    damage with a warning at most. Measured through GdkPixbuf 2.42.10 with
    libpng 1.6.43:
    - a bad CRC in an ancillary chunk
    - bytes after `IEND`, or after the image data's zlib stream
    - image data that inflates to more than the image needs, or an `IDAT`
      after another chunk once it has ended
    - a palette index past the palette, drawn black
    - `PLTE` in a grayscale image, after `IDAT` or after `tRNS`, or of a
      bad length as an RGB image's suggestion
    - `tRNS` in an image with alpha, after `IDAT`, twice, before the
      palette, of a bad length, or with more alphas than the palette can
      use
  - The spec said "ignored, with a single warning" for the color and text
    chunks, but the codec logs nothing and never knows a file's path.
  - The spec did not say how 16-bit samples become 8-bit.
  - `CodecError` gains a `Png` variant that exists only with the `png`
    feature. Cargo turns a feature on for every crate in a build that wants
    it, so an exhaustive `match` elsewhere could compile in one build and
    not another.
- **Decision** (the user chose the first three on 2026-10-30):
  - Read every PNG color type and bit depth, grayscale at 1, 2 and 4 bits
    among them.
  - Reject each kind of damage above with an error that names its byte.
    The module doc of `png.rs` and the PNG subset in
    `docs/subsystems/assets-and-codecs.md` list each difference from libpng
    that was measured. Accept what libpng accepts and is harmless: a
    palette longer than the bit depth can index, a palette `tRNS` with no
    alphas, and a `tRNS` value past the bit depth, read in the depth's bits
    (libpng warns about the last two). One case goes the other way: image data
    that reaches further back than its zlib header's window decodes as
    written, as zlib does given its largest window, where libpng rejects
    it.
  - Round a 16-bit sample to the nearest 8-bit value, `round(v / 257)`.
    libpng's `png_set_strip_16` truncates; Go's image/png gives the exact
    16-bit values, which round the same way.
  - `png::decode` names the ignored color and text chunks in
    `Image::ignored`, and the cook tool (M5.4) warns once for a file that
    has any. `cICP`, `mDCV` and `cLLI`, from the PNG Third Edition, join
    the list: they say the colors are not sRGB.
  - Mark `CodecError` `#[non_exhaustive]`. Nothing outside the codec
    matched it exhaustively.
  - Commit the generator of the test vectors,
    `crates/codec/tests/png/make_vectors.py`. It is the repo's first
    Python file: it uses only the standard library, and nothing runs it
    but a person adding a vector.
  - Keep CI's fuzzing at 120 s a target. M5.2 sets a total budget, or adds
    the nightly job that `docs/04-quality.md` describes.
- **Consequences:**
  - Optimized art cooks. A damaged export fails with the byte at fault, and
    is exported again rather than cooked as libpng would show it.
  - A file that every viewer opens can still be refused, for one of the
    reasons listed.
  - 16-bit art differs from libpng's reading by at most 1 in a channel.
  - Of the 4,033 PNGs on the development machine and the 48 of Go's
    PngSuite copy and test data, the decoder and Go's image/png decode
    every file both accept to the same pixels. Each file one of them rejects is broken on
    purpose; the only one the decoder alone rejects is Go's
    `invalid-palette.png`, for its palette index.
  - A `match` on `CodecError` outside the crate needs a wildcard arm.
  - Decoding holds the inflated image data beside the pixels, up to 2.25
    times their size (16-bit RGBA one pixel wide), so up to 3.25 times
    `max_decoded_bytes` in all; and a copy of the compressed image data
    when it is split over several chunks, as libpng's exporters split it.
    The field's doc says so.
- **Alternatives considered:**
  - Rejecting grayscale below 8 bits, as the spec had it: the cook would
    refuse optimized art.
  - libpng's leniency: damaged art would be cooked as libpng happens to
    show it, without a word.
  - Truncating 16-bit samples as libpng does: rounding is nearer, and
    matches Go's exact values.
  - Logging the warning in the codec: it could not name the file, and
    could not be tested by value.
  - Defining `Png` and `png::ErrorKind` without the feature: the `png`
    module would exist half-way without it.
  - A README of recipes in place of the generator: nobody could add a
    vector, or check one, without writing a generator again.
  - Converting 16-bit RGBA in place to keep the peak near the image data's
    size: more code, for a cook tool that runs on development machines.
- **Revisit when:** an export from the team's own tools (Aseprite first) is
  refused by one of these rules; the cook needs color management, so that
  a non-sRGB `iCCP` or `cICP` must be honored; or decoding a source image
  runs a development machine out of memory.

## ADR-0028 — The fuzzer builds optimized and runs 30 s a target in CI; KBJ has one encoding per value and keeps every float; the WAV and BMFont readers are strict

- **Status:** Accepted
- **Date:** 2026-10-31
- **Context:**
  - M5.2 adds four parsers, KLZ, KBJ, WAV and BMFont, each with a fuzz
    target. CI fuzzed each target for 120 s in the Linux job, whose limit
    is 30 minutes: 8 targets would take 16 minutes. `cargo xtask` built the
    fuzzer in the dev profile, where `png` ran 6,453 inputs a second; at
    `opt-level = 3`, with the dev profile's overflow checks and debug
    assertions, it runs 94,798. A nightly job of 30 minutes a parser is
    M11.7's.
  - The spec gave KBJ's grammar only. A grammar like it allows several
    encodings of one value: LEB128 numbers padded with empty groups, and
    NaNs with any payload. Reflection writes non-finite floats as
    `Value::Float`, which JSON text writes as `null` (ADR-0020), and saves
    (M9.4) and cooked data are KBJ.
  - libsndfile, behind most tools that read WAV, also reads 8-bit and
    32-bit integer PCM, takes a frame's size from the bit depth whatever the
    block alignment says, and reads a file whose RIFF size is wrong, as a
    file written to a pipe or cut short has. Of 294 WAV files on the
    development machine, 5 are 8-bit or 32-bit integer and 1 has a wrong
    block alignment; the other 288 decode to libsndfile's samples, bit for
    bit. GStreamer writes odd 24-bit data without its pad byte.
  - BMFont's text format has dialects. AngelCode's BMFont writes ids as
    code points, or as bytes of a code page (`charset="ANSI"`), can pack
    four glyph sets into a page's channels (`packed=1`), and writes its
    fallback glyph as id −1. Hiero writes `unicode=0` with code points.
    Snowb writes `unicode=1` beside a charset that lists the ids, and can
    write fixed-point advances (`xFpBits`). Distance-field generators write
    fractional numbers and a `distanceField` line. The text pipeline draws
    glyphs as an alpha mask times a tint (`render.md`).
- **Decision** (the user chose the fuzzing budget, KBJ's floats and the
  WAV subset on 2026-10-31):
  - `cargo xtask` builds with a new `[profile.xtask]`: the dev profile at
    `opt-level = 3`. CI fuzzes each target for 30 s. A hang is an input
    that takes more than 2 s, not 10, and each target reports its slowest
    input. The nightly job stays with M11.7.
  - Following from that, the `png` target decodes to 16 MiB of pixels at
    most, so that no valid input comes near the hang limit.
  - KBJ has one encoding per value, and `decode` accepts only that: no
    LEB128 number with more bytes than it needs, and no NaN but the quiet
    NaN `0x7ff8_0000_0000_0000`, which `encode` writes for every NaN.
    Infinities, −0.0 and subnormals are stored exactly. `encode` takes the
    `Limits` and refuses, with `CodecError::KbjEncode`, a value `decode`
    would reject: the same key twice, or nesting, entries or a string past
    a limit. Decoding reserves at most 1,024 entries ahead for each array
    or object, since the containers open at once all claim the same bytes.
  - The WAV reader is strict: 16- and 24-bit PCM and 32-bit float only,
    each plain or extensible, mono or stereo; the block alignment must be
    the format's; the RIFF size must be the file's, with or without the
    pad byte of an odd form. It stops reading at `data`, so a missing pad
    byte after odd data does not matter. Errors for a format it refuses say
    to export again.
  - The BMFont reader is strict: the text form only; ids are code points
    when `unicode=1` or `charset` is empty, Windows-1252 bytes for
    `charset="ANSI"`, and any other charset is refused; `packed=1`, a
    non-zero `xFpBits`, fractional numbers and `distanceField` are refused;
    every page needs a `page` line. Unknown keys are ignored, unknown tags
    refused. Id −1 is kept as `Font::fallback`.
  - A KLZ stream ends with a block of literals only, whose token's match
    half is 0; a stream that ends after a match is refused. What the
    encoder writes is not part of the format.
  - Commit the generators of the KLZ and WAV vectors beside them, as
    ADR-0027 did for PNG: standard-library Python, which nothing runs but
    a person adding a vector.
- **Consequences:**
  - CI's fuzz step takes about 4 minutes for 8 targets and tries more
    inputs than 16 minutes in the dev build would, but for `klz`, which
    compresses each input and runs only about 3.4 times as fast optimized.
    A first `cargo xtask` builds xtask, nadir-core and nadir-codec again,
    optimized, in `target/xtask/`; the checks it runs (`cargo test`,
    `cargo clippy`) keep their own profiles.
  - An input that is slow only without optimization is less likely to
    reach the hang limit. The lower limit and the slowest-input report
    make up for some of that; the nightly runs (M11.7) for more.
  - With the game's limits, a valid PNG at the 64 KiB input cap that
    inflates to an 8192 × 8192 image took the `png` target 1.3 to 2.1 s, as
    long as the hang limit. The target therefore decodes to 16 MiB of
    pixels at most (2048 × 2048 RGBA), where its slowest valid input,
    16-bit RGBA interlaced, takes 325 ms: a sixth of the limit.
  - A KBJ file decoded and encoded again gives the same bytes, so two
    files that hold one value are one file, as the pack's dedup by content
    hash needs. A save keeps its floats, which JSON text does not: that
    answers ADR-0020's trigger for non-finite floats in saves, and ADR-0020
    stands for text. `kbj::encode` can fail, and callers handle it.
  - Some WAV files that libsndfile reads are refused, among them jsfxr's
    exports, which are 8-bit unless asked otherwise, and files written to a
    pipe. They are exported again rather than cooked.
  - Some fonts are refused: other code pages, packed and distance-field
    fonts, and fonts without `page` lines (5 of 5 BMFont files on the
    development machine, which are DDS-paged game fonts).
  - The repo has three Python files, all vector generators.
- **Alternatives considered:**
  - A nightly job now: it is M11.7's, 8 targets of 30 minutes run one
    after another take 4 hours, and with a fixed seed every night repeats
    the last.
  - Keeping 120 s in the dev build: 16 minutes of the job's 30.
  - KBJ writing non-finite floats as `null`, as JSON text does: a save
    would lose them. Accepting any NaN payload and padded numbers: two
    files for one value, and decoding then encoding would not give the
    bytes back.
  - Reading 8-bit and 32-bit integer WAV, and taking the block alignment
    from the bit depth, as libsndfile does: more paths for formats every
    tool exports differently in seconds. Reading a wrong RIFF size to the
    end of the file: a file cut short would cook without a word.
  - Packed and distance-field fonts: the text pipeline would need a
    channel select and an SDF shader, which no task asks for.
- **Revisit when:** a fuzz run longer than CI's finds a bug that 30 s
  missed, or the hang limit fires on an input that is correct; a save
  needs a NaN payload; a tool the team uses can export only a WAV format
  or font this refuses; or the game wants distance-field text.

## ADR-0029 — CI records the sandbox and publishes a demo page at jabbott.dev/Nadir/; a features file covers the roadmap

- **Status:** Accepted; what its download packs, and the sandbox's fallback to the workspace's `assets`, are superseded by ADR-0033; ADR-0072 adds an instructions page, a developer's guide, that the demo page's Instructions button opens; ADR-0088 makes the page a site of a home page and four sections, with a header and footer of its own, and replaces its two hand-drawn diagrams with every diagram of `diagrams/`, drawn by `xtask`
- **Date:** 2026-10-31
- **Context:**
  - The user asked for a CI/CD workflow that deploys a working demo of
    the engine showing its features. The page should match jabbott.dev's
    style and list the features, each with a description, below the demo,
    and it should update by itself with each build and its features.
  - The engine is desktop-only, with no web or WASM build (ADR-0001), and
    so far runs only on Linux: M1.5 and M1.6 are open.
  - GitHub Pages already served `https://jabbott.dev/Nadir/`: Jekyll
    rendered `main`'s README there, and jabbott.dev's Deployments menu
    links to it.
  - `docs/04-quality.md` allowed only `actions/checkout`, `actions/cache`
    and the artifact actions, with `contents: read` outside release jobs.
    A Pages deployment needs GitHub's Pages actions, with `pages: write`
    and `id-token: write`.
  - CI already draws offscreen on Mesa's llvmpipe, for the goldens.
- **Decision** (the user chose on 2026-10-31: the demo recorded in CI,
  replacing the page at `/Nadir/`, a features file with a check, and
  jabbott.dev's live stylesheet):
  - **A recording, not a web build:** ADR-0001 stands.
    - `App::offscreen(size)` runs a game with no window. Each
      `Offscreen::frame(elapsed, events)` updates, draws into a render
      target on an offscreen context, and returns the pixels.
    - The sandbox's `--capture DIR` draws 600 frames, one tick each (10 s),
      at the virtual resolution, 480 × 270. It writes them raw, with a
      `capture.json` of the run's numbers.
    - In the field, a fixed list of key presses in the code walks the
      person. A committed replay would need recording again whenever the
      action map changed; `--replay` still plays one in its place.
  - **`cargo xtask site [--out DIR]`** builds the page into
    `target/site`, running external tools but making no network calls.
    `DIR` must be new, empty, or one an earlier run made and marked, and a
    run removes only what an earlier one wrote. It:
    - checks the features, and builds the sandbox in release;
    - captures `field`, `stress-sprites` and `stress-entities`;
    - encodes each with GStreamer (`gst-launch-1.0`) into a VP9 WebM, at
      twice the size with nearest-neighbor scaling, and a PNG poster;
    - packs the sandbox with `assets/` into a Linux x86_64 `.tar.gz` with
      `tar`, with its SHA-256 from `sha256sum` and the oldest glibc it runs
      on, read from the version names in the executable;
    - and fills `site/index.html` from `git`, `cargo metadata`, the
      roadmap, the features and the captures, beside `site/nadir.css` and
      `site/nadir.js`.
  - **`.github/workflows/pages.yml`:**
    - It runs after CI succeeds on a push to `jabbott-iii/Nadir`'s `main`
      (`workflow_run`), or by hand from `main`.
    - A gate job, which waits in no queue, skips a commit `main` has moved
      past. The build and the deploy then each wait in a queue of their
      own, so a run that will not publish never displaces one that will.
    - A run by hand publishes only a commit whose push to `main` CI passed,
      as the page says; its gate has `actions: read` to find that run.
    - It builds the commit CI passed on `ubuntu-latest` with `contents:
      read`, checking `main` again when the build starts. The build and the
      deploy run only in the attempt whose gate let them through: "Re-run
      failed jobs" keeps the gate's old answer and skips them, and "Re-run
      all jobs", which asks the gate again, or a run by hand is how to
      retry. Each attempt uploads its own artifact, `github-pages-<attempt>`,
      since a run's artifacts include every attempt's and
      `actions/deploy-pages` refuses two of one name.
    - Only its deploy job has `pages: write` and `id-token: write`.
    - It may use `actions/upload-pages-artifact` and `actions/deploy-pages`,
      pinned by SHA, besides the actions `ci.yml` may use.
    - The repository's Pages source becomes "GitHub Actions".
  - **`docs/features.jsonc`** lists the features, each with an area, a
    description and the roadmap tasks it needs. The page marks each one
    shipped, in progress or planned from the roadmap's ticks.
    Each feature also lists, as `ticked`, the tasks that were ticked when
    its summary was written. `cargo xtask features`, part of `ci`, fails
    when a ticked task belongs to no feature, a feature names a task the
    roadmap lacks, or a feature's `ticked` is not what the roadmap ticks:
    ticking a task means bringing its feature's summary up to date.
  - **The page loads jabbott.dev's own stylesheet and script**, and its
    header and footer repeat that site's. `site/nadir.css` adds the page's
    own components with that site's tokens.
  - **The download:** the sandbox looks for `assets` beside its executable
    first, as the download has it, then the workspace's.
- **Consequences:**
  - Good:
    - The page shows what the commit draws, with numbers from that run:
      the field's 600 frames were the same bytes on llvmpipe and on an
      RTX 3070.
    - The features move with the roadmap's ticks, and the check makes each
      task describe what it ships.
    - No crate is added, and nothing in the engine is web-specific.
  - Bad:
    - A publishing job holds write tokens, through two more actions.
    - Publishing depends on Ubuntu's Mesa and GStreamer packages.
    - The page depends on jabbott.dev's markup and class names.
    - The videos are VP9 WebM only:
      - Ubuntu's `openh264enc` ignored its bitrate and wrote the crowd at
        14 Mbps, so there is no H.264 copy. A browser without VP9 WebM
        shows the poster.
      - Chromium decoded `colorimetry=bt709` 10 levels too green, so the
        frames are converted with GStreamer's default, BT.601, which comes
        back within 2 levels: about 43 dB for the field.
      - The 10,000-sprite crowd does not compress well: about 6.5 MB, at
        about 20 dB.
    - Building the page took 54 to 63 s on the development machine, on
      llvmpipe. It is a workflow of its own after CI for each push to
      `main`.
    - When the newest commit fails CI, the page waits for the next one
      that passes.
    - The download needs Linux x86_64 with X11, EGL and the glibc its
      executable names (2.34 on 2026-10-31). It is not the release package
      (`docs/05-release.md`).
- **Alternatives considered:**
  - A WASM build that plays in the browser: it reverses ADR-0001, and
    needs a web platform layer, WebGL and the browser's event loop.
  - Run the windowed sandbox under Xvfb and record the screen with ffmpeg:
    the frames would follow the wall clock on llvmpipe, and differ from
    run to run.
  - QOI frames played on a canvas by the page: pixel-exact, but 10 to
    100 KB a frame, tens of MB a scene.
  - ffmpeg in place of GStreamer: it is not installed on the development
    machine, so the pipeline could not be run before CI. GStreamer's ran
    here exactly as CI runs it.
  - Keep the README at `/Nadir/` and the demo at `/Nadir/demo/`: the
    workflow would have to render Markdown too.
  - Features generated from the roadmap's task titles: they read as a
    task list.
  - A copy of jabbott.dev's styles in the repository: it would not follow
    that site's changes.
  - Push the page to a `gh-pages` branch with `contents: write`: that token
    could write any branch, where the Pages deployment's token can write
    only Pages.
- **Revisit when:** a build that plays in the browser becomes a goal
  (ADR-0001); Windows or macOS draws (M1.5 and M2.6, M1.6 and M2.7) and
  the page can offer their downloads, built on those runners, or M11.1's
  packages; jabbott.dev changes its markup or class
  names; an H.264 encoder on the runner honors its bitrate, or visitors
  without VP9 matter; or the page's job takes more than 10 minutes.

## ADR-0030 — The asset server decodes on its own workers and finalizes within a frame budget; an asset stays while any scope it was loaded in holds it; offscreen frames wait for their loads

- **Status:** Proposed; how its 4 ms criterion is checked is superseded by ADR-0133, and before that by ADR-0034; `LooseSource` stays in every build, beside the `PackSource` that release builds read (ADR-0041)
- **Date:** 2026-10-31
- **Context:**
  - M5.3 moves reading and decoding off the main thread. The architecture
    gives the workers as `clamp(cores − 1, 1, 4)` threads with `mpsc` jobs
    in and results out, and GPU uploads on the main thread. Until now
    `load` read and decoded at once (M3.2), and the facade made the assets
    at the end of each drawn frame. A headless run makes none, so tick
    systems must not depend on load state (ADR-0025).
  - The task accepts a storm of 1,000 loads with no main-thread stall over
    4 ms a frame, and unloading a scope that frees its assets. The spec
    names three scopes, but `load` gives one handle for one path, and it
    does not say what an asset loaded in two scopes does. Unloading must
    destroy GPU textures, and `Asset` had no hook for it.
  - On the i7-11800H (16 threads), with 1,000 QOI images of 64 × 64: the
    1,000 calls to `load` take 0.55 ms in an optimized build and 2.5 to
    2.9 ms in the dev profile, where the hash map, arena and channel code,
    generic over the asset type, is compiled unoptimized; one run took
    7 ms. The storm then finishes in 8 ms over 5 frames optimized, and
    in about 160 ms over 50 frames unoptimized.
  - The demo page's recordings (ADR-0029) and the engine's offscreen tests
    must show the same frames on every run.
  - A review ran the storm on 4 CPUs (`taskset`) beside one busy process.
    With `cores − 1` workers, the main thread and the workers took every
    core, and the scheduler held the main thread for a time slice in the
    middle of a frame: 4.2 to 5.6 ms frames, in 6 runs of 6. With
    `cores − 2` workers it passed 10 runs of 10, and on 2 to 4 CPUs beside
    up to two busy processes.
- **Decision:**
  - **Workers:**
    - Each `AssetServer` starts `clamp(cores − 2, 1, 4)` threads named
      `nadir-assets-N`, not the architecture's `cores − 1`: that leaves the
      main thread a core and one to spare, for the audio thread, the GPU
      driver's and the rest of the system. They take jobs from one `mpsc`
      queue behind a mutex, and each asset type has a channel for its
      results.
    - A job reads the file through the server's `Source` and decodes it.
      A panic in either fails that asset alone, as
      `AssetError::Invalid("reading or decoding it panicked")`, and the
      worker goes on.
    - If no thread starts, jobs run on the thread that asks for the load.
    - Dropping the server drops the jobs still queued and waits for those
      running.
  - **Loading and finishing:**
    - `load` lowercases and checks the path, finds the asset or adds it,
      and queues its job. It never reads, so it never waits. A path that
      fails the check, or has the wrong extension, fails with no job.
    - `finish_completed_loads` takes the workers' results and frees the
      assets of unloaded scopes, all of them, outside the budget. It then
      makes decoded assets until a budget runs out: 2 ms unless
      `set_finish_budget` changes it. It makes one at least each call, and
      it never waits for a worker.
    - Each type's assets are made in the order they were loaded, passing
      over those still decoding. The types share the budget and take turns
      at going first, one call after the next, so a backlog of one type
      cannot hold another's back for long.
    - `finish_all_loads` waits for every job, then makes every asset, with
      no budget: for tools, tests, and frames that must show every asset
      loaded before them. It makes them type by type, in the order of each
      type's first load, and each type's in load order.
  - **The facade:** a window's frame calls `finish_completed_loads`.
    `Offscreen::frame` calls `finish_all_loads`, so a recording is the
    same on every run. A headless run still makes nothing. A load finishes
    in a frame nobody can know in advance, so ADR-0025's rule stands: tick
    systems stay off load state.
  - **Scopes:**
    - There are three: `Global`, `Level` and `Transient`. `load` loads in
      `Global`, and `load_in(path, scope)` in any of them.
    - An asset belongs to every scope it was loaded in. `unload_scope`
      removes the assets it leaves in none, and returns how many it
      removed. Their handles stop resolving at once, and loading the path
      again loads it anew.
    - The next finish frees each removed asset, and each failed asset's
      placeholder, with `Asset::release(self, ctx)` and that frame's
      context. By default `release` drops the asset; `Texture::release`
      destroys its GPU texture. An asset unloaded while it decodes is
      dropped when its result comes.
  - **Paths and sources:**
    - `AssetPath` is a normalized path: its ASCII letters are lowercased,
      then it is checked by M3.2's byte grammar. A path that fails is
      refused, not repaired, so a `\` is an error, not a separator.
    - `Source` is `read` and `modified`, which defaults to `None`.
    - `LooseSource` is in every build until M5.13 gives release builds a
      `PackSource`: the architecture's loose files in development only
      wait for that. `AssetServer::new(root, ..)` reads a `LooseSource`,
      and `with_source` reads any other.
  - **The 4 ms criterion:** the storm test (`crates/assets/tests/storm.rs`)
    holds every frame's finish under 4 ms in every build. It holds the
    whole first frame, with the game's 1,000 calls to `load`, under 4 ms
    only in an optimized build:
    `cargo test --release -p nadir-assets --test storm`. One run of three
    must keep to the limit, so that another process taking a core for a
    time slice does not fail it.
  - `Assets` stays `Sync`: it holds its result `Receiver` in a mutex that
    it reaches only through `&mut self`, so never locks.
- **Consequences:**
  - No file is read and nothing is decoded on the main thread, and making
    assets keeps to a budget each frame. Freeing an unloaded scope's
    assets does not: the next finish frees them all. Unloading a level's
    scope gives back its GPU memory.
  - In a window, an asset shows a frame or more after its load. M9.1's
    loading state hides a level's.
  - In a window, which frame makes which asset varies from run to run, and
    so do the order between types and the GPU ids; offscreen, none of them
    does.
  - Each server starts its own threads, so a test that makes a server
    starts up to four. A machine of 4 cores loads with 2 workers, not 3.
  - `has_pending` stays true while a job is out, even an unloaded asset's,
    so the facade makes a `FinalizeCtx` in those frames, which allocates
    nothing.
  - A dev build spends about 3 µs of main-thread time on each `load`.
  - `Clips` and `TileLayers` are not assets (ADR-0023, ADR-0024), so no
    scope removes them: M5.10's `load_level` must remove a level's own.
  - The API change: `finish_completed_loads` right after a `load` no longer
    makes the asset, and code that needs it made calls `finish_all_loads`.
    `LoadState::Loading` now also covers an asset being decoded. `Asset`
    gains `release`, with a default.
- **Alternatives considered:**
  - One scope per asset, the first it was loaded in or the longest-lived:
    unloading a level would free an asset the global scope still uses, or
    keep a level's asset for good.
  - Counting handles: the spec rejects it for hidden `Drop` costs.
  - One pool for the whole process: hidden global state, and a game has
    one server.
  - Making assets in load order across types too: a merge of every type's
    list at each step, for an order nothing needs; taking turns is enough
    to keep one type from holding the others back.
  - Retrying the storm alone, with `cores − 1` workers: beside a busy
    process it still failed 3 runs of 8, and a game's frames would hitch
    the same way while it loads.
  - A budget that also counts the time the game's `load` calls take: a
    shorter first frame, but it budgets time the server cannot stop.
  - Waiting for every load in a window's frames too: that is the stall
    again.
  - Holding the first frame to 4 ms in the dev profile too: its 1,000
    `load` calls alone take 2.5 to 7 ms there.
- **Revisit when:** M5.10's levels show assets appearing after their loading
  state ends; a texture's upload alone takes more than the 2 ms budget; a
  level takes more than a second to load because of the budget; audio
  (M6.8) or the re-cook (M5.17) needs workers of its own; the platform layer
  can lower a thread's priority, which could give back the spare core; or
  a game needs the dev build's `load` to cost less.

## ADR-0031 — The cook packs each folder's PNGs into an atlas of QOI pages and a KBJ of frames, trimmed, with tile sets as pages of their own; it caches by group, owns `atlas/`, and lists what it does not cook

- **Status:** Accepted; the cook's outputs below `atlas/` alone, a group of PNGs alone, and its report's counts, are superseded by ADR-0035
- **Date:** 2026-10-31
- **Context:**
  - M5.4 builds `nadir-cook` and `cargo xtask cook`: a library and a CLI,
    an incremental cache, and PNG → trim → MaxRects (padding and
    extrusion) → QOI. It must cook twice to the same bytes, cook again
    only the atlas group of a changed PNG, and reject paths that differ
    only in case.
  - `assets/` held only the sandbox's hand-made QOIs: `atlas.qoi`, whose
    regions are constants in `stress.rs`, `tiles.qoi`, a `TileSet`
    (ADR-0023: a whole texture cut into equal tiles, with no padding),
    and `person.qoi`, whose walk frames feed `ClipFrame`s, which have no
    size or pivot yet (ADR-0024). Nothing at run time reads a cooked
    atlas.
  - ADR-0027 had the cook warn for any chunk the PNG decoder ignores. Of
    the 4,033 PNGs on the development machine, 739 have only text chunks
    and 25 `sRGB` alone, and the cook takes every PNG as sRGB anyway.
  - `xtask` may depend only on `core` and `codec`, and `nadir-cook` on
    `core`, `codec`, `assets` and `scene`. CI runs the tests on Linux,
    Windows and macOS, and the last two do not tell names apart by case.
  - A code review (4 reviewers and a skeptic for each) found sprites in
    the order and case the files were found in, Greek's final sigma
    getting past the case rule, folders of outputs that differ in
    non-ASCII case, which on Windows and macOS made the cook remove a
    group's own files, and a prune quadratic in the free rectangles.
  - A critique of the design (3 critics and a skeptic for each) found,
    among others: an atlas with no page sizes, from which no `uv` can be
    computed; a tile set's page named by its position, which moves when
    other pages are added; cache paths trusted for deletes; group names
    not lowercased; and tests of case and of names not UTF-8 that cannot
    make their files on Windows and macOS.
- **Decision** (the user chose the scope, the trimming, the PNG warning,
  the files left alone and M5.5's place on 2026-10-31):
  - **Scope:** the cook alone. PNG sources of the sandbox's sprites,
    converted pixel for pixel from its QOIs, go into `assets/sprites/`,
    with sidecars. The sandbox keeps drawing its QOIs. A runtime atlas
    loader and the sandbox's switch to cooked sprites are a task of their
    own, M5.5, placed right after M5.4, and M5.6 depends on it.
  - **Groups:** an image's folder names its group. A folder's
    `atlas.jsonc`, `{ "group": "name" }`, puts its images (not its
    subfolders') in another; the name must be lowercase and make asset
    paths. Several folders may share a group. An image directly in the
    source folder is an error.
  - **Sidecars:** `<stem>.sprite.jsonc` beside `<stem>.png` gives
    `frames` (a sheet's cell size), `pivot`, `trim`, or `tiles` (a tile
    set). Sizes are whole numbers of 1 or more that divide the image's.
    Unknown keys and wrong types are errors.
  - **Trimming and packing:** every frame is trimmed to the box of its
    pixels whose alpha is above 0, unless its sidecar says `"trim":
    false`, and its offset and untrimmed size are recorded, for M5.6's
    `ClipFrame` size and pivot. Frames are sorted by height, width, name
    and index, and packed by MaxRects with the best short-side fit, never
    rotated, 2 px apart, with their edges extruded 1 px. Pages are squares
    of 64 to 4096: the smallest that holds all, or 4096 pages filled in
    turn, each shrunk to fit its frames. A frame whose width or height
    with its extrusion passes 4096 is an error. A tile set is a page of
    its own, as it is, at most 4096 × 4096, named after it.
  - **Outputs:** for group G, `atlas/G_<n>.qoi` (RGBA, sRGB) and
    `atlas/G.kbj`, version 1, which lists each page's path and size, and
    each sprite's frames (page, place, trimmed size, offset, untrimmed
    size) and pivot, or tile size for a tile set. A tile set's page is
    `atlas/<sprite>.tiles.qoi`. The pivot is in the untrimmed frame's
    pixels, from (0, 0) at its top-left corner to (sw, sh) at its
    bottom-right, and is the bottom center when the sidecar gives none.
  - **PNG warning:** once per file that has a color chunk other than
    `sRGB`: `gAMA`, `cHRM`, `iCCP`, `cICP`, `mDCV` or `cLLI`. This
    changes ADR-0027's rule.
  - **Files no pipeline cooks:** listed once a run, with why, and left
    alone. So are, rather than failing the cook, the names among them
    that are not asset paths, differ from another only in case, are not
    UTF-8, or are symbolic links. Names starting with `.` are left out.
  - **Names:** a file the cook reads must have an asset path and a name
    that is UTF-8, and not be a symbolic link. No other name in a folder
    above or beside it may equal its own once folded: each character
    uppercased, then lowercased, so that `Σ`, `σ` and `ς` are one, as
    Windows and macOS see them. Two groups' atlas files or tile sets'
    pages, or the folders they are in, that fold alike are an error. The
    rules run on the list the walk makes, so that they are tested on
    lists made by hand on every system.
  - **Order:** a group's sprites, its tile sets' pages, and the packing's
    ties go by sprite name, never by the order or the case the files were
    found in, so that a cook after a rename of case alone, which the cache
    does not see, writes what a clean one does.
  - **Cache:** `.cache.kbj`, version 1: the cooker (the cook's version and
    a hash of its executable), an options string (empty: no option
    changes output yet), and per job (`atlas/G`) the FNV-1a hashes of the
    files it read and wrote, in path order. A job is skipped when its
    files, the cooker and the options match and its outputs are there as
    written; `--force` skips none. Each file is read once, so a hash and
    what is cooked come from the same bytes. A cache that names a path
    the cook would not write is not used.
  - **Output:** each file is written through a `.tmp` and a rename, and
    the cache last. The cook owns `OUT/atlas/`: after a cook, every file
    there that no job wrote is removed. The output and source folders may
    not hold each other.
  - **CLI:** `nadir-cook [--force] SOURCE OUT`, exit 1 for a failed cook
    and 2 for a command line not understood. `cargo xtask cook [--force]`
    runs it, built in release mode, on `assets/` and `target/cooked/`.
- **Consequences:**
  - A cooked atlas holds what a loader needs: page sizes for `uv`s,
    offsets and untrimmed sizes for trimmed frames, and tile sizes. M5.5
    reads it.
  - `assets/sprites/` holds each sprite twice, as the QOI the sandbox
    draws and the PNG the cook packs, until M5.5 retires the QOIs.
  - Until M5.6 gives `ClipFrame` a size and pivot, a trimmed walk frame
    drawn as it is would be stretched: the person's frames trim to 10 and
    12 pixels wide.
  - A rebuilt cook cooks everything again once.
  - Names that differ only in non-ASCII case, or in Unicode
    normalization alone (é composed or not), cannot be tested on disk on
    every system; the first is checked, the second is not. The fold can
    join names that Windows and macOS keep apart (`ß` and `ss`), which
    errs on the safe side.
  - No test makes a name that is not UTF-8: that needs platform `cfg`,
    which `tools/cook` may not have.
- **Alternatives considered:**
  - Moving the sandbox to cooked sprites now: a runtime atlas asset, and
    the sandbox, its tests, the demo page and the download moving to
    `target/cooked`, over about five crates.
  - Keeping sheet frames whole: a clip's frames would share one size, but
    sheets and loose images would differ.
  - Warning for every ignored chunk, or for `sRGB` too: 924 or 185 of the
    4,033 PNGs would warn.
  - Failing for files no pipeline cooks: the sandbox's QOIs would have had
    to leave `assets/`, breaking it until M5.5.
  - A cache entry per source file, as the spec first had it: a changed
    image re-packs its whole group anyway, so the group is the unit.
  - Removing only what the old cache listed: a damaged or forced cache
    would leave files behind.
  - Tile sets as numbered pages after the packed ones: a level naming one
    would point at another page once the group grew.
  - Pages of any size, not only squares: less memory for some groups, a
    search the critique did not ask for.
- **Revisit when:** a group needs more than a few 4096 pages, or squares
  waste enough memory to matter; a sheet's frames must stay one size,
  which M5.6's clip import may show; an artist's tool writes PNGs whose
  colors are not sRGB without a chunk saying so; a project needs links in
  `assets/`; or M5.13's pack needs an option that changes output, which the
  cache's options string must then hold.

## ADR-0032 — CodeQL scans the Rust code and the workflows; Dependabot keeps the actions' pins current; `cargo xtask workflows` enforces the CI supply-chain rules

- **Status:** Accepted; ADR-0036 adds `release.yml`'s row, whose `release` job may write `contents` and `image` job `packages`
- **Date:** 2026-10-31
- **Context:**
  - `docs/04-quality.md` says every action is pinned by its full commit
    SHA with its tag in a comment, that workflows use only
    `actions/checkout`, `actions/cache` and the artifact actions (plus the
    Pages actions in the demo page's workflow, ADR-0029), and that tokens
    get `contents: read` unless a job needs more. Nothing checked this.
  - The user added `.github/workflows/codeql.yml` from GitHub's template.
    It pinned `actions/checkout@v7` and `github/codeql-action/*@v4` by tag,
    had no top-level `permissions`, left the checkout's token in
    `.git/config`, and used an action the rules did not allow.
  - The user also added `.github/dependabot.yml` from GitHub's starter
    file, with an empty `package-ecosystem`, so it did nothing.
  - On 2026-10-31 the user asked to fix Dependabot's file, to pin
    CodeQL's actions by SHA and allow CodeQL, and to update the workflows
    for proper security vetting and CI.
- **Decision:**
  - **CodeQL is allowed,** in `codeql.yml` only: `github/codeql-action/init`
    and `analyze`, pinned by SHA (v4.39.1). It scans `rust` and `actions`
    (the workflows themselves) with no build, with the `security-extended`
    queries, on pushes to `main`, on pull requests, weekly and by hand. Its
    token has no default permissions; the job has `contents: read` and
    `security-events: write`, to upload the results.
  - **Dependabot watches `github-actions` only,** weekly, for releases at
    least 7 days old (`cooldown`), with the week's updates in one pull
    request whose commits start `ci:`. It updates the SHA and the tag
    comment on the same line. There is no `cargo` entry: there are no
    crates to update, and `cargo xtask deps` fails on one.
  - **`cargo xtask workflows`,** part of `cargo xtask ci`, reads each file
    of `.github/workflows` line by line and fails:
    - a workflow with no row in its table of the actions each workflow may
      use and the jobs that may grant `write`, with the permissions each
      may (`codeql.yml`'s `analyze`: `security-events`; `pages.yml`'s
      `deploy`: `pages` and `id-token`; no other job);
    - an action not in its row, or not pinned by 40 hex digits, or with no
      `# v…` comment on its line;
    - top-level permissions other than `{}` or `contents: read`, or none;
    - a job's `write` on any permission its row does not name, including
      one GitHub adds later, or a job's permissions written on one line
      (`write-all`, `read-all`, `{ … }`), which it cannot read;
    - `pull_request_target`, which runs with the base repository's token;
    - an `actions/checkout` without `persist-credentials: false`.
  - **A newer push to a pull request cancels its older run,** in CI and
    CodeQL. Any other run is a concurrency group of its own: a group lets
    one run wait, so a third push would cancel the second, and every
    commit of `main` needs its CI verdict for the demo page's workflow.
- **Consequences:**
  - Good:
    - The rules in `docs/04-quality.md` are checked on every push, on all
      three systems, as `deps` and `layers` check the dependency rules.
      Against the template's `codeql.yml`, the check reports all five of
      its problems.
    - Code scanning covers the Rust code and the workflows, including
      their injection and unpinned-action queries.
    - Pins move forward by reviewed pull requests, a week after a release.
  - Bad:
    - A line-based reading misses a `uses:` or permission written in flow
      style (`{ uses: … }`) or in a block scalar. The workflows are written
      one key a line.
    - `security-extended` raises more alerts to triage than the default
      suite.
    - CodeQL's action is one more action with write access, though only
      to code scanning.
    - A new workflow, such as the release one (`docs/05-release.md`), must
      add its row to the table first.
- **Alternatives considered:**
  - zizmor or actionlint in CI: tools from outside the workspace,
    downloaded on every run; CodeQL's `actions` queries cover workflow
    injection and unpinned actions, and the xtask check covers the
    project's own rules.
  - OpenSSF Scorecard or `actions/dependency-review-action`: more actions
    with tokens, for a workspace with no third-party crates, whose
    dependency rule `cargo xtask deps` already enforces.
  - `cargo audit` or `cargo deny`: there are no crates to audit.
  - Leave CodeQL's actions pinned by tag: a moved tag would run new code
    with `security-events: write`, unreviewed.
  - Parse the workflows as YAML: needs a YAML parser of our own for a
    check of a few line shapes.
- **Revisit when:** a workflow needs a flow-style `uses:` or a reusable
  workflow from outside the repository; the release workflow lands; CodeQL's
  alerts outgrow triage; or GitHub makes immutable actions the default,
  which would make a tag as safe as a SHA.

## ADR-0033 — The game reads the cooked atlas through a strict reader in codec and an `Atlas` asset in render; `load_now` makes it before the first tick; `cargo xtask ci` cooks before its tests

- **Status:** Accepted; atlas version 1, the person's untrimmed sheet and the sandbox's refusal of trimmed person frames, and `Sprite::from_atlas`'s limits on flipping and animating, are superseded by ADR-0035; ADR-0037 adds `LICENSE` and `NOTICE` to its download; that its download holds the loose `assets/atlas` is superseded by ADR-0041: it holds the pack, `assets/game.kpak`, alone
- **Date:** 2026-10-31
- **Context:**
  - Roadmap M5.5: the game draws cooked atlases. The cook writes
    `atlas/<group>.kbj`, version 1 (ADR-0031), and the sandbox drew
    hand-made QOIs, with an atlas's regions written as constants in
    `stress.rs`.
  - The sandbox builds its world, sprites, clips and tile sets, before its
    first tick, and needs the regions to do it. The asset server loads
    only on its workers, and finalizes in later frames (ADR-0030).
  - The rules for parsers (`.claude/rules/parsers.md`) give every reader of
    files a fuzz target, and the fuzzer, in `xtask`, may reach only `core`
    and `codec`.
  - The sandbox may depend on `nadir` alone, tests included, so it cannot
    cook for its own tests.
  - ADR-0029's download packed `assets/`, and the sandbox fell back to the
    workspace's `assets`: both change here.
  - On 2026-10-31 the user chose: `AssetServer::load_now`; a `cook` check
    in `cargo xtask ci` before `test`; the grass on the same page as the
    rest, so that the stress scene is one batch; and the task in one
    change across seven crates.
- **Decision:**
  - **`nadir_codec::atlas::parse`** reads the file into `AtlasFile`,
    `Page`, `SpriteEntry` (`SpriteKind::Pivot` or `Tiles`) and `Frame`,
    `#[non_exhaustive]`. It reads the version before anything else (any
    other than 1 is not supported), refuses unknown members, and checks
    every frame on a page and inside its cell, the names in byte order,
    and a tile set one whole page. Its errors are
    `CodecError::Atlas { at, kind }`, `at` a member path such as
    `sprites[2].frames[0].w`: a KBJ value has no byte offset. The fuzz
    target `atlas` asserts what the reader promises of what it accepts.
  - **The cook reads what it writes** with that reader, and fails the
    group if the reader refuses it, and its version is the reader's. The
    reader does not check that page paths are asset paths, which the game
    also asks: an output path past an asset path's 1,024 bytes, from a
    source path near that length, would still cook.
  - **`nadir_render::Atlas`** is the asset: pages (paths that must be
    lowercase asset paths ending `.qoi`, and sizes), and sprites by name
    with each frame's uv, trimmed size, offset and untrimmed size, and a
    sprite's pivot or a tile set's tile size. It needs nothing to
    finalize, and has no placeholder. `Atlas::load_pages(server, scope)`
    loads its pages as `Texture`s in a scope, by page index.
  - **`AssetServer::load_now(_in)`** makes one asset before it returns:
    read and decoded on the calling thread if it is new, waited for if a
    worker has it, made now if it waits to be. It makes and frees nothing
    else, and spends no budget. A failure, a context without what
    `finalize` needs included, is final, as any failure is, and returns
    the error.
  - **`Sprite::from_atlas(texture, sprite, frame)`** makes a sprite of a
    frame at its trimmed size, with the sprite's pivot normalized in the
    trimmed quad, so that its pixels land where the untrimmed cell's
    would. Flipped, its frame must be untrimmed or trimmed evenly left
    and right, since render's flip mirrors about the quad's middle;
    animated, every frame must have its trimmed size and offset, as an
    untrimmed sheet's do, since `nadir::animate` writes only the uv
    (M5.6).
  - **The sandbox** reads `atlas/sprites.kbj` with `load_now` from
    `assets` beside its executable, else the workspace's `target/cooked`,
    and refuses, saying to run `cargo xtask cook`, an atlas that is
    missing or is not `assets/` as it is now cooked: a sprite it draws
    missing, the person's frames trimmed, a tile set other than 8 × 4.
    The person's sheet is cooked untrimmed (`"trim": false`) until M5.6
    gives clip frames a size; the trees and rocks are trimmed and placed
    by their offsets. The hand-made QOIs and `stress.rs`'s regions are
    gone.
  - **`cargo xtask ci` cooks before `test`** (the check `cook`, as
    `cargo xtask cook` runs it), on all three systems. `cargo xtask site`
    cooks first, and its download holds `target/cooked/atlas` and nothing
    else of that folder, as `assets/atlas` beside the sandbox.
- **Consequences:**
  - Good:
    - The three captures are the same, frame for frame: 1,800 frames
      byte for byte as before, on llvmpipe, with the same world hashes.
      The field's mean batches go from 17.7 to 9.4 (its trees, rocks and
      person share a page) and the stress scene's from 2 to 1 (the grass
      joins it).
    - The cook cannot write an atlas file the codec reader refuses.
    - A stale cook says so, rather than drawing stretched frames.
  - Bad:
    - `cargo test -p sandbox`, `cargo run -p sandbox` and `cargo dev` need
      `cargo xtask cook` first. `cargo xtask ci` does it, and adds a release
      build of the cook to each CI job, not yet timed on Windows and macOS.
    - Sprites on one page share a texture, so at the same feet y they are
      drawn in the order they are extracted, the props before the person,
      where the person's texture handle had put them first. No captured
      frame has such a tie; in play, a person stopped beside a trunk at
      exactly its feet's y is drawn in front of it rather than behind.
      Spawning the person first would keep the old order, and change every
      world hash.
    - `Sprite::from_atlas` places a frame up to the `f32` rounding of its
      normalized pivot, exact for the sandbox's frames, not for every size.
    - The sprite bench keeps the grass a texture of its own, 2 batches, so
      that it is the frame its recorded times were measured on.
- **Alternatives considered:**
  - Sprites and clips naming atlas entries, resolved by a facade system once
    the atlas loads: no blocking, but every sprite, clip and tile set waits
    on a lookup, and a tick before the atlas loads has nothing to draw.
  - The game calling `finish_all_loads` with an empty context before any
    texture loads: no new API, but any asset loaded earlier that needs the
    GPU fails.
  - The reader in render, with no fuzz target: one crate fewer, against
    the rule for parsers.
  - A separate CI step that cooks before `cargo xtask ci`: the local gate
    would need it run first.
  - The grass in a folder of its own, keeping the stress scene's 2 batches.
- **Revisit when:** M5.6 gives clip frames a size and pivot, and flips
  about the pivot (then turn the person's trim back on); a game needs an
  asset with a GPU resource before its window opens; M5.13's pack replaces
  `target/cooked` for release builds; or a second atlas version is
  written.

## ADR-0034 — The storm test runs the storm up to five times, 2 s apart; one run must keep to the limit

- **Status:** Superseded by ADR-0133
- **Date:** 2026-11-01
- **Context:**
  - ADR-0030 holds every frame's finish in the storm test
    (`crates/assets/tests/storm.rs`) under 4 ms. One run of three must keep
    to the limit, so that another process taking a core for a time slice
    does not fail it. The three runs came back to back.
  - CI run 41286083390, for `ad30aee` (M5.5), failed on `macos-latest`
    alone: all three runs went over, their slowest finishes 4.5, 8.5 and
    24.6 ms, and the test took 6.3 s. The same commit passed on Linux and
    Windows. In the five runs before, the test passed on all three systems
    in 1.7 to 2.2 s, about one run's time.
  - M5.5 changed nothing a finish does: not `finish`, `Budget`, the 2 ms
    budget or the worker count. About 6 to 8 images a frame reached the
    main thread on average (1,000 over 127 to 165 frames), far under the
    budget, so a 24.6 ms finish is time the main thread did not run.
  - A shared CI machine can stay busy for seconds, and three runs back to
    back, about 3 s, fit inside one such spell.
- **Decision:**
  - The storm test runs the storm up to 5 times (`ATTEMPTS`), and waits
    2 s (`PAUSE`) before each run after the first. One run must keep to the
    limit, as before.
  - What a run must keep to is unchanged: every finish under 4 ms, and in
    an optimized build the whole first frame too.
  - A run that keeps to it ends the test, so a first run that does adds no
    time.
- **Consequences:**
  - Good:
    - To fail the test, a busy spell must now last across five runs over
      about 13 s, not three runs over about 3 s.
    - A server whose own work goes over the limit still fails every run:
      its work does not change from one run to the next.
  - Bad:
    - The test still times the wall clock: a longer spell fails it, more
      rarely.
    - A failing test takes about 8 s longer.
    - An overrun that happens only some of the time is a little more likely
      to pass, one run of five rather than one of three.
- **Alternatives considered:**
  - Re-running the CI job by hand: no change, and the next busy spell fails
    CI again.
  - More runs back to back, with no pause: they fit inside the same spell.
  - Moving the 4 ms check to the benchmarks, nightly or by hand on fixed
    hardware, and keeping a storm in `cargo test` that checks only that the
    1,000 load: no more such failures, but M5.3's criterion would no longer
    be checked by `cargo test`.
  - Timing the main thread's CPU time rather than the wall clock: a time
    slice taken by another process would not count, but it needs new
    bindings in `nadir-sys` and `nadir-platform`, and assets may not depend
    on platform, even for tests (M2.3).
  - Letting a few frames go over the limit: changes what M5.3's criterion
    says.
- **Revisit when:** the storm test fails in CI with all five runs over the
  limit (then move the check to the benchmarks, or time CPU), or CI moves
  to machines with cores of their own.

## ADR-0035 — Aseprite exports join their folder's atlas, their tags become clips in the atlas file (version 2), and clip frames carry their own size and pivot; flips mirror about the pivot; the cook also writes fonts' glyph files and data as KBJ

- **Status:** Accepted; its font file's reader comes with M7.1, not
  M7.2, and the cook reads back each font file it writes (ADR-0053)
- **Date:** 2026-11-01
- **Context:**
  - Roadmap M5.6: cook Aseprite animations, JSONC data and BMFont fonts,
    and draw the sandbox's animations from Aseprite exports. Its notes:
    a `ClipFrame` has no size or pivot, so a trimmed frame is stretched
    to its sprite's quad (ADR-0024), and the person's sheet was cooked
    whole (`"trim": false`, ADR-0033); render mirrors a sprite about its
    quad's center, wrong for a frame trimmed unevenly; a clip never
    becomes an asset (ADR-0024); and `bmfont::parse` leaves the pages,
    their size, their alpha and the fallback to the cook (M5.2).
  - The spec planned clips in files of their own, `anim/<name>.kbj`,
    with each frame's page path and region. A clip's frame needs the
    atlas frame's size, offset and pivot as well, which the atlas file
    holds.
  - Aseprite's exporter (`src/app/doc_exporter.cpp`) writes `repeat` as a
    string, only when it is more than 0, and `meta.image` as a file name;
    its player (`src/doc/playback.cpp`) counts each one-way pass of a
    ping-pong tag as a repeat, shows the turning frames once, and shows a
    one-frame tag again on each repeat. Aseprite is not installed here.
  - The user decided four points on 2026-11-01: one task across six crates
    (codec, render, the facade, the cook, the sandbox and xtask); clips in
    the atlas file, version 2; render's flip mirrors about the pivot; and
    the sandbox's export written by hand in Aseprite's format. A design
    critique (33 points, one refuted) led to the rest.
- **Decision:**
  - **Aseprite exports:** every `.json` is read as one, by
    `nadir_codec::aseprite::parse`, a cook-only reader in codec with its
    fuzz target. It takes `--format json-array` data (frames, `meta.image`,
    `meta.size`, `meta.frameTags`), ignores the members it does not use,
    and refuses what would cook wrongly: json-hash, a rotated frame,
    `--inner-padding`, frames of several canvases, durations and repeats
    past Aseprite's 16 bits. Its errors are member paths
    (`CodecError::Aseprite`).
    - An export joins its folder's atlas group as the sprite named by its
      path without `.json`. Its sheet is `meta.image`, matched as an asset
      path beside it, which is then not a sprite of its own. Each frame is
      placed in its canvas by `spriteSourceSize`, then trimmed as any
      frame. A sidecar of its name gives `pivot` and `trim` only.
    - Each tag is a clip of the frames Aseprite plays: with no `repeat` a
      loop (forward, reverse, a ping-pong cycle without either end
      twice), with `repeat` N that many passes, then stopped. Each step
      lasts its frame's duration. The clips of an export have at most
      `max_entries` frames together: each tag's clip is counted, with
      those before it, before it is made.
  - **Atlas file version 2:** a sprite with a pivot may have `clips`, by
    name: a name with no `/`, `loop`, and `[frame, ms]` steps of its own
    frames. The reader refuses version 1: the cook writes it again.
    Render's `AtlasSprite::clips` and `clip(name)` give them.
  - **Clip frames:** `ClipFrame` gains `placement: Option<Placement>`, a
    size and a normalized pivot, which `nadir::animate` writes into the
    Sprite with the texture and uv; `None` leaves the Sprite's as they
    are. `ClipFrame::from_atlas` places a frame as `Sprite::from_atlas`
    does. `Clip::try_new` returns a `ClipError` where `Clip::new` panics.
    `Clips` has names: `add_named`, `find`, `name`, and
    `add_atlas(&Atlas, pages)`, which adds every sprite's clips as
    `<sprite>/<clip>` (`sprites/person/walk`), all or none, and returns
    their handles.
  - **Flips:** render's `SpriteDraw::flip` mirrors a sprite about its
    pivot: `1 - pivot.x` for `flip.x`, `1 - pivot.y` for `flip.y`. A
    sprite with its pivot at the middle of its width mirrors in place left
    to right, as before; one with its pivot at its feet hangs below them
    mirrored top to bottom. The snapped corner's offset is rounded to
    1/256 of a world unit, so that a normalized pivot's `f32` rounding
    (7/13 × 13 is 7.0000005) never moves a corner on a half-pixel tie to
    the pixel below.
  - **Fonts:** every `.fnt` (BMFont text) joins its folder's atlas group.
    Its pages, matched as asset paths beside it, must be PNGs of the
    font's page size, with the glyphs in their alpha (`alphaChnl` 0 or 2,
    or none given) and some pixel clear. Each glyph with a pixel above
    alpha 0 is a trimmed frame of the sprite named by the font's path
    without `.fnt`, by id, then BMFont's fallback glyph; the sprite's
    pivot is (0, 0). The group's job writes `atlas/<font>.font.kbj`
    (version 1): the face, size, line height and base, the atlas file and
    sprite, the glyphs by id (a frame if it has pixels, offsets and
    advance), the kerning pairs sorted, and the glyph a missing character
    draws: BMFont's fallback, else `?`, which must have pixels. Its reader
    comes with M7.2.
  - **Data:** each `.jsonc` below the source's `data/` is a job of its
    own, written as KBJ to `data/<path>.kbj`. The cook owns `data/` as it
    owns `atlas/`.
  - **The cook:** an atlas job's inputs are every file it read: images,
    sheets, pages, exports, fonts, sidecars and folders' settings.
    `JobReport::cooked_counts` became `counts: Option<Counts>`
    (`Atlas { sprites, pages, clips, fonts }` or `Data`), and `CookError`
    gained `Claimed` and `SpriteNameTaken`. A file name used twice among
    the outputs is refused, as one that folds alike was.
  - **The sandbox:** `assets/sprites/person.json` is an export of
    `person.png` in Aseprite 1.3's json-array format, written by hand, as
    `aseprite -b person.aseprite --sheet person.png --data person.json
    --format json-array --list-tags` would write it (its `meta.version` a
    placeholder), with tags `stand` (frame 0) and `walk` (1 to 4), 100 ms
    a frame. The person is trimmed again. The sandbox takes its gait from
    `Clips::add_atlas`, and the crowds' stagger from the walk's length.
- **Consequences:**
  - Good:
    - The game loads one file for a group's frames and clips, and one
      strict reader checks that every step is a frame of its sprite.
      M5.17's reload of `atlas/<group>.kbj` reaches both.
    - Trimmed frames animate and flip as their untrimmed cells would. The
      person's frames are 10 and 12 wide again, as M5.4 cooked them.
    - Fonts and data cook now, deterministically, cached like atlases.
  - Bad:
    - Version 1 atlas files are refused: an older cook must run again
      (`cargo xtask ci` cooks before its tests).
    - A flip with a pivot off the middle draws elsewhere than before, and
      `flip.y` with a feet pivot hangs a sprite below its feet. No sprite
      the engine or the sandbox draws did either.
    - No file Aseprite itself wrote is cooked: the sandbox's export and
      the codec's vectors are written by hand from its source. Exports
      with `--split-layers`, `--split-tags`, `--ignore-empty`, `--tag` or
      `--frame-range` number their frames apart from their tags, which
      the reader cannot always see.
    - Every `.json` is read as an Aseprite export: another tool's JSON in
      the source folder fails the cook. Data must be JSONC below `data/`.
    - The font file has no reader until M7.2, so the cook cannot check it
      as it checks the atlas file.
    - The acceptance covers sprite clips; the field's animated tiles stay
      in `map.rs` until a level supplies them (M5.10).
- **Alternatives considered:**
  - Clips in `anim/<name>.kbj`, as the spec had it: a second format, a
    reader and an asset type, with the atlas frames' data repeated, and
    two files for M5.17 to reload together.
  - Mirroring about the pivot in the facade's `Sprite` only: render's
    `SpriteDraw::flip` would mean another thing.
  - Rounding the snapped offset to whole pixels: an odd cell's default
    pivot is a half pixel, which would move.
  - Every `.jsonc` as data: a misspelt sidecar would cook silently.
  - Fonts' files in `fonts/`: a second owned folder, and
    `fonts/fonts/pixel.kbj` for `assets/fonts/pixel.fnt`.
- **Revisit when:** a real Aseprite export of the person (or another
  sprite) is added, which then replaces the hand-written one; a game
  needs another tool's JSON among its sources; M7.2 reads the font file
  (then the cook checks its fonts with that reader); or a clip needs
  frames from two sprites.

## ADR-0036 — Releases from a tag: six targets on GitHub Releases, a signed apt repository beside them, the cook's image on ghcr.io, and the crates on crates.io with the facade as NadirGE

- **Status:** Accepted; ADR-0037 adds `NOTICE` beside `LICENSE` in its archives and image, beside the `copyright` file in its `.deb`s, and both to its crates; the facade's package name NadirGE is superseded by ADR-0039 (`nadir_engine`); that its archives and the sandbox's `.deb` hold the cooked atlases, and that dist checks them byte for byte, is superseded by ADR-0041: they hold the pack, `assets/game.kpak`, alone, which dist checks against the laid-out cook's; nadir-audio goes to crates.io from the release after 0.3.0, before the facade uses it (ADR-0048, ADR-0050), so 14 crates, and the token stays until it exists there; nadir-debug goes too once the facade's `dev` uses it (M7.6, ADR-0058), so 15
- **Date:** 2026-11-01
- **Context:**
  - The user asked for a release pipeline that a pushed version tag
    starts:
    - Linux, Windows and macOS programs for both x86_64 and arm64;
    - a container image tagged with the version;
    - a Debian apt release;
    - the crates on crates.io, under the name NadirGE if `nadir` is taken;
    - and crates.io metadata in the root manifest's `[workspace.package]`.
  - The engine is a library. Its only programs are `nadir-cook` and the
    sandbox, and only the cook runs without a window.
  - On 2026-11-01:
    - `nadir` on crates.io was a static site builder (0.1.6);
    - `nadirge` and every `nadir-*` name the workspace uses were free.
  - ADR-0001 supports Windows and Linux on x64 only, and the roadmap's
    backlog left aarch64 Windows and Linux to "store or platform demand".
    Every crate passed `cargo clippy --all-targets --all-features -D
    warnings` for `aarch64-unknown-linux-gnu`, `aarch64-pc-windows-msvc`,
    `x86_64-pc-windows-msvc` and both macOS targets.
  - The user's choices (asked 2026-11-01):
    - a release carries the cook and the sandbox, and the image only the
      cook. The sandbox draws only on Linux so far: with no OpenGL context
      on Windows until M2.6, nor on macOS until M2.7, it runs there in an
      empty window (ADR-0019). The user chose to ship it on all six
      targets anyway;
    - the image is tagged with the version and `latest`;
    - the apt repository is signed and lives on GitHub Releases;
    - crates.io takes a token from a CI secret.
  - M11.2 (signing, notarization and the game's packages) is still ahead.
- **Decision:**
  - **Targets:** aarch64 Linux (gnu) and Windows (MSVC) join ADR-0001's
    targets. A release builds all six:
    `{x86_64,aarch64}-{unknown-linux-gnu,pc-windows-msvc,apple-darwin}`.
    Each builds on a hosted runner of its own system and processor, so
    its programs run there before release: `ubuntu-24.04`,
    `ubuntu-24.04-arm`, `windows-2025`, `windows-11-arm`,
    `macos-15-intel` and `macos-15`. macOS ships one archive per
    processor; the universal binary stays with the game's packages
    (M11.1).
  - **`cargo xtask dist [--out DIR]`** builds the release files for the
    machine it runs on:
    - it cooks `assets/`, and builds `nadir-cook` and the sandbox in
      release, `--locked`;
    - it lays out `nadir-<version>-<target>/`: the two executables, the
      sandbox's cooked atlases in `assets/` beside it, `README.txt` and
      `LICENSE`. On Windows and macOS the README says the sandbox shows
      an empty window until M2.6 and M2.7;
    - it runs them:
      - `nadir-cook --version` must print the version;
      - the laid-out cook must cook `assets/` into the atlases
        `target/cooked` has, byte for byte;
      - the sandbox must refuse the scene `none`, which it does before
        it opens a window;
    - it packs a `.zip` on Windows, with the system's `tar.exe`, and a
      `.tar.gz` elsewhere.
    - On Linux it also makes two Debian packages with `dpkg-deb`:
      - `nadir-cook`, as `/usr/bin/nadir-cook`;
      - `nadir-sandbox`, in `/usr/lib/games/nadir-sandbox` with its
        atlases, and linked from `/usr/games/nadir-sandbox`.

      A package's file is named for the release's version
      (`nadir-cook_0.2.0-rc.1_arm64.deb`), while its control says Debian's
      (`0.2.0~rc.1`): GitHub turns `~` into `.` in an asset's name.
      `dpkg-shlibdeps` gives each package's dependencies on the
      libraries it links (`libc6 (>= 2.34), libgcc-s1 (>= 4.2)` from an
      `ubuntu-24.04` build). The sandbox also depends on the libraries it
      loads at run time: `libx11-6`, `libegl1` and `libopengl0`.

    It signs nothing and uploads nothing.
  - **Windows** executables link the C runtime statically
    (`target-feature=+crt-static` in `.cargo/config.toml`, for every
    MSVC build). They then need no Visual C++ redistributable, and CI
    tests what ships.
  - **`nadir-cook --version`** prints `nadir-cook <version>`.
  - **`.github/workflows/release.yml`**, on a pushed tag `v*`. Its jobs:
    - `gate` stops unless:
      - the tag is `v` plus `[workspace.package]`'s version;
      - its commit is on `main`;
      - and CI has a successful push run of that commit.

      A version with a `-` is a pre-release.
    - `build` runs one runner per target:
      - `cargo xtask dist`;
      - on Linux, the archived sandbox's `--capture` with llvmpipe;
      - and, on the two Linux runners, a cook linked statically against
        musl for the image.
    - `crates` (environment `crates-io`), once every build passed, runs
      `cargo publish --workspace --locked`, which packages and builds
      every crate from its package before it uploads any, then publishes
      them in the order of their dependencies, with the
      `CARGO_REGISTRY_TOKEN` secret. It runs before anything else is
      published: crates.io refuses what no local check sees, and a
      refusal then leaves nothing out. cargo refuses to start if
      crates.io has any of them at the version already, so each attempt
      leaves out those it has. crates.io takes 5 new crates at once and
      then one each 10 minutes, so an attempt it stops with `status 429`
      waits 10 minutes and tries again, up to 15 times; the first
      release, of 13 new crates, takes about 80 minutes.
    - `release` (environment `release`, `contents: write`), once the
      crates are out:
      - makes the flat apt repository from the two Linux targets' `.deb`s with
        `.github/release/apt-repo.sh`: `Packages`, `Packages.gz`,
        `Release`, and `InRelease` and `Release.gpg` signed with the
        `APT_SIGNING_KEY` secret, plus the public key as
        `nadir-archive-keyring.gpg`;
      - sums every file into `SHA256SUMS`;
      - creates the GitHub release as a draft with all of them, then
        publishes it.

      A pre-release is not marked latest. A draft from a failed attempt
      is filled again; a published release is never changed.
    - `image` (`packages: write`), once the crates are out, logs in to
      ghcr.io with the job's token
      and builds `ghcr.io/jabbott-iii/nadir-cook` for `linux/amd64` and
      `linux/arm64` with `docker buildx`, from `tools/cook/Dockerfile`:
      `FROM scratch`, the static cook, `LICENSE`, nothing run. The
      daemon's own builder makes one platform at a time on these runners,
      so the job makes a `docker-container` builder (BuildKit's
      `moby/buildkit` image). It pushes with no provenance attestation, so
      the index lists the two platforms alone, and tags the version and,
      unless it is a pre-release, `latest`. It then runs the pushed amd64
      image's `--version`.

    Each build checks that its runner's host is its target, and runs
    `cargo --locked xtask dist`: a Cargo.lock that a version's raise
    left behind fails there. A required reviewer on `crates-io` holds the
    whole release. The gate is a check of the tagged commit's own
    workflow, not an access control: a `v*` tag ruleset limits who can
    tag. The workflow may use `actions/checkout` and `upload-artifact` /
    `download-artifact` only. Only `release` may write contents, and only
    `image` packages; `cargo xtask workflows` checks both.
  - **apt** reads the newest release:

    ```
    deb [signed-by=/usr/share/keyrings/nadir-archive-keyring.gpg] https://github.com/jabbott-iii/Nadir/releases/latest/download ./
    ```

    apt asks for `…/latest/download/./InRelease`. On 2026-11-01 GitHub
    redirected such a path to the newest release's asset, as it does
    without the `./`. Locally, apt 2.8.3 verified an ed25519-signed
    `InRelease` made by the script, fetched both packages, and refused a
    tampered `InRelease` and `Packages.gz`.
  - **crates.io** gets 13 crates:
    - the facade, as the package **NadirGE**, whose library keeps the
      name `nadir` (`[lib] name`), so code still writes `nadir::`;
    - `nadir-cook`;
    - and the eleven `nadir-*` crates the facade needs.

    `publish = false` keeps the sandbox, `xtask`, `nadir-bench`,
    `nadir-audio` and `nadir-debug` off it; the last two have no code yet.
    `[workspace.package]` holds the shared metadata, which every crate
    for crates.io inherits, with a description of its own. The user's
    `name = "NadirGE"` there, which cargo ignores in that table, moved to
    `crates/engine/Cargo.toml`. `[workspace.dependencies]` gives each
    workspace crate its path and the release's version.
  - **`cargo xtask crates`,** in `cargo xtask ci` after `layers`, fails
    when a crate that crates.io gets:
    - lacks a description, license or repository;
    - is at another version than NadirGE;
    - or depends on a workspace crate that crates.io does not get, or by a
      requirement other than `^<version>`.
  - **Docs:** the dependency matrix and `cargo test -p NadirGE` name the
    package. `docs/05-release.md` gains "Engine releases": the secrets,
    the one-time settings and the steps of a release.
- **Consequences:**
  - Good:
    - A tag publishes everything at one version, from a commit CI
      passed, with each program run on its own system and processor.
    - The apt repository needs no server: the release's assets are the
      repository, signed by a key only the `release` environment holds.
    - The image is the static cook alone: no base image to keep up to
      date, and nothing to emulate when it builds.
    - A crate of one release never builds against an older release's
      crates. A manifest without what crates.io requires fails CI
      (`cargo xtask crates`); one that will not build from its package
      fails the `crates` job before any crate is uploaded; and anything
      else crates.io refuses stops the release before the GitHub release
      and the image go out.
  - Bad:
    - Nothing is signed or notarized until M11.2. macOS quarantines a
      downloaded archive (its README says how to clear that), and
      SmartScreen warns on Windows.
    - The Windows and macOS archives carry a sandbox that shows an empty
      window until M2.6 and M2.7.
    - The first release spends about 80 minutes on crates.io's limit for
      new crates, unless crates.io raises it for the account.
    - The Linux programs need glibc 2.34 or newer (the `ubuntu-24.04`
      build's symbols), not `docs/03-platforms.md`'s 2.31 floor, which
      stays the game packages' (M11.1).
    - apt sees only the newest release, and an `apt update` while a
      release publishes can fetch an `InRelease` and a `Packages.gz` of
      two releases, failing until it runs again.
    - `cargo xtask ci` runs on x86_64 Linux and Windows and arm64 macOS
      only. The arm64 Linux and Windows targets, and Intel macOS, are
      built and run only by a release (and passed clippy here, once).
    - The packages fail `lintian` on a missing `changelog.gz` and on
      unstripped executables (kept, for symbolicated backtraces), and
      warn on a copyright notice and missing manual pages. apt does not
      check these.
    - The first publish of 13 new crates needs a token: trusted
      publishing works only on crates that exist.
    - crates.io shows each crate the repository's README, which is the
      design bundle's.
    - `windows-11-arm` and `macos-15-intel` are images GitHub may retire
      before the others.
- **Alternatives considered:**
  - `nadirge-*` for every crate: free too, but a rename through every
    manifest, doc and check, when only `nadir` is taken.
  - The apt repository on the demo page's Pages site: every version
    kept, but `pages.yml` would rebuild it from release assets at each
    deploy, and the two workflows would depend on each other.
  - `.deb` files with no repository: no key to keep, but no
    `apt upgrade`.
  - An image `FROM debian` with the glibc cook: a base image to update,
    and the sandbox could not run in it anyway.
  - Cross-compiling the arm64 targets on x86_64 runners: nothing would
    run on arm64 before release.
  - A container action (`docker/build-push-action`), or
    `rust-lang/crates-io-auth-action` for trusted publishing: third-party
    actions, where a few `docker` and `cargo` commands do.
- **Revisit when:**
  - M11.2 signs and notarizes the game's packages (then the engine's
    archives too);
  - GitHub announces the retirement of `macos-15-intel` or
    `windows-11-arm`;
  - all 13 crates exist on crates.io (then trusted publishing can replace
    the token);
  - apt users need an older version than the newest;
  - `nadir-audio` or `nadir-debug` gains code that the facade uses (then
    crates.io gets it).

## ADR-0037 — The Apache-2.0 header on every source file; NOTICE at the root and in every release file, the demo download and the crates; third-party notices kept beside their material

- **Status:** Accepted
- **Date:** 2026-11-01
- **Context:**
  - The user asked for an Apache-2.0 `NOTICE` at the root and the
    license's headers on all source files, then approved the rest below:
    `NOTICE` in every release file, the RFC 8259 notice beside the
    examples, both files in each crate for crates.io, and a check of the
    headers. `LICENSE`'s appendix already
    names the holder: "Copyright 2026 Joseph Anthony Abbott III".
  - The license's section 4(d) binds a redistributor to a NOTICE only "if
    the Work includes a "NOTICE" text file as part of its distribution". A
    `NOTICE` in the repository alone does not reach ADR-0036's archives,
    packages and image, or the demo page's download (ADR-0029, ADR-0033).
  - Some files cannot start with a comment: nadir-gfx refuses a GLSL
    source whose first line is not `#version 330 core`
    (`crates/gfx/src/validate.rs`), a script needs its `#!` first, and an
    HTML page its doctype.
  - A review of the repository found one piece of third-party material:
    `crates/codec/tests/json/rfc8259_image.json` and
    `rfc8259_locations.json` are the examples of IETF RFC 8259, section
    13, with copies in `fuzz/corpus/json` and KBJ encodings in
    `fuzz/corpus/kbj`. The IETF Trust's Legal Provisions (TLP 5.0) count
    JSON as a Code Component, under the Revised BSD License, whose notice
    must go with it: the license's text, or the section 6.d legend "in the
    program or other file that includes the Code Component". `cargo
    package` ships the examples in nadir-codec.
  - Everything else is the project's own: the sprites, the other fixtures
    (`make_vectors.py` regenerates its vectors byte for byte), the
    corpora, the shaders and the site. The inflate decoder, `Pcg32` and the
    site's GitHub mark were checked and need no notice.
- **Decision:**
  - **The header:** the appendix's boilerplate, word for word, in each
    file's comment syntax and followed by a blank line, on every source
    file: Rust, GLSL, the Python and shell scripts, the site's HTML, CSS
    and JS, the `Makefile`, the Dockerfile and the workflows (279 files on
    2026-11-01). It goes first, or after a `#!` line, an HTML doctype or a
    GLSL `#version 330 core`. Configuration and data carry none: TOML,
    Markdown, JSON(C), test vectors, corpora, assets, goldens, the issue
    templates and `dependabot.yml`.
  - **`NOTICE`** holds the project's name and copyright line, and nothing
    else a license does not require there, as the ASF's guidance has it.
  - **It ships beside `LICENSE`** in each release archive and in the demo
    page's download, whose READMEs say "see LICENSE and NOTICE", and at
    `/NOTICE` in the image. In each `.deb` it goes in
    `/usr/share/doc/<package>/`, beside the `copyright` file, which points
    to the license's text in `/usr/share/common-licenses/Apache-2.0`;
    Debian keeps no NOTICE.
  - **Each crate for crates.io keeps copies of both** in its folder, as
    cargo leaves them out of its package otherwise: from outside the folder
    it takes only `Cargo.lock` and the files that `readme` and
    `license-file` name. They are `crates/*/LICENSE` and `NOTICE`, and
    `tools/cook`'s, for the 13 crates without `publish = false`.
    `cargo xtask crates` fails a crate without them, or with copies that
    differ from the root's.
  - **`cargo xtask headers`**, in `cargo xtask ci` after `unsafe-audit`,
    fails a source file whose header is missing, altered or out of place,
    and names the line and what it should be. It knows the kinds above by
    extension or name, and `.metal` too, for M10's shaders. Its text is
    the appendix's, which a test compares with `LICENSE`.
  - **Third-party notices stay with their material:** the RFC 8259
    examples keep the IETF Trust's section 6.d legend, with the credit to
    the IETF and the RFC that its section 4.d asks for, in
    `crates/codec/tests/json.rs`, which reads them and ships beside them.
    A file beside the copies in `fuzz/corpus` would be read as a seed.
- **Consequences:**
  - Good:
    - Whoever passes on a release archive, the image, the download or a
      crate's package has the license and the notice to pass on with it
      (sections 4(a) and 4(d)). A `.deb` carries the notice, and its
      `copyright` file points to the license's text, which every Debian
      system keeps.
    - The header is the same text in every file; `cargo xtask headers`
      keeps it so, and `AGENTS.md` and `CONTRIBUTING.md` say where it goes
      in a new one.
  - Bad:
    - Each source file is 14 lines longer (16 in CSS and HTML, whose
      comment opens and closes on lines of its own), and the lines below
      its header moved down as many.
    - 26 copies to keep: a change to `LICENSE` or `NOTICE` is copied to
      each crate (`cargo xtask crates` names the ones that differ). Git
      keeps one copy of identical files, so they cost no space.
    - A new kind of source file (another extension) is unchecked until
      `kind` in `xtask/src/headers.rs` knows it.
    - `cargo xtask dist`, `cargo xtask site` and the image job read
      `NOTICE`, so a checkout without it fails them.
  - Follow-up: whether the image's static cook and the archives should
    carry the notices of what they link statically (musl in the image,
    Rust's standard library everywhere) was not reviewed.
- **Alternatives considered:**
  - An `SPDX-License-Identifier: Apache-2.0` line alone: shorter, but not
    the appendix's boilerplate.
  - The RFC 8259 notice in `NOTICE`: everyone who passes on a release file
    would carry it, though none of them holds the examples.
  - JSON written here in place of the RFC 8259 examples: no third-party
    material at all, but the tests, corpora and docs that use them
    rewritten, beyond the request.
  - `license-file = "LICENSE"`, inherited: cargo copies the file into
    each package from outside its folder, and crates.io still shows
    `license`, but with both fields set cargo 1.99 warns "only one of
    `license` or `license-file` is necessary" once for each crate, 13
    times, on commands that build, such as `cargo clippy` (not on
    `cargo metadata`). It would carry no `NOTICE` either.
  - Symbolic links to the root's files: no copies to keep, but Git for
    Windows checks links out as text files naming their target, and CI
    runs on Windows.
  - No copies at all: section 4 asks this of redistributors, not of the
    licensor, but a redistributor of a crate would have no license text
    to pass on.
- **Revisit when:**
  - a file that is not the project's own enters the repository;
  - cargo stops warning when `license` and `license-file` are both set
    (then `license-file` can replace the `LICENSE` copies);
  - an outside contributor's file needs its own copyright line.

## ADR-0038 — M5.10 split into four tasks; LDtk 1.5.3 and its conventions; the level file `.klvl` (version 1) and the prefab file; how prefabs, reflection and `load_level` behave

- **Status:** Accepted; as built in M5.8, a handle the asset server does not know, and an `Animator`'s clip with no name, are written as `null` with a warning, since `to_value` cannot fail (ADR-0020), and reading them back is an error; for a hash, a nameless clip is written as its handle; as built in M5.9, the cook's `Counts` is `#[non_exhaustive]`, with `Levels { levels, entities }` (a break), a project's job is `ldtk/<its path>`, without `.ldtk`, only the tile sets of the layers it draws are read, a layer whose tiles are all tall is no tile layer, an entity's field with no value is left out and its overrides are in name order, a level's own fields are not cooked, with a warning, a level's tile layers and grid hold at most 2^23 cells together, and the data job reads each prefab of `data/prefabs/` with `prefab::read` and checks its name; as built in M5.10, `load_level` is `App::load_level`, and `nadir::load_level` on a world, with `unload_level`, the resource `CurrentLevel` and an error of its own, `LevelError`, so the facade's `Error` is unchanged; `Clips` knows an atlas by its pages and holds one added twice once more, until each lets go (`Clips::release_atlas`); a level puts back the clear color it replaced when it goes, and its prefabs stay in the `PrefabLibrary`; the engine's `nadir::extract_level` draws the level's tile layers; the download, the release archives and the sandbox's `.deb` carry `data/` and `levels/` beside `atlas/` (ADR-0033, ADR-0036); and the sandbox names its collision layers, so the field's world hash changed once more, colliders now written with their layers' names (`8587378f99a52c1a` → `298521738b5650ef` over the capture, its frames the same); that the download, the release archives and the sandbox's `.deb` carry `data/` and `levels/` beside `atlas/` is superseded by ADR-0041: they carry the pack, `assets/game.kpak`, alone; the level file's version 1 is superseded by ADR-0078's version 2, which gives each entity an id made of its LDtk iid
- **Date:** 2026-11-01
- **Context:**
  - Roadmap task M5.10 ("cook: LDtk importer; scene: prefabs and level
    loading") changes `nadir-cook`, `nadir-scene`, the facade, the
    sandbox, and `xtask` to ship the levels: more than the three crates
    `CLAUDE.md` allows a task. A scoping pass mapped its work and its
    notes, and the user accepted a split and a recommended answer to
    each open question on 2026-11-01. LDtk's editor cannot run where the
    work is done.
  - LDtk has no notion of animated tiles, tall tiles, collision, prefabs
    or component fields, so the cook needs conventions for them. Its JSON
    schema, version 1.5.3 (`https://ldtk.io/files/JSON_SCHEMA.json`), is
    the latest release found; its member names are used below.
  - A new parser must have a fuzz target (`.claude/rules/parsers.md`), and
    `xtask`, which runs the fuzzer, may link only `nadir-core` and
    `nadir-codec` (the dependency matrix): every reader the cook or the
    game takes from a file goes in `nadir-codec`.
- **Decision:**
  - **The split**, run in this order, each at most three packages:
    1. **M5.7** (nadir-codec, xtask): the LDtk reader, the level file
       reader, the prefab file reader, their fuzz targets, this ADR and
       the roadmap's split.
    2. **M5.8** (nadir-scene, the facade): `Handle` reflection, the
       context's slots, `PrefabLibrary` with `extends`, a level's entity
       spawn, and the facade's `Sprite`, `Collider` and `Animator`
       reflected.
    3. **M5.9** (nadir-cook, the sandbox): LDtk to `levels/<name>.klvl`,
       and the sandbox's field and props as an LDtk project and prefabs.
    4. **M5.10** (the facade, the sandbox, xtask): `load_level`, the
       sandbox's field drawn from its level, and `levels/` and `data/`
       shipped. It keeps M5.10's number, so M5.17 and M9.1 still depend on
       levels loading. New numbers rather than `M5.10a`, which
       `cargo xtask features` refuses. All four are the feature "Levels
       and prefabs", which each ticks itself into.
  - **LDtk version:** 1.5.3, recorded here and in
    `docs/subsystems/assets-and-codecs.md` ("LDtk version"), not in
    `assets/README.md`, which the cook would list as a file it skips. The
    reader takes a `jsonVersion` of 1.5.x only; any other is refused with
    a note to save the project with LDtk 1.5.3. A project with
    Multi-Worlds (a non-empty `worlds`) is refused.
  - **The LDtk reader** (`nadir_codec::ldtk`, cook only): reads the
    members it needs and ignores the rest. It checks: an `intGridCsv` of
    `__cWid` × `__cHei` entries in an IntGrid layer; a tile's `f` of 0 to
    3 and its `t` a tile of its layer's tile set; every tile set, layer
    and entity definition a uid refers to; a level external (an
    `externalRelPath`) exactly when its `layerInstances` is `null`; and an
    external level's `.ldtkl` naming a level of its project. Errors name
    the member path.
  - **Conventions** (M5.9 applies them):
    - **Animated tiles:** a tile set tile whose `customData` is
      `{"frames": N, "ms": M}` starts an animation of the N tiles from it,
      each shown M ms, as `render::Tile::animated`.
    - **Tall tiles:** a tile whose `customData` is `{"tall": [C, R]}` is
      the top-left tile of a block of C × R tiles. Placed in a cell, it is
      not a cell's tile but a sprite of the block, whose bottom-left cell
      is that cell and whose feet are the bottom middle of the block, as
      the sandbox's tall walls are (`TileSet::block_uv`).
    - **Collision:** the IntGrid layer named `Collision`; every non-zero
      value is solid, in the collision layer "World".
    - **Prefabs:** an entity spawns the prefab of its identifier in
      snake_case (`EnemyBase` → `enemy_base`).
    - **Overrides:** an entity field named `Component__field` (more `__`
      for nested fields) overrides that field of that component. Int,
      Float, Bool, String, Multilines, FilePath and enum fields map to
      their JSON value; Point, Color, Tile, EntityRef and array fields are
      refused in version 1.
    - **Placement:** a level's top left is at (0, 0); `worldX` and
      `worldY` are not used, as one level loads at a time. A layer's
      `__pxTotalOffsetX` and `Y` apply to its tiles and entities, and an
      offset on the `Collision` layer is refused. Each level of a project
      is a `.klvl` of its own, `levels/<its identifier in
      snake_case>.klvl`, and two of one name in a cook are an error.
    - **Drawing:** tile layers (Tiles, AutoLayer, and an IntGrid's auto
      tiles) are drawn from the bottom of LDtk's list up, each in sort
      layer 0 at a depth of its place from the bottom (0, 1, …), behind
      every y-sorted sprite; a layer that is not `visible` is left out.
      Tall tiles are y-sorted sprites in sort layer 1, the sandbox's. A
      layer's opacity below 1, a tile's alpha below 1, two tiles in one
      cell, and a tile set with `spacing` or `padding` are refused.
    - **Side outputs:** a project that turns on backups, the simplified
      export, an image export or the Tiled export is refused, with the
      setting to turn off. An `.ldtkl` no project claims is an error.
  - **The level file** `levels/<name>.klvl`, version 1, is KBJ, read with
    `nadir_codec::level::parse`, which checks the version first (any
    other is not supported) and refuses an unknown member. Its members:
    `version` (1); `size`, the level's `[w, h]` in pixels;
    `background`, `[r, g, b]`; `assets`, the paths it uses in byte order,
    each tile set's atlas among them; `tilesets`, each
    `{atlas, sprite, columns, rows, animations: [{tile, frames, ms}]}`;
    `layers`, drawn first to last, each
    `{tileset, size: [columns, rows], cell, origin: [x, y], layer, depth,
    cells}`, with one integer a cell, row by row: 0 for none, otherwise
    1 + the tile + 65536 × its flip (1 for x, 2 for y); an optional
    `grid`, `{size, cell, origin, layer, solid}`, with `solid` one 0 or 1
    a cell; `tall`, each `{tileset, tile, size: [c, r], feet: [x, y],
    layer}`; `entities`, each `{prefab, position: [x, y], overrides}`,
    with `overrides` an object of component names; and the optional
    `music`, `ambience` (asset paths) and `camera` (`[x, y, w, h]`).
    Positions are whole pixels. The cook writes it, as it writes the
    atlas file; the game reads it.
  - **The prefab file** `data/prefabs/<name>.kbj`, cooked from
    `assets/data/prefabs/<name>.jsonc`, is read with
    `nadir_codec::prefab::parse` (or `prefab::read` from a JSON value, for
    the cook to check its source): `{name, extends?, components}`, no
    other member. A prefab's name is lowercase letters, digits and `_`,
    and equals its file's stem (nadir-scene checks that). `extends` names
    another prefab. `components` maps component type names to values,
    none `null`: a derived prefab cannot remove a base's component in
    version 1.
  - **Fuzz targets:** `ldtk` (each input as a project, and as an external
    level of a fixed project), `level` and `prefab`, with seeds in
    `fuzz/corpus/<target>/`.
  - **Prefabs** (M5.8): base, then derived, then a level's per-instance
    overrides apply onto one value per component; an override may add a
    component the prefab lacks. An `extends` chain stops at 16, and a
    cycle is an error naming it (`slime -> enemy_base -> slime`), as is a
    missing base. An unknown component at spawn is an error naming the
    prefab's cooked path, the prefab and the component, and the failed
    spawn leaves no entity; the cook's errors name the `.jsonc`. Each
    prefab is checked against the registry when it loads, and the cook
    checks that each LDtk entity's prefab exists; the debug-build check of
    every prefab file at startup is deferred, as listing a `Source` would
    add nadir-assets to M5.8. `spawn` takes the library, the registry and
    the server as arguments, so nadir-ecs needs no change, and returns
    each entity with its position, for the facade to give it its
    `Transform`.
  - **Reflection** (M5.8): `ReflectContext` holds the asset server
    shared while hashing, so a hash never loads, and exclusive with a
    `Scope` while loading; a handle the server does not know is an error,
    not a panic. While hashing (`is_hashing()`), every `Sprite` leaves out
    its texture, uv, size, pivot and `flip.x`, which `nadir::animate`
    writes, as a flag cannot tell which sprites have an `Animator` or a
    `Facing` (a departure from M4.6's note: the fields are the game's on
    other sprites); a per-field marker waits for M9.4's `saved` flag. A
    prefab writes a sprite as `{"atlas": <path>, "sprite": <name>,
    "frame": <index>}`; written back it gives the texture's path and uv;
    the texture is required. The game declares its collision-layer names
    (`App::collision_layers(&["World", "People"])`); `LayerMask::ALL` is
    `"all"`, an unnamed bit its number, and an empty `{}` collider an
    error. An `Animator` whose clip has no name cannot be written.
    `ReflectErrorKind`, `FieldInfo`, the cook's `Counts` and `CookError`,
    and the facade's `Error` become `#[non_exhaustive]` in the task that
    first adds to them, a break recorded then.
  - **`load_level`** (M5.10): reads the `.klvl` and its prefabs before it
    returns, while textures stream in as they do now; despawns only the
    entities the previous level spawned; takes its clear color from the
    level; gives no grid when the level has none; and skips the clips of
    an atlas the game already added (`Clips` tracks them), so the
    sandbox's global atlas is no `NameTaken`. A missing `.klvl` or prefab
    is an error from `load_level`; the release dialog for a missing
    texture moves to M9.1's loading state. M5.10 measures the 500 ms
    level-load budget, which M11.6 enforces. The sandbox's person is
    still spawned in code; its walls, trees and rocks come from the
    level in map.rs's order, so that the captures' frames stay those of
    M5.5. The world hashes change once, in M5.8 (three more registered
    types), which records them; M5.10 compares with M5.8's.
  - **The sandbox's level** (M5.9): `assets/levels/field.ldtk`, written
    once in 1.5.3's format by a scratch script from map.rs's `MAP` (not
    committed), never opened in LDtk; `MAP` stays as the reference that a
    test compares the cooked level with. A tile set's `relPath` may use
    `..` only to stay inside `assets/`.
- **Consequences:**
  - Good:
    - Each task can be finished and checked on Linux alone, and each new
      reader is fuzzed where `xtask` can reach it.
    - The level and prefab formats are checked as strictly as the atlas
      file, and an LDtk project from another version is refused before
      it is misread.
  - Bad:
    - Four tasks where there was one, and the roadmap's M5.10 notes are
      spread over them.
    - The conventions are ours: a project made in LDtk needs the tile
      sets' custom data, the `Collision` layer and the field names written
      as above, and nothing in the editor checks them; the cook does.
    - `field.ldtk` was not saved by LDtk, so the reader is tested on files
      written from the schema, not on the editor's own output, until
      someone opens and saves it in LDtk 1.5.3.
    - Leaving the animated sprite fields out of every sprite's hash
      leaves out the fields of sprites the game moves by hand too.
  - Follow-up: M5.8 sets the status lines of ADR-0020 (`Handle`
    reflection), ADR-0024 (`Animator` reflected) and ADR-0025 (what the
    hash leaves out) when it builds them.
- **Alternatives considered:**
  - M5.10 in one task: past the three-crate limit.
  - `M5.10a` to `M5.10d`: `cargo xtask features` reads only `M<n>.<n>`,
    and teaching it suffixes changes xtask for a name.
  - Any 1.x `jsonVersion`: LDtk changes members between minor versions.
  - LDtk's enum tags for animated and tall tiles: they carry no numbers.
  - Chunked tile indices in the level file: chunking is the renderer's
    job, and a 256 × 256 level is 65,536 entries, far under KBJ's cap.
  - The level writer in nadir-codec: the atlas file's precedent puts the
    writer in the cook, and the reader's tests encode JSON text.
  - The prefab reader in nadir-scene: it would have no fuzz target.
  - A committed generator of `field.ldtk`: a second source of the level
    to keep beside `MAP`.
- **Revisit when:**
  - LDtk releases a version whose `jsonVersion` is not 1.5.x and the
    project is saved with it;
  - a level needs a convention above that it cannot meet (a flipped tall
    tile, an offset collision layer, a Point or array field);
  - the debug-build prefab check at startup is wanted (a `Source` listing
    or an index the cook writes);
  - M9.4's `saved` flag gives the reflect macros a per-field marker.

## ADR-0039 — The facade's package is `nadir_engine`; each crate for crates.io has a README of its own, whose examples are tested; the crates go to 0.1.1

- **Status:** Accepted; its version, 0.1.1, is superseded by ADR-0040 (0.2.0); nadir-audio, added for crates.io in M6.7, has a README in its shape (ADR-0050), and so has nadir-debug, added in M7.6 (ADR-0058)
- **Date:** 2026-11-01
- **Context:**
  - Release v0.1.0 (ADR-0036) put twelve of the thirteen crates on
    crates.io at 0.1.0, from `nadir-core` to `nadir-cook`; on 2026-11-01,
    `NadirGE`, the facade, was not there. A version once published cannot
    be published again.
  - The user asked for the facade's package to be named `nadir_engine`, for
    every crate's documentation to serve the developers who would use it,
    and for the crates to go to 0.1.1, ready for crates.io. Neither
    `nadir_engine` nor `nadir-engine`, which crates.io takes for the same
    name, was taken.
  - Every crate's crates.io page showed the repository's README
    (`readme.workspace = true`), which is about the whole engine; most
    crates' own docs were a few lines with no example.
  - The release workflow's token is limited to the crates `nadir-*` and
    `NadirGE` (`docs/05-release.md`), a pattern that may not match the
    underscore of `nadir_engine`.
- **Decision:**
  - **The facade's package is `nadir_engine`**, its library still `nadir`,
    so a game writes `nadir_engine = "0.1"` and `use nadir::prelude::*`.
    The workspace's dependency key stays `nadir` (`package =
    "nadir_engine"`), so no crate's code changes. The name is the user's,
    with an underscore, though the other crates use hyphens.
  - **Every crate goes to 0.1.1**, `[workspace.package]`'s version and each
    of `[workspace.dependencies]`, as `cargo xtask crates` checks.
  - **Each of the 13 crates has a `README.md` of its own** (`readme =
    "README.md"`), its crates.io page, in one shape: what it is, how it
    fits in Nadir and how a game reaches it, its status, how to use it with
    an example, its features and platforms where they apply, links to its
    API reference, its design and the engine, and its license.
  - **Each crate's docs** (`//!` in `src/lib.rs`), its docs.rs page, say
    what it is, how it fits, its main items by purpose, and what matters
    to use it well, with examples that are doc tests.
  - **A README's examples are doc tests too:** each `src/lib.rs` has a
    `#[cfg(doctest)]` item whose doc is the README, so that the examples on
    crates.io compile as the API changes.
  - **docs.rs** documents the crates' optional features (`profile`, `png`,
    `dev`), and `nadir-sys`, `nadir-platform` and `nadir-gfx` for Linux,
    Windows and macOS (`[package.metadata.docs.rs]`).
  - The repository's README stays the repository's.
- **Consequences:**
  - Good:
    - Each crate's page says what that crate is for and how to start; the
      facade's is the engine's guide.
    - An example that stops compiling fails `cargo test`, as the crate docs'
      do.
  - Bad:
    - Thirteen READMEs to keep true as the crates change, beside the crate
      docs they partly repeat.
    - `NadirGE`, never published, leaves nothing to point users from; the
      twelve crates at 0.1.0 stay there, with no facade of that version.
    - The facade's name breaks the workspace's hyphenated naming.
  - Follow-up, for a maintainer: give the crates.io token `nadir_engine`
    in its crate scopes, or a pattern that matches it, before the next
    release, as `publish-new` must reach the new name.
- **Alternatives considered:**
  - `nadir-engine`: matches the other crates and the token's `nadir-*`,
    but not the name the user chose.
  - Keeping `NadirGE`: the user asked for the change.
  - One README for every crate, the repository's: it says nothing of the
    crate a reader is looking at.
  - `#![doc = include_str!("../README.md")]` as the crate docs: one text to
    keep, but the README's shape is a landing page's, and the crate docs
    that already reference the design would be lost.
- **Revisit when:**
  - a crate is added for crates.io (it gets a README in this shape);
  - crates.io's trusted publishing replaces the token (then its scopes no
    longer matter).

## ADR-0040 — The crates go to 0.2.0, as M5.8 and M5.9 broke public enums

- **Status:** Accepted; its version, 0.2.0, is superseded by ADR-0044 (0.3.0)
- **Date:** 2026-11-02
- **Context:**
  - ADR-0039 set every crate at 0.1.1, ready for crates.io, where twelve
    are at 0.1.0 (ADR-0036). 0.1.1 was never published.
  - Since then, M5.8 made nadir-scene's `ReflectErrorKind`
    `#[non_exhaustive]`, with the variants `MissingField`, `NoContext`,
    `BadAssetPath` and `UnknownName`, and M5.9 made nadir-cook's `Counts`
    `#[non_exhaustive]`, with `Levels` (ADR-0038). Code that matches either
    exhaustively, as 0.1.0 allowed, does not compile against them.
  - Cargo takes a 0.x version's second number as its major one: a crate
    that asks for `0.1` takes 0.1.1 as compatible, so the breaks published
    as 0.1.1 would break builds that `cargo update` reaches. The user asked
    on 2026-11-02 for the crates to go to 0.2.0 for publishing.
- **Decision:**
  - **Every crate goes to 0.2.0**, `[workspace.package]`'s version and each
    of `[workspace.dependencies]`, as `cargo xtask crates` checks. 0.1.1 is
    not published.
  - The crates' READMEs, the repository's README, `AGENTS.md`'s status,
    the facade's crate docs and `docs/05-release.md` name 0.2
    (`nadir_engine = "0.2"`). The roadmap's notes and the earlier ADRs keep
    0.1, as history.
  - This supersedes only ADR-0039's version.
- **Consequences:**
  - Good: a game on 0.1 is not broken by `cargo update`, and the breaks
    are a new version as Cargo reads one.
  - Bad: crates with no break, `nadir-sys` say, go to 0.2.0 too, as the
    workspace keeps one version (ADR-0036); and the 0.1 line ends at 0.1.0,
    with no facade on crates.io (ADR-0039).
- **Alternatives considered:**
  - 0.1.1 with the breaks: Cargo would offer it to code it breaks.
  - 0.1.1 from before M5.8 (`21751b4`), then 0.2.0: two releases where
    the user asked for one.
  - Only nadir-scene and nadir-cook at 0.2.0: the workspace's one version
    (ADR-0036) and `cargo xtask crates` require all of them to agree.
- **Revisit when:**
  - the crates reach 1.0, when a break needs a major version;
  - or the crates stop sharing one version.

## ADR-0041 — M5.13 split into three tasks; the pack's reader in codec; every cook writes `game.kpak`, which release builds read

- **Status:** Accepted: the split, and release builds reading `<assets>/game.kpak`, which the user chose on 2026-11-02; proposed with them, for review: the format's details, and every cook writing the pack; as built in M5.11, the reader's checks run in the order its docs list, two entries may share bytes only as one blob (the same offset, sizes, codec and CRC), and every read of an entry checks its CRC, not only the first; as built in M5.12, every cook writes the pack after the stale files are removed and before the cache, only when its bytes change, having read it back with the game's reader, and the pack is not in the cook's `Report` and its errors are `CookError`'s existing variants, so the cook's API is unchanged; `PackSource` keeps the file open behind a mutex and reads only an entry's bytes under it; as built in M5.13, proposed for review: a pack that is there but does not open is logged by `App::new`, and every load then fails with the error that opening it gave, rather than reading the loose files beside it; the facade picks the source in a private function whose choice the tests make, since `cargo xtask ci` tests with `dev`; and `cargo xtask dist` checks the pack it ships against the laid-out cook's, in place of the loose folders
- **Date:** 2026-11-02
- **Context:**
  - Roadmap task M5.13 ("pack files") asks for the `.kpak` writer in the
    cook, `PackSource` in nadir-assets with its TOC fuzzed, and release
    builds that read the pack. That changes nadir-codec, xtask,
    nadir-cook, nadir-assets and the facade: more than the three packages
    `CLAUDE.md` allows a task. The user chose on 2026-11-02 to split it
    in three, as ADR-0038 split M5.10.
  - A parser must have a fuzz target (`.claude/rules/parsers.md`), and
    `xtask`, which runs the fuzzer, may link only `nadir-core` and
    `nadir-codec` (the dependency matrix), so the TOC reader goes in
    `nadir-codec`, as ADR-0038 put the level and prefab readers there.
  - The format of `docs/subsystems/assets-and-codecs.md` ("Pack file
    `.kpak` (version 1)") leaves open what the TOC's CRC covers, what an
    entry's CRC covers, how the string table is laid out, and where the
    TOC ends.
  - The cook's outputs are loose files below `atlas/`, `data/` and
    `levels/`, listed in its cache (ADR-0031); dev builds will reload them
    as they change (M5.17); release builds, without `dev`, read loose files
    too, until now (ADR-0030).
- **Decision:**
  - **The split**, run in this order, each at most three packages:
    1. **M5.11** (nadir-codec, xtask): `nadir_codec::kpak`, the pack's
       reader: the header, the TOC and its string table checked, an
       entry found by a binary search of the path hashes, and an entry's
       bytes checked against its CRC and decompressed; hand-made vectors;
       the `kpak` fuzz target and its seeds; this ADR and the roadmap's
       split.
    2. **M5.12** (nadir-cook, nadir-assets): the cook writes the pack, and
       `PackSource` reads it, with the round trip and a damaged entry
       tested.
    3. **M5.13** (the facade, xtask, the sandbox): release builds read the
       pack, and the release files and the demo page's download ship it.
       It keeps M5.13's number. New numbers rather than `M5.13a`, which
       `cargo xtask features` refuses.
  - **The format** fills in what the design left open, at version 1, all
    numbers little-endian:
    - The header is the design's 32 bytes. Bit 0 of `flags` says a string
      table follows the TOC entries; the other bits, and `reserved`, are
      0.
    - The TOC is at `toc_offset`, a multiple of 16, and runs to the end of
      the file: `toc_size` bytes, the `entry_count` entries of 32 bytes,
      then the string table if there is one. `toc_crc32` is the CRC-32
      (`nadir_core::hash::crc32`) of those `toc_size` bytes.
    - The string table is, for each entry in TOC order, its path's length
      as a `u16` and the path's bytes. The reader checks that each path
      hashes to its entry's `path_hash`.
    - An entry's `crc32` is the CRC-32 of its stored bytes, checked before
      they are decompressed, so that a damaged entry is a checksum error
      that names its path, from the string table, not a KLZ error.
    - The entries are in ascending `path_hash` order, no hash twice; each
      starts at a multiple of 16 between the header and the TOC, and two
      may share bytes (dedup); codec 0 stores `raw_size` bytes as they
      are, codec 1 as KLZ. `entry_count` is at most `Limits::max_entries`,
      the design's 1,000,000 pack entries, and each size at most
      `Limits::max_decoded_bytes`.
  - **Where the pack is:** every cook writes `OUT/game.kpak`, of the
    outputs its cache lists, with the string table, so the pack and the
    loose files are always one cook; the cook owns that file as it owns
    `atlas/`, `data/` and `levels/` (M5.12).
  - **Who reads it:** the facade, without `dev`, reads
    `<Config::assets>/game.kpak` through a `PackSource` when that file is
    there, and the loose files otherwise; with `dev` it reads the loose
    files, which hot reload watches (M5.17). `LooseSource` stays in every
    build. The release files and the download ship `game.kpak` in
    `assets/` in place of the loose folders (M5.13).
- **Consequences:**
  - Good: each task is reviewable alone, and the reader is fuzzed before
    anything writes a pack; a damaged entry names its path; the game's
    tests, which run without `dev`, read the pack wherever `cargo xtask
    cook` wrote one, and the loose files in folders that have none.
  - Bad: every cook packs every output again, even when no job changed,
    which costs time in proportion to the game's assets (M5.12 measures
    it; M5.17's 1 s may need a cook that skips it, with the option in the
    cache's `options`, ADR-0031); and `target/cooked` holds each output
    twice, loose and packed.
- **Alternatives considered:**
  - M5.13 whole, across five packages: against `CLAUDE.md`'s limit.
  - Two tasks, the reader with the cook's writer, then `PackSource` with
    the facade: `PackSource`'s tests would need the cook's packs from a
    task already done, and the reader's fuzzing would wait on the writer.
  - The TOC reader in nadir-assets: `xtask` cannot link it, so it could
    not be fuzzed.
  - The entry's CRC over its raw bytes: a damaged KLZ stream would be a
    KLZ error, or a wrong decode, before the CRC could name it.
  - A pack only when asked (`--pack`): a pack left from an earlier cook
    would be read by a release build after a cook without it, older than
    the loose files beside it.
  - `LooseSource` compiled out of release builds: the facade's tests, and
    a game that ships loose files, read them without `dev`.
- **Revisit when:** packing every output takes more than a few hundred
  milliseconds of a cook, which M5.17's 1 s reload cannot afford; a game
  needs files from outside its pack in a release build, such as mods; or a
  second pack version is written.

## ADR-0042 — M5.17 split into four tasks; `cook --watch` in xtask runs a cook built once; the cook rewrites only outputs that changed; reload in nadir-assets and nadir-render, started by the facade under `dev`

- **Status:** Accepted: the split, and M5.17's demonstration run by the session, which the user chose on 2026-11-03; proposed with them, for review: the rest; ADR-0109 moves `cook --watch` into `nadir-cook`, which cooks in its own process on each change
- **Date:** 2026-11-03
- **Context:**
  - Roadmap task M5.17 ("hot reload") asks for `cargo xtask cook --watch`,
    the runtime watcher, and reloading textures, data, levels and shaders
    in dev. A scoping pass found it changes xtask, nadir-cook,
    nadir-assets, nadir-render, nadir-scene, the facade and the sandbox:
    more than the three packages `CLAUDE.md` allows a task. The user chose
    on 2026-11-03 to split it in four, as ADR-0038 split M5.10 and ADR-0041
    split M5.13.
  - `xtask` may not link `nadir-cook` (the dependency matrix), so it can
    only run the cook's binary. `cargo xtask cook` runs it through
    `cargo run --release`, which checks the build on every run and builds
    the cook again whenever an engine crate it uses changed.
  - The `dev` feature belongs to the facade, nadir-platform and the
    sandbox (`docs/01-architecture.md`); nadir-assets has no features,
    and nadir-render's one, `headless-test`, builds its own offscreen
    tests.
  - The cook writes every output of a job it cooks, through a `.tmp` and a
    rename, even when the bytes are those already there; only the pack is
    written when its bytes change (ADR-0041). A watcher of times of change
    would reload every page of a group for one changed sprite, and the
    level for a prefab whose edit leaves it the same.
  - An atlas job writes its files in path order, so `atlas/<group>.kbj`
    comes before the pages it names (`.` sorts before `_` and `/`).
  - ADR-0041 warned that packing every output on every cook may not fit
    M5.17's 1 s; for the sandbox, a cook with nothing to cook takes 0.00 to
    0.01 s, the pack included (M5.12).
  - `docs/01-architecture.md`'s threading table gave the asset workers a
    "dev re-cook", and the watcher the times of "source/cooked" files,
    where the design has the engine never link the cook and the watcher
    poll the cooked files.
- **Decision:**
  - **The split**, run in this order, each at most three packages:
    1. **M5.14** (xtask, nadir-cook): `cargo xtask cook --watch`; the cook
       writes an output only when its bytes change, and an atlas group's
       pages before the files that name them; this ADR and the roadmap's
       split.
    2. **M5.15** (nadir-assets): a reload behind the same handle, and the
       watcher thread that polls the loaded paths' times of change.
    3. **M5.16** (nadir-render): a program rebuilt from new shader
       sources, and a texture reloaded behind its handle, drawn.
    4. **M5.17** (the facade, nadir-scene, the sandbox): under `dev`, the
       game reloads what changed (textures, atlases with their clips,
       prefabs, the current level, shaders), and the demonstration. It
       keeps M5.17's number. New numbers rather than `M5.17a`, which
       `cargo xtask features` refuses.
  - **`cargo xtask cook --watch [--force]`** lives in xtask, not in the
    cook's command line: it builds `nadir-cook` in release once, cooks
    (`--force` for that first cook alone), then polls `assets/` every
    100 ms: what the cook's walk sees, files, folders and links (not
    followed), names starting with `.` left out, each file and link by its
    time of change and its length.
    After a change and one poll with no further change, it cooks again,
    running the built binary; a cook that fails is printed and the watch
    goes on. The binary is the one built at the start: a change to the
    cook's own code needs the watch started again.
  - **The cook rewrites an output only when its bytes change**, the cache
    and the pack too, so that a file keeps its time of change unless its
    bytes do; and within an atlas job it writes the pages before the atlas
    file and the fonts' files that name them, so that a game polling the
    output never reads an atlas file naming pages not written yet. The
    outputs' bytes, the cache's format and the cook's API are unchanged.
  - **No option to skip the pack**: the watch's cooks pack as every cook
    does; ADR-0041's trigger to revisit that stands, measured by M5.14.
  - **The reload and its watcher are nadir-assets'**, compiled in every
    build with no feature, and started by the facade under `dev`, as it
    picks `OnFailure::Placeholder` there (M5.15). The watcher polls the
    loaded paths through `Source::modified`, not a walk of a folder. A
    reload keeps the handle; one that fails keeps the value it had. The
    published API grows but does not break: `LoadState` and `Source` keep
    their shapes.
  - **Shaders:** nadir-render rebuilds a program from sources it is given,
    with no feature and no file reading of its own, and keeps the program
    it had when the new sources do not compile or do not match the
    program's interface (M5.16); the facade, under `dev`, reads the files
    and hands them over (M5.17).
  - **M5.17's Verify:** the session runs it, with a test under `dev` that
    rewrites a cooked file and waits for the change, and with the window:
    timestamped edits made while `cargo xtask cook --watch` and `cargo dev`
    run, the window captured before and after, the reloads' times read
    from the log, and every edit put back.
  - `docs/01-architecture.md`'s threading table: the workers re-cook
    nothing; the watcher polls the loaded cooked files' times.
- **Consequences:**
  - Good: each task is reviewable alone, and the first three are tested
    without a window; an edit reloads only what it changed; the watch pays
    cargo's start once, and keeps watching through a broken file.
  - Bad: the watch runs a cook built when it started; a cook reads each
    output it writes back first, to compare; a game that copies an
    atlas's regions outside what the facade reloads (the sandbox's
    `Sprites`) sees no change until it looks them up again; texture and
    shader reloads can be seen only on Linux until M2.6 and M2.7.
- **Alternatives considered:**
  - M5.17 whole, across seven packages: against `CLAUDE.md`'s limit.
  - Three tasks, asset and shader reload together: the largest task of the
    set, reviewed as one.
  - Shader reload left to the backlog: it changes the roadmap's Do line.
  - `nadir-cook --watch`: a public command line change, and the released
    cook would watch too.
  - `cargo run` on each change: cargo's start on every cook, and a rebuild
    of the cook in release whenever an engine crate changed.
  - A skip-the-pack option in the cache's `options`: a changed options
    string makes every job stale, and a skipped pack goes stale, which
    release builds would read (ADR-0041).
  - A `dev` feature in nadir-assets or nadir-render: a feature table entry
    and a facade feature list for what a runtime setting does.
  - A watcher that walks the output folder: tied to loose files, and it
    would see `.tmp` files and the cache.
  - The game waiting for the cook's cache, written last, before reloading:
    ties the engine to the cook's private file, and misses hand edits.
- **Revisit when:** a cook of one changed file takes more than 0.5 s in
  the watch, half of M5.17's 1 s; a renderer needs to keep a replaced
  texture until the GPU is done with it (Metal, M10); or a game needs to
  reload in a release build, such as for mods.

## ADR-0043 — M5.17: the game's hot reload, under `dev` only; the level made again behind its handles; an atlas's clips found again by name; prefabs replaced in place

- **Status:** Proposed
- **Date:** 2026-11-07
- **Context:**
  - ADR-0042 left the game's side of hot reload to M5.17: under `dev`, the
    facade starts nadir-assets' watcher and watches render's shader
    files, and each frame reloads textures, atlases (their sprites'
    regions and clips found again by name), prefabs, the current level
    and shaders. The roadmap's Do line names `PrefabLibrary::remove`, in
    nadir-scene, for the prefabs.
  - A `Sprite` keeps no atlas or sprite name (ADR-0038): a prefab's sprite
    of an atlas frame, and a tall tile's, copy their regions at spawn.
    `Sprite`'s fields are public and it is not `#[non_exhaustive]`, so a
    field more breaks 0.2; `Config` is the same.
  - `load_level` unloads `Scope::Level`, which ends the handles in it, and
    makes the tile layers' handles anew, and the clips' when only the
    level held its atlas. `Clips` knows an atlas by its pages' textures.
  - The `PrefabLibrary` keeps every prefab a level read, and a later load
    uses the kept one without reading it again (ADR-0038), while the
    level's next load unloads its file, which the watcher then stops
    watching.
  - `drain_swapped` gives each swapped handle once. The asset watcher's
    first look is 250 ms after it starts, and a path loaded before it
    started is watched from that look (M5.15). Render's shader folder,
    `SHADER_DIR`, is outside `Config::assets`, so outside the asset
    server's source.
  - Captures and recordings must not reload: a reload changes the world.
    M4.6 left open whether an animator that finished a clip that plays
    once holds the new last frame of a clip replaced under its handle.
- **Decision:**
  - **The reload is `dev`'s** (`#[cfg(feature = "dev")]`), so builds
    without `dev` compile none of it, nor render's `SHADER_DIR` path of the
    machine that built them. What every build compiles changes nothing
    there: `PrefabLibrary::remove`, the finished animator's rule below,
    and a level's hold taken only of an atlas with clips, which is all
    `Clips` holds. No public API is added but `PrefabLibrary::remove`, and
    no `Config` field.
    `App::new` starts the asset watcher, so that the files the game's
    setup reads are watched from before they are read. `App::run`'s loop,
    where there is a device, starts the hot reload and a thread,
    `nadir-shader-watch`, which looks at the times of change of each
    program's two files every 250 ms and marks the programs that changed
    in an atomic mask. `App::offscreen` and `App::update` never reload.
  - **Each drawn frame, after its finish:**
    1. the atlases, prefabs and level files swapped in are drained; a
       texture needs nothing, so its swaps are left for the game;
    2. an atlas's clips are replaced in place by name, under their
       handles (`Clips::reload_atlas`, the crate's own), in the atlas of
       its pages, or of one of them when it gains or loses a page: a clip
       new to it is added, one it no longer has stays as it was, with a
       warning, so that its handle stays good. A page not loaded yet is
       loaded in `Scope::Global`, since the game and a level may share the
       atlas;
    3. a prefab's new file replaces it in the `PrefabLibrary` under its
       name (`insert`), and `load` then loads and checks the bases it now
       extends; a file that names another prefab now is refused, and one
       the library has not read, as a prefab a level could not load
       before it was cooked, is left for the level to read;
    4. once an atlas, a prefab or the current level's file was swapped,
       and no load or reload is pending, so that the files of one cook
       seen in one look land together, the current level is made again
       (`reload_level`, the crate's own);
    5. the programs whose files changed are rebuilt from them
       (`Renderer::reload_program`, with no Metal source until M10);
    6. the paths the watcher saw change are handed to the asset server
       (`reload_changed`).
  - **The level made again** keeps what a game may hold of it: it unloads
    no scope, so its assets keep their handles; its tile layers keep
    theirs in `TileLayers`, in their order, a layer more added and one
    fewer removed; its atlases are held again before the last hold goes,
    so their clips keep theirs. Its entities are spawned anew from its
    files, which finds their sprites' regions again by name: they get new
    ids, and what happened to them since the load is undone. A level that
    cannot be made again stays as it was.
  - **A level's prefabs whose files were unloaded are read again:** under
    `dev`, before a level's prefabs are read, by a load or a reload, each
    of its entities' prefabs, and each base, whose file the asset server
    no longer holds, as when the last load of a level unloaded
    `Scope::Level`, is removed from the library (`PrefabLibrary::remove`,
    new in nadir-scene), so that the level reads it from its file, and the
    watcher watches that file, again. Without `dev` the library keeps them,
    as ADR-0038 has it.
  - **A finished animator holds the new last frame** of a clip that plays
    once and was replaced, and does not end again (`Animator::advance`).
  - **Logging:** each step is logged with its time, and once every reload
    the watcher handed over is made, how long that took.
- **Consequences:**
  - Good: the handles a game holds stay good through a reload; a frame
    with nothing changed allocates nothing (the facade's count); the files
    of a cook seen in one look make the level once; release builds hold
    none of it.
  - Bad: a level made again spawns its entities anew, so their ids and
    state are lost; what a game copied out of an asset itself (the
    sandbox's `Sprites`, for its stress scenes) and the entities it
    spawned of prefabs itself do not change; the facade drains the
    atlases', prefabs' and levels' swaps, so a game cannot see them; a page
    an atlas gains is loaded in `Scope::Global`, and stays until the game
    ends, even for an atlas only a level uses; a cook whose files straddle
    a look of the watcher makes the level twice, the first time maybe
    refused, and logged, with half the cook's files; a shader edited
    before `App::run`'s loop starts is seen at its next save, the renderer
    having been built from the sources compiled in;
    `dev` runs one more thread; on Windows and macOS nothing reloads until
    M2.6 and M2.7, as loads finish only in drawn frames.
- **Alternatives considered:**
  - A reloaded prefab removed with `PrefabLibrary::remove`, as the
    roadmap's Do line has it, and the level made again reading it anew:
    the library would lack the prefab until something read it again, so
    the game's own spawns of it would fail; `insert` and `load` keep it
    whole and check it. `remove` serves the prefabs whose files were
    unloaded instead.
  - A page an atlas gains loaded in the level's scope when its other
    pages are the level's: a game that shares the atlas would hold clips
    of a page the level frees.
  - A component, or a `Sprite` field, naming each sprite's atlas frame, to
    find regions again without making the level again: a field breaks
    0.2, and a component costs every sprite storage that only `dev` uses.
  - The level made again at each swap: a cook writes an atlas's pages,
    then its file, then the level, and the level would be made two or
    three times.
  - The asset watcher started by `App::run`: an edit in the first 250 ms
    would be missed, the setup's files then watched from its first look.
  - The shaders through the asset server: their folder is outside its
    source, and a second server starts workers of its own.
  - The shader files polled on the main thread: system calls in the
    frame, and a path converted, and so allocated, on Windows.
  - A public event of what reloaded: no task needs it yet.
  - Reloading in `App::offscreen` too: recordings would differ from run
    to run.
- **Revisit when:** a game needs to learn of a reload, to look up again
  what it copied (the sandbox's stress scenes, a UI); a level's entities
  must keep their state through a reload; the Metal sources need
  reloading (M10.3); a page gained by an atlas only a level uses must be
  freed with the level; or the level made twice by one cook gets in a
  game's way.

## ADR-0044 — The crates go to 0.3.0

- **Status:** Accepted; its version, 0.3.0, is superseded by ADR-0066 (0.4.0)
- **Date:** 2026-11-07
- **Context:**
  - Release v0.2.0 (`c3e45ba`) is out: its tag is on `origin`, and on
    2026-11-02 the release workflow published the crates on crates.io and
    the GitHub release (ADR-0040). crates.io takes a version only once, and
    the tag ruleset keeps a pushed tag from being moved or deleted
    (ADR-0036).
  - Ten commits have landed on `main` since, among them the facade's
    level loading (M5.10), the pack (M5.11, M5.12, M5.13), `cook --watch`
    (M5.14) and hot reload (M5.15, M5.16, M5.17).
  - `make release` refuses a `VERSION` other than `v` and HEAD's
    `[workspace.package]` version, and one `origin` already has; the
    workflow's gate refuses a tag other than that version. With the
    workspace at 0.2.0, no tag gets through either.
  - The user asked on 2026-11-07 for every crate at 0.3.0.
- **Decision:**
  - **Every crate goes to 0.3.0**, `[workspace.package]`'s version and each
    of `[workspace.dependencies]`, with `Cargo.lock`, as `cargo xtask
    crates` checks. The next release is `make release VERSION=v0.3.0`.
  - The crates' READMEs, the repository's README, `AGENTS.md`'s status,
    the facade's crate docs, `docs/05-release.md` and the `Makefile`'s
    examples name 0.3 (`nadir_engine = "0.3"`, `v0.3.0`), and the cook's
    cache examples name nadir-cook 0.3.0. The roadmap's notes, the earlier
    ADRs and the diagrams' "as of commit" lines keep 0.2, as history.
  - This supersedes only ADR-0040's version.
- **Consequences:**
  - Good: `v0.3.0` is a tag neither `origin` nor crates.io has, so
    `make release` and the gate take it once CI passes on its commit; and
    code that asks for `0.2` takes none of what changed since 0.2.0 until
    it asks for `0.3`.
  - Bad: a game on 0.2 edits its `Cargo.toml` to move, even where nothing
    it uses changed; crates with no change since 0.2.0 go to 0.3.0 too, as
    the workspace keeps one version (ADR-0036); and the 0.2 line ends at
    0.2.0.
- **Alternatives considered:**
  - 0.2.1: Cargo takes it as compatible with 0.2 and gives it to code that
    asks for `0.2` at its next `cargo update`, which is right only if
    nothing since 0.2.0 breaks such code; the user asked for 0.3.0.
  - Leaving the version at 0.2.0: `make release` and the gate refuse every
    tag until it changes.
  - Only the crates that changed at 0.3.0: the workspace's one version
    (ADR-0036) and `cargo xtask crates` require all of them to agree.
- **Revisit when:**
  - the crates reach 1.0, when a break needs a major version;
  - or the crates stop sharing one version.

## ADR-0045 — M6.1: QOA held to its specification; a frame decoded at a time into the caller's buffer; the encoder goes on from the 16 bits a frame holds

- **Status:** Proposed
- **Date:** 2026-11-07
- **Context:**
  - M6.1 asks for QOA's encoder and decoder "per the spec", with a fuzz
    target, the round trip's signal-to-noise ratio measured and asserted,
    and a decoder that never panics. The reference, `qoa.h` (MIT, Dominic
    Szablewski), describes the format in its comments; qoaformat.org
    publishes it.
  - The reference's decoder reads more than the format allows: a frame
    larger than its slices; a last slice's unused residuals, which the
    format says must be 0, as anything. At a frame it cannot read, a short
    frame before the last, or one whose channels or sample rate differ from
    the first's, it stops and gives the samples before it, as it does for a
    file cut short. It refuses a file of 0 samples (a stream) and more than
    8 channels (`QOA_MAX_CHANNELS`), though its comments speak of up to
    31.
  - The audio design keeps a track's QOA in memory and decodes it on the
    audio thread, a frame at a time, allocating nothing (M6.2). Each frame
    carries its predictors' state, so frames decode alone.
  - The reference's encoder keeps its LMS weights in a C `int` from frame
    to frame, but a frame holds 16 bits of each. Where they outgrow 16
    bits, the decoder starts the frame from other weights than the encoder
    measured with. Its penalty for large weights keeps them small for most
    signals, but not all: a pattern of period 4 at full scale carries
    weights of 57,865 into its second frame.
- **Decision:**
  - **The decoder holds a file to the format.** Besides what the reference
    refuses, it refuses, where the reference stops or reads on: a frame
    whose channels or sample rate differ from the first's; a frame whose
    samples, size or place is not the one the file's sample count gives it;
    a file shorter or longer than its frames; and a last slice whose unused
    residuals are not 0. The header's
    sample count gives the file's length, which is checked before anything
    is allocated.
  - **The API:** `qoa::header` reads and checks the header and the file's
    length; `qoa::decode_frame(bytes, &header, offset, &mut out)` decodes
    the frame at an offset into the caller's buffer, allocating nothing,
    and says how many samples it wrote and where the next frame is; it
    takes only the offsets where the file's frames start, so it checks
    each frame against its place; `qoa::decode` is `header` and a
    `decode_frame` for each frame; `qoa::encode(&Header, &[i16])` writes a
    file. `Header` (channels, sample rate, samples a channel), `Sound`,
    `Frame`, `FRAME_LEN`, `MAX_CHANNELS` and `MAX_SAMPLE_RATE` are public;
    `CodecError::Qoa` and `CodecError::QoaEncode` carry their errors.
  - **1 to 8 channels** on both sides, as the reference's encoder and
    decoder take; sample rates of 1 to 16,777,215 Hz.
  - **The encoder** is the reference's search, in the reference's 32-bit
    arithmetic, which wraps where C's `int` does on the machines it runs
    on. At each frame's start it goes on from the 16 bits of each weight
    the frame holds, as the decoder will, where the reference goes on from
    its own.
  - The tables are computed from the specification's formulas at compile
    time, but for the 16 scale factors, and a test checks all of them
    against the formulas in floating point.
  - The vectors are made by a port of the reference's encoder in Python,
    which shares no code with the crate: the Rust decoder must give the
    samples it reconstructed, and the Rust encoder its bytes. Each of seven
    signals keeps the SNR measured for it, to the dB.
- **Consequences:**
  - Good: a damaged or cut file is an error, not a shorter or noisier
    sound. A music voice keeps an offset into its `Arc<[u8]>` and needs no
    decoder state, and can seek to any frame by arithmetic. What the
    encoder measured is what decodes.
  - Bad: a file another encoder wrote with nonzero unused residuals, or
    frames larger than their slices, is refused, though the reference plays
    it; the game's QOA comes only from the cook (M6.8), so this matters only
    for files from elsewhere. Streams of unknown length are not read. The
    bytes were compared with a port written from `qoa.h`'s description,
    not with `qoa.h` itself, which was read but not compiled.
- **Alternatives considered:**
  - Decoding as leniently as the reference: a file cut short would play as
    a shorter sound, and the length check before allocating would go.
  - A streaming decoder that holds the file: it would borrow the bytes, or
    own an `Arc`, for state each frame already carries.
  - The reference's carry-over exactly: the same bytes where its weights
    outgrow 16 bits, but a file that decodes to other samples than it
    measured. Loud, regular signals reach the case (the vector
    `wide_weights`).
  - 255 channels, as the frame header's byte allows, or 31, as `qoa.h`'s
    comments say: neither the reference's encoder nor its decoder takes
    more than 8.
- **Revisit when:**
  - a game must read QOA that another encoder wrote, and a file the
    reference plays is refused;
  - `qoa.h` changes its format, its limits or its encoder's search;
  - or the mixer (M6.2) needs state that `decode_frame` does not give.

## ADR-0046 — M6.2: the mixer takes its sounds as `Arc`s until M6.8's assets; queues that never grow; a stolen voice fades out beside the new one; a track still sounding is brought back; gains move over 16 ms

- **Status:** Proposed; its `Arc`s in `play`, `play_at` and `play_music` give way to handles in M6.7 (ADR-0048), as ADR-0050 says, and the same track is the same file's bytes there, no longer the same `Arc`
- **Date:** 2026-11-08
- **Context:**
  - M6.2 asks for the mixer, offline: voices, buses, constant-power pan,
    positional attenuation, fades, the resampler, stealing, the limiter,
    music streamed from in-memory QOA, and the command and return queues,
    with every offline test of `docs/subsystems/audio.md` and no
    allocation in `render`.
  - The spec's API plays a `Handle<Sound>` and a `Handle<Music>`, but the
    assets that make them are M6.8's, with the cook's WAV to PCM16 and
    QOA, and the facade's components.
  - The spec's command queue is a `Mutex<VecDeque>` with capacity
    reserved, which the audio thread only `try_lock`s; the audio thread
    never frees, so what it is done with goes back to the main thread. It
    sizes the scratch buffers for the largest callback the device reports,
    ×2; smooths positions per callback; steals with a 5 ms fade; ramps
    every start and stop over 2 ms at least; and pans by `cos θ, sin θ`.
  - Three critics of the design, before it was built, found: a queue
    the main thread may grow grows without bound while nothing renders (no
    device, an unplugged one, offscreen runs), then floods the first
    callback; a return queue swapped for a new `Vec` either stops taking
    returns (capacity 0) or allocates every frame; volumes, positions and
    samples with no bounds carry NaN and infinities to the device, past
    what an `f32` limiter bounds; smoothing over one callback is a step on
    a callback of 64 frames; a crossfade back to a track still fading out
    restarted it; `√2 · (cos θ, sin θ)` lifts a stereo sound's near side
    by 3 dB, into the limiter.
- **Decision:**
  - **The API:** `nadir_audio::new(AudioConfig) -> (Audio, Mixer)`.
    `Audio`, for the main thread, has the spec's calls, taking
    `&Arc<SoundData>` and `&Arc<MusicData>` where the spec takes handles,
    and `stop_music`; `update`, once a frame, drops what the mixer
    returned and logs underruns, dropped commands and music that would not
    decode, once a second at most; `stats` gives the voices sounding,
    underruns, the last callback's time, the device's rate and the dropped
    commands. `Mixer::render(out, channels, rate)` and
    `Mixer::count_underrun` are the audio thread's. M6.8 adds the handles.
  - **The command queue never grows:** past `AudioConfig::commands`
    (1,024) a command is dropped on the main thread and counted; changes to
    a voice and the listener's moves are dropped once it is half full, to
    keep room for plays and stops. With the mixer dropped, nothing is
    queued.
  - **The audio thread neither allocates, frees, blocks nor logs.** It
    `try_lock`s both queues, a poisoned lock taken as it is, and leaves
    them for its next callback if it cannot. It locks the command queue
    only to take each command, so the main thread never waits for one to
    be carried out, and takes at most a queue's worth a callback. A
    command still queued when the mixer is dropped is dropped by the next
    `update`. What it is done with waits in
    a `Vec` of fixed capacity, `2 · (voices + 2) + commands`, the sounds
    the slots can hold and a full queue's worth turned away: a command
    that brings a sound waits, with those after it, while the sounds held
    and waiting would pass it. `update` swaps the return queue with a
    spare of the same capacity and drops outside the lock.
  - **Voices and stealing:** 48 slots. A new voice steals a voice
    fading out already, whatever its priority, or else the one of the
    lowest priority no higher than its own, the oldest of those; for a
    sound at its `max_instances` (0 counts as 1), only among that sound's
    voices. If there is none, it does not play. The stolen voice fades out
    over 5 ms in its slot while the new one plays from its start, so for
    5 ms a slot sounds two, and is not stolen from.
  - **Gains and fades:** a voice's gains move to a change of volume, pan
    or position over 16 ms, whatever the callback, not over one callback.
    Every start, stop and change of a bus's volume ramps linearly over
    2 ms at least, its length in samples rounded up; a stop of a voice
    already fading out keeps the sooner end. A sound that ends on its own plays to its last sample, as
    authored, with no fade: a ramp there would silence a sound shorter
    than two ramps, and the cook (M6.8) can end sounds at 0.
  - **Pan:** a mono sound by the constant-power law of the spec; a stereo
    sound by a balance law, `√2 · (cos θ, sin θ)` capped at 1, which keeps
    the center and the near side at unity. Music is not panned.
  - **Music:** two slots, each with a buffer of a QOA frame and a sample
    carried from the frame before, decoded on the audio thread; tracks
    loop. A track sounding in either slot, fading or not, fades back in
    from where it is when played again; a new track takes a free slot, or
    the quieter one after a 2 ms fade. `stop_music` fades every track out
    within its fade. `MusicData::new` decodes every frame once, so a
    track cannot fail as it plays.
  - **Bounds:** samples within −1 … 1, rates of 1 to 384,000 Hz, at most
    2³¹ frames, so that a 32.32 position a step past the end fits;
    volumes clamped to 0 … 16, pitch to 1/16 … 16; a position that is not
    finite is silent, and a listener that is not finite ignored; the
    limiter is the signal to −1 dBFS and `u / (1 + u)` above, capped below
    1, and gives 0 for NaN.
  - **Mixing in parts of 512 frames,** whatever the callback, in place
    of scratch sized from the device's largest callback: a callback of
    any size allocates nothing.
- **Consequences:**
  - Good: the queues' memory is fixed at `new`; a device that stops for
    minutes costs neither memory nor a flood at its return. A moving
    sound's gains change smoothly from one frame's position to the next on
    any device. The device never gets NaN, an infinity or full scale.
    Crossing back and forth over an area's border does not restart its
    music.
  - Bad: the API changes again in M6.8, from `Arc`s to handles (the crate
    is not published, ADR-0036). A burst of more commands than the queue
    holds between two callbacks loses the rest, counted and logged. For
    5 ms after a steal, a slot sounds two voices, so a callback can mix up
    to twice `voices`. A fade's length is counted in samples at the rate
    when it starts, so a change of rate mid-fade stretches or shortens it.
    A sound whose data ends on a nonzero sample clicks at its end.
- **Alternatives considered:**
  - Handles in M6.2, as the spec writes: `nadir-assets`' `Sound` and
    `Music` types and their loaders are M6.8's.
  - A queue the main thread grows: unbounded while nothing renders.
  - A lock-free SPSC ring: the spec keeps it for when profiling shows the
    mutex contended, and it would need `unsafe` in `nadir-platform`.
  - Stealing into a slot only once the stolen voice is silent: 5 ms of
    delay, and a voice's slot held by one that never sounded.
  - Smoothing over one callback, as the spec says: a step on short
    callbacks, a 170 ms glide on an 8,192-frame one.
  - Constant power for stereo too: +3 dB on the near side.
  - A 2 ms fade at every natural end: a 1 ms sound would never be heard.
- **Revisit when:**
  - M6.8 makes the sound and music assets (then the API takes handles);
  - profiling shows the command mutex contended (then the SPSC ring);
  - a game drops commands in normal play (`AudioStats::dropped`);
  - or the soak (M6.9) shows a callback near its budget.

## ADR-0047 — M6.3: audio output is `open_audio`, a free function, which waits on ALSA 2 s at most; a device lost or absent is played on in time and tried every second

- **Status:** Proposed; its move of M6.3's acceptance to M6.8, and of
  M6.4's and M6.5's verification to the example, accepted by the user on
  2026-11-08; `PlatformError`'s break lands in 0.4.0, not 0.3.0, as M6.3
  came after the `v0.3.0` tag (ADR-0066)
- **Date:** 2026-11-08
- **Context:**
  - `docs/subsystems/sys-and-platform.md` had `Platform::open_audio(&mut
    self, AudioConfig, Box<dyn AudioRender>)`, with only
    `render(out, channels, sample_rate)`, and `docs/03-platforms.md` a
    blocking `snd_pcm_open` (mode 0) and a loop of blocking
    `snd_pcm_writei`, with `snd_pcm_recover` on `-EPIPE` and `-ESTRPIPE`.
    M6.2's note asks for the underruns to reach the callback, since only
    the closure that owns nadir-audio's `Mixer` can call
    `Mixer::count_underrun` (ADR-0046).
  - alsa-lib 1.2.11's source, which the design critique read:
    - A blocking `snd_pcm_open` of a device that another program holds
      waits until it is free (`pcm.c`, `snd_pcm_open`'s mode).
    - A blocking `snd_pcm_writei` on a plugin, which `default` always is
      (PipeWire's, PulseAudio's, or `plug` over `dmix`), polls again after
      each timeout, for ever, when the sound server stops taking samples
      (`snd_pcm_write_areas`, `pcm.c:7691-7702`, and
      `snd_pcm_wait_nocheck`, `pcm.c:2928-3022`). A stop flag is then never
      read, and a drop that joins hangs the game's exit.
    - `snd_pcm_set_params` fails unless the device takes exactly the rate
      and channels asked for; `snd_pcm_recover` handles `-EINTR`, `-EPIPE`
      and `-ESTRPIPE`, and waits, a second at a time, for a suspended
      system to resume.
    - alsa-lib prints its own errors to stderr; `snd_lib_error_set_local`
      sets a handler for one thread, with a `va_list` that both Linux
      targets pass as a pointer, but is not in every libasound.
    - `SND_PCM_NONBLOCK` keeps the kernel's device and the writes from
      waiting, but not a plugin's own open: PipeWire's plugin waits for
      its server's answer with no time limit (`pw_thread_loop_wait`, the
      review found), and a file device on a FIFO with no reader waits too.
    - ALSA's `null` device, the usual way to silence ALSA, takes samples as
      fast as they come and never returns `-EAGAIN`: a loop paced only by
      the device renders thousands of times faster than real time.
  - Under PipeWire, unplugging a device moves the stream to another one,
    and ALSA reports nothing.
  - `nadir_audio::AudioConfig` already exists (ADR-0046), and the facade
    will name both. `PlatformError` is not `#[non_exhaustive]`; v0.3.0,
    the next release (ADR-0044), is not out yet.
  - M6.3's Accept, "sandbox audio plays", and its Verify, `cargo dev`,
    need the facade to open audio with the mixer, which is M6.8's Do, and
    M6.8 depends on M6.3. nadir-audio is not published (ADR-0036), so the
    published facade cannot depend on it before M6.8 makes it publishable.
- **Decision:**
  - **The API** (`nadir-platform`, every system):
    - `open_audio(&AudioOutputConfig, Box<dyn AudioRender>) ->
      Result<AudioStream, PlatformError>`, a free function: no backend
      needs the window, and a tool or a test opens audio without one, as
      `create_headless_gl` does GL.
    - `AudioOutputConfig { sample_rate, channels, latency_ms }`: 8,000 to
      384,000 (48,000), 1 to 8 (2), 5 to 500 ms (30), checked before any
      backend sees it, on every system (`InvalidAudioConfig`).
    - `AudioRender::render(out, channels, sample_rate)` fills a buffer of
      any length, which can change from call to call;
      `AudioRender::underrun()` hears of each underrun the system reports,
      before the next render. A render that panics ends the stream.
    - `open_audio` waits for the device to open 2 s at most, then starts
      the stream without it, as for a device that is not there.
    - `AudioStream` is `Send` and `Sync` (asserted at compile time), and
      has `latency() -> Option<Duration>`, the device's buffer, `None`
      while there is no device, and once the thread has ended, however.
      Its drop stops the thread and waits for it, and for the render's own
      drop, up to 2 s, then leaves it to end with the process.
    - `PlatformError` becomes `#[non_exhaustive]`, with
      `InvalidAudioConfig { field, expected }` and `AudioCallFailed {
      call, error }`: a break for a `match` on it with no `_` arm, which
      lands in 0.3.0. Windows and macOS return `Unsupported` until M6.4
      and M6.5.
  - **The Linux backend** (`crates/platform/src/linux/alsa.rs`): the audio
    thread opens the device with `SND_PCM_NONBLOCK`, and no ALSA call
    waits. It renders a period, writes what fits, and on `-EAGAIN` waits
    with `snd_pcm_wait` 20 ms at a time, reading the stop flag after each.
    `-EPIPE` is an underrun, then `snd_pcm_recover`, as are `-ESTRPIPE`
    and `-EINTR`. The device is lost on any error that `snd_pcm_recover`
    does not handle, on four errors in a row, or when it takes no frames
    for 2 s: the thread closes it, warns once, with ALSA's reason, and
    renders on in time with no device while it tries to open it again
    every second, with alsa-lib's messages silenced on that thread where
    `snd_lib_error_set_local` exists (and around `snd_pcm_recover`, which
    prints a failure to prepare whatever its `silent`); it logs once more
    when the device opens, and once when a try opens it but it refuses
    the format, until that changes. A device that does not open at the
    start, or not within the 2 s, is treated the same way; only a device
    that opens and refuses the format within them fails `open_audio`. A
    device that never makes the thread wait is held to the clock: the
    thread sleeps while it is more than a buffer ahead.
    `NADIR_ALSA_DEVICE`, set and not empty, names the ALSA device in place
    of `default`.
  - **One contract for M6.4 and M6.5** (`docs/03-platforms.md`): a render
    of any length, underruns as each system reports them, rendering in
    time with no device and a try every second, a panic ending the
    stream, an open that waits at most 2 s, a `Send` and `Sync` stream
    whose drop waits at most 2 s.
  - **M6.3's acceptance** (the user's decision, 2026-11-08): the
    platform's example, `cargo run -p nadir-platform --example audio`, is
    M6.3's check, by ear, with `NADIR_ALSA_DEVICE` naming a USB device for
    the unplug; "sandbox audio plays" and `cargo dev` moved to M6.8, whose
    Accept already asks for the sandbox's footsteps and music. The Accept
    of M6.4 and M6.5, "as M6.3", now means the example too, and their
    Verify is the example on Windows and on macOS, with a USB device
    unplugged and plugged in again, in place of `cargo dev`, which plays
    sound only once M6.8 has landed.
- **Consequences:**
  - Good: neither the start nor the exit of a game waits on ALSA more
    than 2 s; a device unplugged, busy, slow or not there yet is played on
    and found again, and the mixer's time goes on meanwhile, on a device
    with no clock too; one contract for the three systems; the tests run
    through libasound's `null` and `file` devices in CI, which installs
    `libasound2t64` on its Linux runner.
  - Bad: a device that has stopped is noticed after 2 s, while the mixer's
    time stands still; a stalled device wakes the thread every 20 ms; a
    suspend that never ends, or a plugin's open that hangs, leaves the
    thread running after its drop;
    the first open's failure still prints alsa-lib's lines, as do retries
    on a libasound without `snd_lib_error_set_local`; under PipeWire, the
    recovery runs only on a device opened past the server
    (`NADIR_ALSA_DEVICE`) or when the server itself stops; the thread
    asks for no real-time priority, as PipeWire's and PulseAudio's own
    threads have it and the 30 ms buffer covers ours.
- **Alternatives considered:**
  - `Platform::open_audio(&mut self, ...)`, as the spec had it: nothing
    about audio needs the window, and a soak tool or a test would need
    one.
  - Blocking writes, with a watchdog thread to unblock them: nothing
    unblocks a `snd_pcm_writei` that polls for ever but closing the PCM
    under it, from another thread.
  - Failing `open_audio` when the device does not open: the render, with
    the mixer, is gone with the thread, and the game has no sound for the
    session even once the device is plugged in.
  - Giving the render back in the error: every caller would have to
    retry, and each backend the same way.
  - The format's numbers as accessors (rate, channels, period, buffer):
    the rate and channels only echo the config, and the period and buffer
    go stale when the device opens again with others.
  - `AudioConfig` as the name: two types of that name in the facade.
  - `snd_lib_error_set_handler`: its handler is variadic, which stable
    Rust cannot define, and process-wide.
  - Falling back to `S16_LE` when `FLOAT_LE` is refused: `default`'s
    `plug` converts already, and a device that opens and refuses the
    format is an error the player can fix by choosing another.
- **Revisit when:**
  - a native PipeWire backend lands (the roadmap's backlog);
  - a game needs to choose its output device in its settings;
  - the soak (M6.9) shows underruns that the thread's scheduling causes
    (then real-time priority);
  - or M6.4 or M6.5 finds the contract cannot be kept.

## ADR-0048 — M6.8 split into three tasks: the cook's sounds (M6.6), the audio assets and handles (M6.7), the game's sound (M6.8); bus volumes in `Config` until the settings file

- **Status:** Accepted: the user chose the split on 2026-11-08; its
  revisit taken in M6.8, whose fourth package is nadir-cook's workspace
  test, test only, as the user chose on 2026-11-08 (ADR-0051)
- **Date:** 2026-11-08
- **Context:**
  - Roadmap task M6.8 asks for the cook's WAV to PCM16 or QOA, the
    `Sound` and `Music` assets, the `AudioEmitter` and `AudioListener`
    components, music crossfades and bus volumes from settings. A scoping
    pass found that it changes nadir-codec (`.kpcm`, which does not exist
    yet, and its fuzz target, which xtask registers), nadir-cook,
    nadir-audio (the assets, the handles in its API, and what crates.io
    needs of it), the facade, the sandbox (which has no sound yet) and
    xtask (the `.deb`'s `libasound2`): more than the three packages
    `CLAUDE.md` allows a task.
  - "Bus volumes from settings" needs the settings file, which is M9.3,
    two milestones later.
  - nadir-audio is off crates.io "until the facade uses it, from M6.8"
    (ADR-0036), and the published facade cannot depend on a crate that is
    not published (`cargo xtask crates`).
  - ADR-0038, ADR-0041 and ADR-0042 split M5.10, M5.13 and M5.17 the same
    way.
- **Decision:** run in this order, each at most three packages:
  1. **M6.6** (nadir-codec, nadir-cook, xtask): the `.kpcm` format and its
     reader and writer, with a fuzz target; the cook's WAV job, PCM16 or
     QOA by a `<stem>.sound.jsonc` sidecar; the cache and the pack.
  2. **M6.7** (nadir-audio): `Sound` and `Music` as nadir-assets assets,
     converted to the device's rate; `Audio::play`, `play_at` and
     `play_music` taking handles, as ADR-0046 foresaw; nadir-audio ready
     for crates.io, published from the next release, before the facade
     uses it, so that M6.8 stays within three packages.
  3. **M6.8** (the facade, the sandbox, xtask): the game opens audio and
     plays it, with the components, the music between areas, the
     sandbox's own sounds and the `.deb`'s `libasound2`. It keeps M6.8's
     number, its Accept, and a Verify of `cargo test -p nadir_engine -p
     sandbox` and `cargo dev`.
  - **Bus volumes** are a field of the facade's `Config` in M6.8; M9.3's
    settings file sets them.
  - New numbers rather than `M6.8a`, which `cargo xtask features` refuses;
    M6.6 and M6.7 go before M6.8 in the roadmap, and join the "Audio mixer"
    feature.
- **Consequences:**
  - Good: each task stays within three packages and has a check of its
    own; the cook's and the assets' parts land and are tested before the
    game uses them.
  - Bad: three tasks where there was one, and nadir-audio on crates.io a
    task before the facade uses it; the bus volumes are set in code until
    M9.3.
- **Alternatives considered:**
  - M6.8 whole: six or seven packages in one change.
  - Two tasks, the cook with the assets: four packages.
  - Publishing nadir-audio in M6.8: a fourth package there.
  - Bus volumes waiting for M9.3: the game would have no way to set them
    meanwhile.
- **Revisit when:** a task of the three finds it needs a fourth package.

## ADR-0049 — M6.6: the sound file `.kpcm`; sounds cooked below `audio/`, by folder or sidecar, resampled to 48 kHz by a deterministic windowed sinc in nadir-codec

- **Status:** Accepted: the user accepted it on 2026-11-08, with M6.6's
  Accept as it reworded it; after M6.7, the cook holds a sound, not music,
  to what the game's `Sound` holds, its samples within 256 MiB as `f32`,
  as cooked and as the `Sound` converts it, and reads it back within half
  the game's limits, as the `Sound` does, in place of PCM16 within the
  game's 256 MiB (ADR-0050)
- **Date:** 2026-11-08
- **Context:**
  - M6.6 (ADR-0048) asks for `.kpcm`, PCM16 sounds, with a reader, a writer
    and a fuzz target, and the cook's WAV job, "PCM16 or QOA by a sidecar,
    with the resample policy the spec names". The spec's row: "Resample
    policy from the sidecar; long or music → QOA, short SFX → PCM16". No
    layout of `.kpcm` existed. A level file names sounds by their cooked
    paths, `"music": "audio/field.qoa"`.
  - nadir-audio takes 1 or 2 channels at 1 to 384,000 Hz, for sounds and
    music alike (`SoundData`, `MusicData`); the game's assets read within
    `Limits::default()`, 256 MiB, as the pack's writer does.
  - The mixer streams music, compressed, and resamples it as it plays by
    linear interpolation: at 44.1 to 48 kHz, the design critique measured
    −6.3 dB at 20 kHz and aliases up to −15 dB. Sounds, M6.7 converts at
    load. A resampler in the cook alone would be out of M6.7's reach:
    nadir-audio may depend on nadir-codec, not on the cook.
  - The cook's output must be the same bytes on every system, and a
    system's `sin`, `exp` and `powi` may differ in their last bit.
  - Resampling a loop with zeros past its ends, and a rounded length,
    breaks its seam: −33 dB at each pass, measured.
  - `CookError` is not `#[non_exhaustive]`; `Counts` is (ADR-0038).
- **Decision:**
  - **`.kpcm`, version 1:** a 16-byte header, `KPCM`, version `u16`,
    channels `u8` (1 or 2), a reserved `u8` (0), the rate `u32` (1 to
    384,000), the frames `u32` (1 or more); then the samples, `i16`,
    interleaved; little-endian, exactly that long. Canonical and lossless;
    no loop points (a sound loops whole, per play); a loop point would be
    version 2 and a change of `kpcm::Header`. `kpcm::decode` checks the
    magic first, then the header, the version, each field, the limit, the
    length; `kpcm::encode` refuses what a file cannot hold. Vectors written
    apart, a fuzz target that asserts the file encodes back to its bytes.
  - **Sounds are the WAVs below `audio/`**, each a job `audio/<path>`, its
    output at its path: `.kpcm`, or `.qoa`. A WAV or a sound's sidecar
    elsewhere is listed, not read; a sound's sidecar with no WAV is
    `CookError::Config` (no new variant). The cook owns `OUT/audio/`.
  - **The sidecar** `<stem>.sound.jsonc`: `format` (`"pcm16"` or `"qoa"`),
    `rate` (8,000 to 384,000), `loop` (true or false), strict. **Defaults
    by folder, never by length:** below `audio/music/`, QOA and looped;
    elsewhere PCM16, not looped; the rate 48,000, the engine's output's.
    A sound of 10 s or more kept as PCM16 by default gets a warning.
  - **The resampler is nadir-codec's `pcm`**, for the cook and M6.7: a
    windowed sinc (32 zero crossings, Kaiser β = 9, −6 dB at 0.91 of the
    lower Nyquist frequency, tabulated), weights normalized, a looped sound
    resampled as periodic with its length exact, 0 past a one-shot's ends;
    rates of 1 to 384,000 Hz falling by 48 times at most, which bounds
    its reach; `f64` with `+ − × ÷ sqrt floor` only, `sin(πx)` a
    polynomial of its own and I₀ a running product, so the same bits on
    every system, which pinned hashes of its output and of its kernel's
    `f64` bits check on CI's three systems. `pcm::to_i16` rounds half away
    from 0 and clamps.
  - **Bounds:** a WAV read within 512 MiB as `f32`, which its reader
    checks before it allocates; then, before the resample or the encoder
    allocates, no samples refused, a rate above 384,000 Hz refused
    whatever the sidecar, the resampled output within `u32::MAX` frames
    and 512 MiB, and PCM16 within the game's 256 MiB. Each written file is
    read back with the game's reader and limits (QOA a frame at a time).
  - **The end:** the cook does not change a sound's last samples (a fade
    would break a loop's seam, and ADR-0046 left the end to the data); it
    warns of a one-shot whose last frame is above −48 dBFS, and of samples
    clipped past full scale.
  - **`Counts::Sound { encoding, frames, sample_rate }`** of the output,
    with `SoundEncoding { Pcm16, Qoa }`, `#[non_exhaustive]`.
- **Consequences:**
  - Good: an output's name follows only its path and sidecar, so code and
    levels can name it; music reaches the mixer at the device's usual rate,
    resampled once, well; a loop keeps its seam; the cook is the same bytes
    everywhere; M6.7 can convert sounds with the same code.
  - Bad: every WAV not at 48 kHz is resampled by default, a few tenths of a
    second for ten seconds of sound; a sound longer than 23 minutes is
    refused; a job of a large sound holds up to about 1.5 GiB; a one-shot
    that starts or ends loud and is resampled has its edges against zeros;
    nadir-codec holds a resampler, which is not a file format.
  - M6.6's Accept, which ADR-0048's split wrote as "each WAV of
    `assets/`", says a source's `audio/`, as only those WAVs are sounds.
- **Alternatives considered:**
  - The format by length (10 s or more, QOA): the output's extension, and
    so its asset path, would change when a sound crossed 10 s, and every
    reference would go missing at run time with no error from the cook.
  - Keeping the WAV's rate by default: music would play through the
    mixer's linear interpolation at every callback.
  - The resampler in nadir-cook: M6.7 could not use it.
  - A fade at every sound's end: it breaks loops, and the cook cannot tell
    which sounds loop without a sidecar.
  - A new `CookError` variant for a sound's orphan sidecar: a break, as
    `CookError` is not `#[non_exhaustive]`.
- **Revisit when:**
  - a game needs loop points, or sounds longer than 23 minutes;
  - M6.7's conversion at load needs another trade of quality for time;
  - or a system's CI gives another hash for the pinned resample.

## ADR-0050 — M6.7: `Sound` and `Music` assets in nadir-audio; `play` looks a handle up in the `AssetServer`, beside calls that take the asset; sounds load at 48 kHz; the same track is the same bytes; nadir-audio for crates.io

- **Status:** Accepted in part: on 2026-11-08 the user chose the server as
  a parameter with calls that take the asset, the fixed load rate of
  48 kHz, and nadir-assets' docs as a fourth package; the rest is Proposed
- **Date:** 2026-11-08
- **Context:**
  - M6.7 (ADR-0048) asks for `Sound` and `Music` as nadir-assets assets,
    "decoded on a worker and converted to the device's rate", for
    `Audio::play`, `play_at` and `play_music` taking `Handle<Sound>` and
    `Handle<Music>`, a failed sound as silence where placeholders are on,
    and nadir-audio ready for crates.io.
  - The spec's `play(&self, sound: &Handle<Sound>, ..)` cannot be built as
    written: `Audio` holds no assets, a `Handle` owns nothing, and the
    `AssetServer` is neither `Send` nor `Sync`. `Asset::finalize` and
    `release` get no handle, so `Audio` cannot keep a table of its own
    without a change to nadir-assets.
  - `Asset::decode`, on the worker, sees only the path and the `Limits`;
    the device's rate is `AudioStats::rate`, 0 until the first callback.
    Every backend opens at `AudioOutputConfig`'s rate, 48 kHz by default,
    or converts to it (docs/03-platforms.md), and the cook writes sounds at
    48 kHz unless their sidecars give a rate (ADR-0049).
  - The mixer told tracks apart by `Arc`: a level that unloads its scope
    and loads the same track again would crossfade it into itself.
  - A design critique measured a 2.8 KB `.kpcm` at 1 Hz that converts for
    about a minute into 256 MiB, and a QOA that `qoa::decode` takes at 8
    channels or 16.7 MHz.
- **Decision:**
  - **The assets are nadir-audio's:** `Sound` (`Arc<SoundData>`), from
    `.kpcm` or `.qoa`, and `Music` (`Arc<MusicData>`), from `.qoa`, each
    implementing `nadir_assets::Asset`; nadir-audio depends on nadir-assets,
    as the matrix allows. `Sound::new` and `Music::new` make one in code.
  - **The API:** `play(&self, assets: &AssetServer, sound: Handle<Sound>,
    params)`, `play_at(.., position, ..)` and `play_music(&self, assets,
    track: Handle<Music>, crossfade_ms)`, handles by value, as the renderer
    takes the server and its handles; each looks the handle up on the main
    thread and calls `play_sound`, `play_sound_at` or `play_track`, which
    take the asset. A handle with nothing under it, loading, failed with no
    placeholder or unloaded, plays nothing, returns a `VoiceId` that names
    no voice, and is counted in `AudioStats::unplayed`; a one-off play of
    a sound still loading is lost, so M6.8 loads what it plays at once.
    Unloading a scope does not stop the voices that play its sounds.
  - **Sounds load at `LOAD_RATE`, 48 kHz:** a sound from 8,000 to 384,000
    Hz but 48,000 whose last 2 ms (36 frames at least, the resampler's
    reach) are within −48 dBFS, as the cook asks of a sound that does not
    loop, is converted on the worker by `nadir_codec::pcm`, as such a
    sound; clamped to ±1, with a warning naming the file when it clips. The
    files do not say whether a sound loops, and a seamless loop converted
    as a one-shot breaks at its seam: by −31 dBFS for a 441 Hz tone at
    −6 dBFS from 22,050 Hz cut at a zero, and up to −6 dBFS for higher
    tones, measured (a one-shot converted as a loop clicks at −3 dBFS). So
    a sound that ends louder, which may be a loop, keeps its rate, as does
    any sound at another rate, and the mixer resamples it as it plays,
    wrapping a loop's seam. A unit test ties `LOAD_RATE` to
    `AudioOutputConfig::default()`. A game that opens another rate hears
    the mixer resample its sounds, as it does music. Music keeps its rate
    and streams. Converting takes a worker about 0.4 s for 10 s of 44.1 kHz
    mono optimized, 8 to 14 times that unoptimized, and up to about a
    minute for a file at the limits; through `load_now`, the caller's
    thread.
  - **Bounds before allocation:** QOA's header first (1 or 2 channels, 1
    to 384,000 Hz); a sound's samples decoded within half the `Limits`, so
    that their `f32` copy is held to them whole; the converted samples
    held to them by the resampler; a track's file held to them before it
    is copied. At the limits, a worker holds about 640 MiB at once (the
    file, the `f32` samples, the converted ones). The cook holds a sound,
    PCM16 or QOA, not music, to the same, restating the rule, as it may
    not depend on nadir-audio: its samples within 256 MiB as `f32`, as
    cooked, and as converted where the `Sound` would convert it, read back
    within half the limits; it refused a PCM16 sound only past the whole
    256 MiB until a task of its own after M6.7.
  - **The same track is the same bytes:** `MusicData` keeps the FNV-1a
    hash of its file, made on the worker, and the mixer compares it and
    the length, not the `Arc`, so the track loaded again goes on, and a
    reloaded track that changed crossfades. A sound's `max_instances` is
    still per `Arc`: per load.
  - **Placeholders:** a failed sound is a frame of silence, mono, 48 kHz;
    a failed track, a QOA frame of silence, so that playing it fades the
    music out; one of each per failure.
  - **crates.io:** nadir-audio leaves `publish = false` for the metadata of
    the others, a description and categories of its own (`game-development`,
    `multimedia::audio`), copies of `LICENSE` and `NOTICE`, and a README in
    ADR-0039's shape, whose examples `src/lib.rs` tests; xtask's crates test
    lists it. It goes out with the next release, after the maintainer's
    raise of the version from 0.3.0, with the token's `publish-new`, as
    trusted publishing cannot make a crate.
  - **Four packages:** nadir-audio; xtask (its crates test); nadir-bench
    (the calls that change); and nadir-assets' README and crate docs,
    which list the engine's asset types, docs only, which M6.8's three
    could not take (ADR-0048's revisit).
- **Consequences:**
  - Good: games play sounds by handle, as the spec writes, with the
    server they hold already; a sound made in code still plays; the bench
    and the property test keep their sources at odd rates; most sounds
    reach the mixer at the output's rate, resampled once, well; a level
    change keeps its music going; a bad file is refused before it costs
    memory or time.
  - Bad: every play takes the server; the spec's `&Handle` changes; the
    roadmap's "the device's rate" becomes the output's configured default,
    so a game at another rate gets linear interpolation for its sounds; a
    sound cooked at another rate that ends loud keeps the mixer's linear
    interpolation; a sound takes 4 bytes a sample in memory, 66 MiB for
    three minutes of stereo, against 6.9 MB as music; a long sound at
    another rate takes seconds of a worker, up to about a minute at the
    limits, and the caller's thread through `load_now`; the cook restates
    the `Sound`'s bounds and its rule for converting, so a change to either
    is a change to the cook's `sound.rs` too.
- **Alternatives considered:**
  - A table of handles to `Arc`s in `Audio`, filled at finalize: finalize
    and release get no handle, so it needs nadir-assets to change.
  - `play(&Sound)` alone: does not take handles, as the task asks.
  - The device's rate through a new `DecodeCtx` setting: a change to the
    API of nadir-assets, on crates.io, for the rate the config gives
    anyway.
  - A process-wide rate: global state, shared by tests and by two
    `Audio`s.
  - Converting in `finalize`, on the main thread: 0.4 s for 10 s of sound,
    against a 2 ms budget.
  - Converting at a sound's first play, on a thread of `Audio`'s: a
    thread, a cache across threads, and two `Arc`s a sound.
  - Looped below `audio/music/`, as the cook's default: the sounds it
    would touch are those with a sidecar, which says what it says.
  - Every sound converted as a one-shot: a review measured seamless loops
    at 22,050 Hz clicking at their seams, by up to −11 dBFS.
  - A loud last frame as the sign of a loop, alone: a loop cut at a zero
    ends at 0, and broke at its seam by −31 dBFS.
- **Revisit when:**
  - a game opens its output at another rate than 48 kHz (then `DecodeCtx`
    gains a setting, in nadir-assets);
  - `.kpcm` gains a loop flag, in its reserved byte (then the conversion
    keeps a loop's seam);
  - crates.io's trusted publishing replaces the token (nadir-audio must
    exist there first).

## ADR-0051 — M6.8: audio opens in `App::run` alone; `nadir::sound` plays the listener, the emitters and the music areas each frame, from components not reflected; bus volumes in percent, heard squared; a level's own music waits; sounds of our own

- **Status:** Accepted in part: on 2026-11-08 the user chose nadir-cook's
  workspace test as a fourth package (ADR-0048's revisit), the percent
  volumes with the squared curve, the camera as the default listener, and
  48 kHz sources of about 1.9 MB; the rest is Proposed
- **Date:** 2026-11-08
- **Context:**
  - M6.8 (ADR-0048) asks the `App` to open audio with the mixer and call
    `Audio::update` once a frame; the `AudioEmitter` and `AudioListener`
    components and their systems; music that crossfades between areas;
    bus volumes in `Config`; the sandbox's footsteps and its areas' music,
    sounds of our own; and `libasound2` for the sandbox's `.deb`. Its
    Accept: sandbox audio plays; footsteps follow the player positionally;
    music crossfades between areas.
  - `open_audio` (ADR-0047) takes the render box whether or not it opens:
    `Unsupported` on Windows and macOS until M6.4 and M6.5, and on Linux
    `LibraryNotFound` or `MissingSymbols` without libasound. A missing
    device is no error, and dropping the stream waits 2 s at most.
  - Tests, benchmarks and `--headless` replays run `App::update` faster
    than real time; `--capture` runs `App::offscreen` in the release and
    demo page workflows, which install no libasound. A mixer that nothing
    renders fills its queue, and every command after is dropped, counted,
    and warned of once a second.
  - The queue drops a voice's changes and the listener's moves once it is
    half full, as the next frame sends them again, and anything once it is
    full (ADR-0046). The mixer tells the main thread nothing of a voice
    stolen, refused or ended, and a voice past `max_dist`, 800 px, is
    silent but holds one of its 48 slots. A play of a sound still loading
    is lost, and unloading a scope stops no voice (ADR-0050).
  - `Handle<T>` has no `Default`; `PlayParams` and `Bus` are not
    `Reflect`, as nadir-audio may not depend on nadir-scene; and each
    reflected type a game registers changes its world hash.
  - `Config` derives `Eq` and has public fields, and is not
    `#[non_exhaustive]`, so a field more breaks it, as ADR-0043 noted for
    `Sprite` and `Config`. The settings file that will set the volumes is
    M9.3's.
  - A level file has optional `music` and `ambience` paths (M5.7), but
    the cook writes neither, and drops a level's own LDtk fields with a
    warning (ADR-0038).
  - `tools/cook/tests/cook/workspace.rs` cooks the real `assets/`, and
    pinned its four jobs, the level job at index 3 and a pack of 6 files:
    the sandbox's sounds fail it, and it is nadir-cook's, a fourth package.
  - The sandbox had no sounds, and sounds not ours would need their
    licenses beside them (ADR-0037).
- **Decision:**
  - **Audio opens in `App::run` alone.** `App::new` makes the mixer of
    `AudioConfig::default()`, which is valid, inserts `Audio`, always
    there, and the resource `AudioState`, queues each bus's volume, and
    keeps the `Mixer` in a private field. `App::run` opens the default
    output, 48 kHz stereo, once the window and the device are open, with
    the mixer in a private `MixerOutput`, an `AudioRender` whose
    `underrun` is `Mixer::count_underrun`. Where it does not open, a
    warning says why and the game runs silent; with no mixer left, the log
    says so. The stream drops as soon as the loop ends, before an error is
    shown; `Error` is unchanged.
    - **Every other path is silent:** `App::update`'s first call drops a
      mixer the app still holds, so tests, benchmarks, `--headless`
      replays, `App::offscreen` and `--capture` open no device, and
      `Audio` does nothing there. `App::take_mixer`, new, hands the mixer
      before then to a test or a tool that renders it itself.
  - **`nadir::sound`**, an engine frame system, first in `Extract`: after
    the game's camera, before `nadir::extract_sprites`. In order:
    1. **The listener:** where the first entity with an `AudioListener`
       and a `Transform` is drawn, or else the camera's position,
       `RenderFrame::camera.position` (the user's choice), sent when it
       is not where the queue last took it.
    2. **The emitters:** each `AudioEmitter` with a `Transform` starts
       once its sound has loaded and it is within `max_dist` of the
       listener, and its position is sent when it moves; it stops, fading
       over 100 ms, past `max_dist + 64`, or when its entity is despawned
       or loses the emitter or its `Transform`, and plays again back in
       range. A new `sound`, `bus`, `looped`, `priority` or
       `max_instances` stops the voice and starts another; a new `volume`
       or `pitch`, compared bit for bit, goes to the voice. A sound that
       failed, or that the asset server does not hold, is warned of once,
       naming the entity and the path, and not tried again until the
       emitter changes; one still loading waits.
    3. **The music areas:** a `MusicArea` is a box, its entity's position
       ± `half`. The area whose track was sent last stays while it holds
       the listener, so overlaps do not flap; else the first in the
       storage's order that holds it sends its track with `play_track`,
       over its `crossfade_ms`. Outside every area the music plays on, and
       no area is current, so coming back sends the track again, which the
       mixer carries on (ADR-0046). A track still loading waits; one that
       failed is warned of once, as a sound is, and an area playing whose
       music changes to it plays on as it was.
    4. `Audio::update`.
    - One position for all three: `PrevTransform.lerp(Transform, alpha)`
      where there is a `PrevTransform`, else `Transform`, as sprites are
      drawn.
    - Each play, stop, move and change of a voice, each move of the
      listener and each track is checked against `AudioStats::dropped`
      around its send: one the queue dropped is not recorded, and the
      next frame sends it again, so there is no dead voice, no voice twice
      and no stale position, and a frame where nothing moves sends
      nothing (the review measured 560 emitters, sent every frame, freeze
      the live voices at their start; more than about 500 moving in one
      frame still lose the same tail).
    - Each emitter costs O(1) a frame: a table of those it started, and a
      private marker component, not reflected, on their entities. Once
      they have room for the emitters, a frame allocates nothing.
    - It writes no reflected component and spawns nothing, so world hashes
      and replays are as they were.
  - **The components** are the facade's: `AudioListener`, a unit struct;
    `AudioEmitter { sound, params }`, with `new` and `looped`, a looped
    sound on `Bus::Ambience` at priority 192 with no limit to its voices,
    so that the sound's limit does not make emitters of one sound take
    one another's voices, and default plays, at 128, take none of theirs
    (when all the voices play, one of the same priority or higher still
    takes the oldest); and `MusicArea { music, half,
    crossfade_ms }`, with `new`, 1,500 ms; the last two are
    `#[non_exhaustive]`. All three are registered with the world and **not
    reflected**: a game gives them in code, not in prefabs or levels; a
    task that wants them in data reflects them by hand, as `Sprite` is.
    `AudioState::music_area()` names the area whose track was sent last.
  - **`Config::volumes: Volumes`**, a percent per bus (`u8`: music, sfx,
    ui, ambience), 100 each by default, more counting as 100. A percent is
    heard as its square (the user's choice): `Volumes::gain(bus)` is
    (percent / 100)², so 50 is −12 dB, nearer half as loud than half the
    gain's −6 dB; `get` and `set` serve menus that go through `Bus::ALL`.
    `App::new` applies them; a game changes one while it runs with
    `Audio::set_bus_volume(bus, volumes.gain(bus), fade)`. `Config` keeps
    `Eq`. **Breaking:** a `Config` literal without `..` no longer
    compiles; the release after 0.3.0 raises the version (ADR-0050). No
    master volume: the mixer has none, and M9.3 decides the settings.
  - **A level's own `music` and `ambience` wait,** with its camera
    bounds, for the roadmap's backlog: the cook writes none of them, which
    would be a fourth package more, and the task's music comes from areas.
    `load_level` neither plays nor stops them. The task that builds them
    decides how a level's music and its areas' share the music: the
    level's outside every area, or an area's over the level's.
  - **Sounds of our own:** `games/sandbox/make_sounds.py`, Python's
    standard library alone and seeded, writes the sandbox's four WAVs,
    mono at 48 kHz, so the cook resamples none of them: a footstep on
    grass, 80 ms; a pond's lapping water, 4 s, looped by its sidecar; and
    two tunes of 8 s, the north's bright and the south's darker and
    slower: about 1.9 MB in all (the user's choice). The WAVs are
    committed, and made again by hand.
  - **The sandbox:** `footsteps`, a tick system in `Cleanup` in every
    scene, plays a step at the player's feet every 12 ticks it moves, the
    first at once, at volume 0.6, its pitch 1 and 0.94 in turn. The field
    spawns, after its level and its player, two `MusicArea`s, the north
    (y 0 to 576) and the south (576 to 768), and the pond's looped emitter
    at (560, 112), at volume 0.5.
  - **The `.deb`:** the sandbox's depends on `libasound2` too, which it
    loads with `dlopen`, where `dpkg-shlibdeps` cannot see it; the release
    texts say the pack holds sounds, and that Windows and macOS play none
    until M6.4 and M6.5 (`docs/05-release.md`).
  - **The field's world hash changes:** its three new entities have a
    `Transform`, `298521738b5650ef` → `09b32c266f3b59f4` over the
    capture, its 600 frames the same bytes (SHA-256 `6a8ab445…`).
  - **Four packages:** the facade, the sandbox, xtask, and nadir-cook's
    workspace test, test only: its eight jobs, the level job found by
    name, the sounds' outputs, a pack of 10 files. No cook code changes.
- **Consequences:**
  - Good: tests, recordings and CI open no device and need no libasound,
    and nothing plays sped up; `Audio` is always a resource, so any system
    can play; a command the queue dropped is sent again; emitters out of
    range free their voices, and a stolen one comes back when it starts
    again; a game sets volumes in one unit and one curve, which M9.2's
    sliders and M9.3's settings can share; the sounds are ours, under the
    repository's license.
  - Bad: a looped emitter whose voice is stolen is silent until it leaves
    range and comes back, or changes; a sound played once, as something
    happens, is lost if it has not loaded, so a game loads it first;
    `App::run` opens the output after the window, so a device slow to
    open holds the first frame up to 2 s; the components cannot be given
    in prefabs or levels; a `Config` literal without `..` breaks; a
    level's `music` and `ambience` are not played; with `dev`'s
    placeholders a failed sound plays as silence, so the emitter does not
    warn, and the asset server's log says why; while an area's track
    loads, `music_area()` still names the area before; the field's world
    hash changes.
  - The Accept is shown offline, through the mixer, by the facade's and
    the sandbox's tests; how it sounds only the user's check by ear shows
    (`docs/subsystems/audio.md`), so the task stays unticked until the
    user reports it, as M6.3 did.
  - The cook's QOA encoder starts each file with an empty history, so a
    looped track that starts loud errs on its first 20 samples at every
    pass: the tunes start at a zero crossing.
- **Alternatives considered:**
  - Audio opened in `App::new`: tests, captures and replays would open
    the device, the workflows' runners would need libasound, and a
    headless replay would play sped up.
  - The mixer kept in runs of `App::update` alone: nothing renders it, so
    its queue fills and `update` warns every second.
  - `NADIR_ALSA_DEVICE=null` in tests: Linux's alone, and a variable each
    test must set.
  - Positions sent only when they change: one that the half-full queue
    dropped would not be sent again.
  - The listener on the player: the player's own steps would always be
    centered.
  - Distant emitters left playing: each holds a slot, silent.
  - The components reflected: `Handle` has no `Default`, nadir-audio's
    types are not `Reflect`, and every game's world hash would change.
  - `f32` volumes in `Config`: they drop `Eq`, a break of more than
    literals; a linear percent: 50 is −6 dB, and saved settings would fix
    whatever curve came first.
  - A level's music played by `load_level` now: nothing writes it, and
    its share of the music with areas would be fixed before a game needs
    it. Areas as levels, each with its `music`: the cook writes none.
    Areas as prefabs of a trigger: LDtk cannot give one its size.
  - Sources at 22,050 Hz, about 1 MB: the cook would resample them,
    rounding a loop's seam, and its debug tests would take longer.
  - `Recommends: libasound2`, as the game runs silent without it: the
    other libraries it loads are `Depends`, as the roadmap asks of this
    one.
- **Revisit when:**
  - M6.4 or M6.5 opens output on Windows or macOS (`App::run` needs no
    change);
  - a game needs a level's own music, ambience or camera bounds (the
    roadmap's backlog), or emitters, listeners or areas in prefabs and
    levels;
  - a stolen emitter's silence is heard in a game (then the mixer tells
    the main thread of its voices);
  - M9.3's settings file sets `Config::volumes`, or a game asks for a
    master volume;
  - or the cook primes a looped track's first QOA frame with its last
    samples, so that a tune need not start at a zero crossing.

## ADR-0052 — M6.9: the audio soak is nadir-bench's second binary, `soak`, which `cargo xtask soak --audio` runs; it times every callback in a histogram of its own, counts late callbacks besides underruns, reads the memory from `/proc`, and fails on underruns, late callbacks, a lost device or a sound not handed back

- **Status:** Accepted in part: on 2026-11-08 the user chose the memory
  read in the soak, with no new API; a `--silent` mode, with M6.9 ticked
  on a silent run on the default device; and the verdict, which fails on
  underruns, late callbacks, a sound not handed back and no device, and
  tells dropped commands and the memory without judging them, in runs of
  10 minutes by default; the rest is Proposed
- **Date:** 2026-11-08
- **Context:**
  - M6.9 asks for `xtask soak --audio --minutes N`, which logs underruns,
    callback time p99 and memory; Accept: the tool runs and reports. The
    audio spec's soak is "10 minutes of 32 random voices plus music, with
    zero underruns on min-spec", manual or nightly on hardware, and the M6
    exit criteria ask for a 10-minute soak with 0 underruns on each OS.
  - xtask may link only nadir-core and nadir-codec (the dependency
    matrix), so it cannot open audio; nadir-bench may link any workspace
    crate.
  - `AudioStats` gives the last callback's time, not a p99 (M6.2's note).
    ALSA's backend reports an underrun only when the device does (`-EPIPE`):
    ALSA's `null` device, which takes samples as fast as they come and is
    held to the system's clock, never reports one, nor does the thread
    while it plays on with no device.
  - The process's resident set (`VmRSS`) counts the libraries' pages,
    which come and go with the page cache; its own memory, heaps and
    stacks, is `RssAnon`. Platform `cfg` belongs in three crates (rule 4).
  - The soak plays sound through the default device, which the developer
    may not want to hear.
- **Decision:**
  - **Home:** a second binary of nadir-bench, `bench/src/bin/soak/`,
    with `default-run = "nadir-bench"`, so that `cargo run -p
    nadir-bench` and `cargo xtask bench` still run the harness. nadir-bench
    gains nadir-platform. `cargo xtask soak --audio [--minutes N]
    [--silent]` checks its options and runs `cargo run --release --package
    nadir-bench --bin soak -- ...`; a failed soak fails it (exit 1).
  - **Load:** 32 slots, each refilled with a random voice as its own ends:
    five sounds made in code from a fixed seed (mono and stereo, at
    48 kHz and at 44.1 and 22.05 kHz, which the mixer resamples, three
    played once and two looped and stopped after 2 to 8 s with fades of
    50 to 500 ms), on the Sfx, UI and ambience buses, at pitches from 0.5
    to 2, a third panned, a third at a position and a third moving, with
    the listener going round a circle, as a camera would; and two 8 s QOA
    tracks crossfading every 20 s. They are played as `Sound` and `Music`
    values, not handles, as `mixer_32_voices` plays them: the audio
    thread gets the same commands.
  - **Callback time:** the soak's own render, as the facade's
    `MixerOutput`, times each mix into a histogram of 1 µs buckets up to
    100 ms, allocated at the start, which the audio thread adds to with
    relaxed atomics: the p50, the p99 (to the microsecond above) and the
    longest, against the period. nadir-audio is unchanged.
  - **Late callbacks:** the render keeps when each callback starts; one
    that starts more than the device's buffer after the one before is
    late, as the device must then have run dry or the render fallen
    behind. It is counted beside the device's underruns, and on devices
    that report none, as `null`. Gaps are judged, and the longest kept,
    from 2 s in, and from 2 s after a lost device comes back, while it is
    there: the first silent run on PipeWire's `default` waited 254 ms at
    the start, its buffer full, for the server to start the stream, and
    lost nothing; and a loss's gaps, of the backend's 2 s stall and its
    tries to open the device, are the loss's, which fails the soak
    already.
  - **Memory:** `VmRSS`, `RssAnon` and `VmHWM` of `/proc/self/status`,
    read as a file with no `cfg`, at each line; the change of `RssAnon`
    from the first line (10 s in) to the end, and whether the peak rose.
    Where there is no such file, as on Windows and macOS, "not read".
  - **Lines:** one every 10 s, and each underrun, late callback, loss and
    return of the device as it comes; the device's buffer is shown as
    such, not as the latency from trigger to speaker.
  - **Verdict:** at the end, every voice and the music are stopped, and
    the mixer has 3 s (past the longest fade and the backend's 2 s wait
    for a device) to hand back every sound and track, watched as the run
    is. `soak: ok`, or
    `soak: FAILED (...)` with exit status 1, for underruns, late
    callbacks, a loss of the device, an audio thread that stopped (no
    callback for 5 s), or a sound or track not handed back. No device at
    the start is an error. Commands dropped and the memory are told, not
    judged.
  - **`--silent`:** the mix is made and timed as ever, then the device is
    given silence: its pacing and underruns are real, and nothing is
    heard.
- **Consequences:**
  - The soak runs where `open_audio` does: Linux now, Windows and macOS
    once M6.4 and M6.5 build their backends, which need nothing else of
    it, but their memory is "not read" until it is read there.
  - A late callback is a lower bound on the device running dry: a gap
    shorter than the buffer can still underrun one that was not full.
  - A run on `null` shows the tool working and the mix's time, with
    real-time pacing, but no device's underruns.
  - CI does not run it: it needs a device, and minutes.
- **Alternatives considered:**
  - A crate of its own: a new row in the dependency matrix for one
    binary.
  - The facade's `App` with emitters: it needs a window, and its systems
    would be soaked with the mixer.
  - A p99 kept by `Mixer::render`, as M6.2's note suggests: an API in
    nadir-audio for a tool; the soak's render times the same span.
  - Every callback's time in a list: it grows with the minutes, and the
    soak would measure its own growth.
  - The sandbox's cooked sounds: `cargo xtask cook` first, and four mono
    sounds at 48 kHz, which resample less.
  - Handles from an `AssetServer`: `play` looks the handle up and sends
    the same command.
  - `process_memory()` in nadir-platform: a public API in a published
    crate for a number nothing judges, and Windows and macOS bindings to
    write.
  - Failing on dropped commands: a dropped move is sent again by design,
    and a pause of a sound server drops some.
  - Judging the memory's growth: a threshold needs a history of nightly
    runs first.
- **Revisit when:**
  - M6.4 or M6.5 opens output on Windows or macOS (then the soak runs
    there, and reads their memory if a nightly run needs it);
  - a nightly job runs the soak (then a threshold for the memory's
    growth, and perhaps dropped commands judged);
  - the M6 exit criterion's latency is measured, which this tool does
    not do;
  - or a soak shows the mix near its period (ADR-0046) or underruns that
    the thread's scheduling causes (ADR-0047).

## ADR-0053 — M7.2 split in two: the font file read back (M7.1: codec, cook, xtask), and render's text (M7.2)

- **Status:** Accepted: the user chose the split on 2026-11-09
- **Date:** 2026-11-09
- **Context:**
  - M7.2 asks for the font asset, layout (wrap, align, kerning, color
    markup), the `text` pipeline and the missing-glyph fallback, with
    text layout unit tests and goldens. Its note from M5.6 (ADR-0035) asks
    for the font file's reader in nadir-codec, with a fuzz target, and for
    the cook to read back each font file it writes, as it does the atlas
    file.
  - That is four packages: nadir-codec (the reader), xtask (the fuzz
    target's registration), nadir-cook (the read-back) and nadir-render
    (the rest; its goldens need no change to xtask, whose `golden` runs
    each GL test binary's `golden` module). CLAUDE.md asks a task to stay
    within three.
- **Decision:** two tasks, in this order:
  1. **M7.1** (nadir-codec, nadir-cook, xtask): the font file's reader,
     `nadir_codec::font`, with its checks, a fuzz target `font` and its
     seeds, test vectors, and the cook reading back each font file it
     writes. It depends on M5.6, which writes the file.
  2. **M7.2** (nadir-render): the font asset, read with M7.1's reader,
     the layout, the `text` pipeline and the fallback. It keeps M7.2's
     number, Do, Accept and Verify, and depends on M7.1 too.
- **Consequences:**
  - M7.1 comes before M7.2 in the roadmap, so that `/next-task` takes it
    first.
  - The Bitmap text feature holds both tasks.
- **Alternatives considered:**
  - M7.2 whole, in four packages: one review of codec, cook, xtask and
    render together.
  - The reader in nadir-render: the cook, which may not depend on render,
    could not read back what it writes.
- **Revisit when:** M7.2 finds that render needs a field the font file
  lacks (then a version 2 of the file, with the cook's writer and M7.1's
  reader).

## ADR-0054 — Bitmap text: the font asset finds its atlas by path, texts in a `TextList`, the world pass only

- **Status:** Accepted: the user chose world-only text with a new task for
  the UI pass, and `FrameStats`' new fields, on 2026-11-09; a design
  critique led to the rest; its plan that texts gain a space with M7.3 is
  superseded by ADR-0055: the UI's texts are in `RenderFrame::ui`, a
  `UiList`, with its sprites
- **Date:** 2026-11-09
- **Context:**
  - M7.2 asks for the font asset, layout (wrap, align, kerning, color
    markup), the `text` pipeline and the missing-glyph fallback, with
    layout unit tests and goldens (ADR-0053 left it nadir-render's).
  - The cook's font file (ADR-0035) names its atlas file and a sprite of it
    whose frames are the glyphs. An asset's `decode` and `finalize` cannot
    load or see another asset, so the font asset cannot hold its atlas or
    its pages' textures.
  - `render.md` planned `RenderFrame.texts: Vec<TextDraw>`, in world or
    screen space, with UI drawn after the upscale at the window's
    resolution. No roadmap task builds that UI pass, which M7.4's debug UI
    and M9.2's menus both need.
  - Every `RenderFrame` list is cleared and reused: a `String` in each
    `TextDraw` would allocate whenever the list is filled again.
  - The sort key puts a texture's handle bits above the submission order,
    so at one depth a glyph could draw behind or in front of a sprite by
    which texture was loaded first.
  - `FrameStats` is built by struct literal in two tests outside render
    (nadir_engine's `app.rs`, nadir-bench's `sprite.rs`); the sandbox's
    uses `..`. Before 1.0 a minor version may break an API, recorded here
    (`docs/05-release.md`).
- **Decision:**
  - **The font asset** is `Font`, the font file read with
    `nadir_codec::font::parse`: data only, no placeholder. It refuses an
    atlas path that is not an atlas file's, and offsets, advances, kerning
    or a line height past ±32767 (an `i16`), so that a line's sums cannot
    overflow. It lays text out alone (`Font::layout`, `Font::measure`).
  - **The atlas by path, each frame:** the renderer finds a text's atlas,
    the font's sprite in it, and the pages' textures by their paths in the
    asset server, so that a reload of any of them draws from the next
    frame with no step of the game's. `Font::load_now_in` loads the font,
    its atlas and its pages, and checks that the atlas has the sprite with
    every frame the glyphs name. A text whose font, atlas or sprite is not
    ready is skipped; one whose atlas or page is not loaded at all, or
    does not fit, is logged once a font; each character a font lacks is
    logged once a font.
  - **Texts in a `TextList`:** `RenderFrame.texts` holds the texts in one
    buffer of characters, `push(draw, &str)` and `write(draw,
    format_args!(…))`, cleared with the frame: a frame that writes the
    texts of the last allocates nothing. `TextDraw` (font, position,
    pivot, layout, color, glyph mode, layer, sort) is `Copy`. `RenderFrame`
    becomes `#[non_exhaustive]`, so that the fields of later tasks break
    nothing: nothing outside render built it by literal.
  - **The world pass only:** a text's glyphs are sprites of its layer at its
    depth (its pivot's y, or its fixed depth), unrotated, their corners on
    whole virtual pixels: the block's corner is moved by whole pixels from
    the pivot. A new task, M7.3, builds the UI pass (UI sprites,
    screen-space texts, clip rects, the UI scale), and M7.4 and M9.2
    depend on it.
  - **Order:** at one layer and depth, every sprite, then each text's
    glyphs in the order the texts were pushed; within those, by texture,
    then submission order. A tile layer still goes before them all.
  - **Layout:** whole pixels from the block's top-left; `\n` breaks and a
    `\r` takes no room; the pen moves by the kerning of the pair before a
    glyph, never across a line; greedy wrapping at the last run of spaces
    (U+0020) before a character that would pass `max_width`, the run
    dropped, a lone word broken between its characters with one at least a
    line; spaces at a line's end take no room; alignment within the
    widest line or `max_width`, the odd pixel of the middle to the right.
    A character the font lacks draws the fallback with no kerning; a
    control character the font lacks takes no room; a no-break space the
    font lacks is its space, and never a break. Markup: `{c:#rgb}`,
    `#rgba`, `#rrggbb`, `#rrggbbaa` start a run, `{/c}` ends it, `{{` is a
    `{`, anything else is drawn as written; a run's alpha is multiplied by
    the text's; `Escaped` doubles the `{` of text written into markup;
    `TextLayout::markup` turns it off.
  - **The `text` program** (`Program::Text`): the sprite's instances and
    vertex shader, and the texture's alpha as a mask in the tint's color.
    `GlyphMode::Rgba` draws a text's glyphs with the sprite program, for
    pages whose colors matter (BMFont's `alphaChnl=2` outlines); so does a
    page that failed, which shows the placeholder.
  - **`FrameStats`** gains `texts`, `glyphs` and `skipped_texts`;
    `batches` counts the draws of sprites and glyphs together, and
    `skipped` the glyphs whose page is not ready with the sprites. The two
    test literals outside render gain the fields.
- **Consequences:**
  - A game loads a font with `Font::load_now_in`, and pushes texts into
    `RenderFrame.texts`; `nadir::render` reaches the types, which are not in
    `nadir::prelude`.
  - Each frame, each text costs a hash lookup of its atlas and of each
    page it uses, a binary search of its sprite, and a binary search a
    glyph; the lists are reused.
  - Text drawn on screen waits for M7.3: until then a HUD's text is placed
    in the world, under the camera's zoom and shake.
  - The texture bits of a glyph's key still group a text's glyphs by page,
    so the glyphs of a two-page font that overlap may draw out of their
    order; a glyph rarely overlaps another.
- **Alternatives considered:**
  - A bound font, made by the game from the font, its atlas and its pages,
    kept in a store given to `render` beside `TileLayers`: `render`'s
    signature and the facade change, and the binding goes stale on a
    reload.
  - A version 2 font file holding its pages and regions: the cook, the
    codec and render again, and the atlas's frames twice.
  - A `String` or `Cow<'static, str>` in each `TextDraw`: an allocation a
    text a frame, or for each formatted one.
  - Screen space in virtual pixels now (`space: World | Screen`): a third
    kind of placement before the UI pass at the window's resolution.
  - Glyphs counted as sprites: a stats overlay's own text would change the
    sprite count it shows.
- **Revisit when:** a game draws text whose glyphs on two pages overlap
  (then order a text's glyphs by their place in it, at the cost of a batch
  per page change), or M7.3 builds the UI pass (then texts gain a space).

## ADR-0055 — The UI pass: one list drawn in the order pushed, views of a scale and a clip, packed in output pixels, with counts of its own

- **Status:** Accepted: the user chose one UI list in push order, in place
  of the spec's `ui_sprites`, and new `ui_` counts in `FrameStats`, on
  2026-11-10; three critics of the design led to the rest
- **Date:** 2026-11-10
- **Context:**
  - M7.3 asks for `RenderFrame::ui_sprites` and screen-space texts, drawn
    after the upscale at the window's resolution by a UI scale; clip
    rects; and the mapping from window to UI coordinates.
  - `render.md` gives the UI two scales, "a pixel-UI scale (an integer
    multiple of virtual pixels), or a free scale from the settings UI-scale
    value". `debug-tools.md` draws the debug UI "at native resolution,
    scaled by the UI scale setting, after the game UI", in windows that
    scroll by "clip rect + offset": a game's pixel UI and the debug UI's
    free scale in one frame.
  - ADR-0054 planned a space on `TextDraw` for screen text.
  - An immediate-mode UI (M7.4) and a menu kit (M9.2) emit back to front.
    The world's order at a tie, by texture (a handle's index, so the order
    assets were loaded in), then sprites before texts, then y, would draw
    one window's labels through the next window's panel, a caret under
    its text, and a label under its own panel with `SpriteDraw::new`'s
    feet pivot and `YSort`.
  - `Input::pointer` is the output's pixels. M7.4's tests have no GPU,
    and `nadir-debug` may not depend on `nadir-gfx`.
  - A free scale that is not whole, at 1.5, leaves a row of pixels between
    a title bar and its window when only a sprite's top-left corner snaps.
- **Decision:**
  - **The list:** `RenderFrame::ui` is a `UiList`, in place of
    `ui_sprites`: `sprite`, `text`, `write` (with no allocation once
    warm), `set_view`, `view`, `iter` (each sprite or text, a `UiDraw`,
    with its view: for tests with no GPU), `len`, `is_empty`, `clear`. Its
    storage is private. The UI's texts are in it, not a space on
    `TextDraw`; `RenderFrame::clear` clears it.
  - **Order:** by layer, then by depth, `Fixed(n)`, with `YSort` 0, then
    in the order pushed, sprites and texts alike; a text's glyphs keep its
    place, grouped by page. A view changes no order. Runs of one texture,
    one program and one view are one draw.
  - **Views:** `UiView` holds a `UiScale` and a clip; `set_view` sets the
    view of what is pushed after it, until the next call, across systems.
    A view nothing was pushed in is dropped; `UiView::new` holds its scale
    as drawn, so views of one scale are equal. `UiView::clipped` intersects
    the clip it had; a rect outside it, with no area or with a NaN edge
    cuts everything, never "no clip". The clip is in the view's UI units.
  - **Scales:** `UiScale` is `#[non_exhaustive]`: `Pixel(n)`, a UI unit
    `n` virtual pixels (0 is 1), from the image's corner, cut to the image,
    corners snapped to whole units, the default `Pixel(1)`; and `Free(s)`,
    `s` physical output pixels a unit from the output's corner, over all
    of it, clamped to 1/8 to 64 (NaN is 1), corners snapped to whole
    pixels.
  - **Mapping:** `UiSpace::new(scale, virtual_resolution, output_size)`,
    pure, gives the scale, origin, size and pixel rect, with `to_ui` and
    `to_screen`; `Renderer::ui_space` calls it with the renderer's
    virtual resolution.
  - **Packing:** the UI's instances are in output pixels, in the world's
    instance buffer after the world's, drawn after the blit with one
    camera uniform, pixels to clip space. An unrotated sprite snaps both
    corners, its pivot's offset rounded to 1/256 and mirrored by the flip
    first (ADR-0035), and is packed by its corner; a rotated one is scaled,
    not snapped. A glyph snaps its corner and keeps its own size scaled,
    rounded to whole pixels at a free scale, so a character is one width
    wherever it lands.
  - **Clips:** a view's clip in output pixels, edges snapped as corners,
    inside its space's rect, is its draws' scissor. A quad with no
    pixels, or wholly outside it (a rotated one by the box around its
    corners), is not drawn nor counted; a view that cuts everything draws
    nothing. What is not ready counts in `skipped`, cut or not.
  - **Counts:** `FrameStats` gains `ui_sprites`, `ui_glyphs`, `ui_texts`
    and `ui_batches`; `sprites`, `glyphs`, `texts` and `batches` stay the
    world's, so `batches + chunks` stays the draws into the virtual image.
    `skipped` and `skipped_texts` count the UI's with the world's. The two
    test literals outside render, in `nadir_engine` and `nadir-bench`,
    gain the fields.
- **Consequences:**
  - A window's panel, then its label, then the next panel are three draws:
    a UI that alternates textures or programs draws once an item. A white
    texel on a font's page, its glyphs drawn `GlyphMode::Rgba`, would put
    panels and labels in one texture and one program.
  - The debug UI sets its own view and pushes after the game's UI, which
    puts it on top; each system that draws UI sets its view first.
  - The facade keeps the window's size and the renderer to itself: a
    resource with the output size, for mapping the pointer, is M7.4's and
    M9.2's.
  - At a free scale that is not whole, some texels cover more pixels than
    others, and a texel's edge may fall on a pixel's middle, which GPUs
    may sample differently; the golden scene uses a whole free scale.
  - A text in a clip is laid out whole; a long scrolled list should push
    only its visible rows.
  - Snapping both corners rounds a UI sprite's size to whole units (pixel
    UI) or pixels (a free scale): 10.4 units wide is drawn 10.
- **Alternatives considered:**
  - The spec's `ui_sprites: Vec<SpriteDraw>` and a `TextList` of screen
    texts, ordered as the world, with views marked by the lists' lengths:
    the world's ties misorder windows, and two public `Vec`s cannot keep
    one order across sprites and texts.
  - Views as the first key, the world's order inside each: a clip set
    mid-window would change what draws over what.
  - A space on `TextDraw` (ADR-0054's plan): the UI's sprites and texts
    would still need one order.
  - One scale a frame: the debug UI could not keep a free scale over a
    pixel-UI game.
  - The UI's counts folded into `sprites`, `glyphs` and `batches`: a stats
    overlay's own panels would change the counts it shows.
  - Packing in UI units with a uniform a view, and snapping the top-left
    corner only: corners at 1/1.5 pixels are not exact, and sprites that
    share an edge part at a free scale.
  - Leaving every quad outside a clip to the GPU: counted as drawn, and
    uploaded.
- **Revisit when:** a UI's draws alternate textures or programs enough to
  show in a frame's time (then a solid-color program, or a white texel on
  the font's page); the native-resolution or smooth-camera mode lands
  (then pixel UI needs another anchor); or a consumer needs the scale of
  a view to change the order.

## ADR-0056 — M7.4 split in three: the debug UI core (M7.4: nadir-debug), typed text and capture (M7.5: sys, platform, input), and the debug UI in the game (M7.6: the facade)

- **Status:** Accepted: the user chose the split, and window positions kept
  as data in nadir-debug with the file in the facade, on 2026-11-10; M7.6
  adds `DebugUi::is_over` to nadir-debug, for a capture decided at each
  press (ADR-0058)
- **Date:** 2026-11-10
- **Context:**
  - M7.4 asks for IDs, hot and active state, layout, windows (drag,
    collapse, scroll), the widget set, input capture and position
    persistence, accepted by the debug spec's UI logic tests.
  - Typed text does not exist yet (M3.1's note): on Linux it needs an X
    input method, `XOpenIM`, `XCreateIC` and `Xutf8LookupString`, declared
    in nadir-sys and used in nadir-platform, and `WM_CHAR` and
    `characters` on Windows and macOS. `Input` ignores key repeats, which
    editing needs, and capturing the keyboard only or the mouse only needs
    new nadir-input API.
  - Feeding the debug UI, suppressing gameplay actions while it has the
    pointer or the keyboard, and writing `debug_ui.jsonc` in the user
    config directory are the facade's: nadir-debug may depend on neither
    nadir-platform nor nadir-codec (`01-architecture.md`).
  - That is five crates: nadir-debug, nadir-input, nadir-platform,
    nadir-sys and the facade. CLAUDE.md asks a task to stay within three.
- **Decision:** three tasks, in this order:
  1. **M7.4** (nadir-debug): the UI core, fed by an input of its own that
     tests fill with synthetic events: IDs, hot and active state, layout,
     windows that drag, collapse, resize and scroll, the widget set,
     `wants_mouse` and `wants_keyboard`, and each window's position, size
     and collapse given and taken as plain data. It keeps M7.4's number,
     and its Accept and Verify.
  2. **M7.5** (nadir-sys, nadir-platform, nadir-input): typed text
     (`Event::Text`; on Linux an X input method, on Windows and macOS left
     to their OS), key repeats for a UI, and capturing the keyboard only
     or the mouse only.
  3. **M7.6** (the facade): the debug UI in the game under `dev`: the
     window's size as a resource, the debug UI's input fed from window
     events, the UI drawn after the game's, gameplay actions suppressed
     while it wants the pointer or the keyboard, `debug_ui.jsonc` read and
     written in the user config directory, and the spec's golden of a
     fixed debug window layout.
- **Consequences:**
  - M7.5 and M7.6 come after M7.4 and before M7.7 in the roadmap; M7.6
    depends on M7.4 and M7.5. M7.7 and M7.10 to M7.12 depend on M7.6 too,
    so that each tool can be seen in the game.
  - The Developer tools feature holds both new tasks.
  - nadir-debug keeps `publish = false` until the facade uses it (M7.6),
    as ADR-0036's "Revisit when" has it.
- **Alternatives considered:**
  - M7.4 whole, in five crates.
  - Two tasks, the facade's wiring with the UI core: the debug UI could not
    edit text typed in the game, and its first review would span two
    crates' designs.
  - nadir-codec allowed to nadir-debug, so that it writes the file itself:
    a change to the dependency matrix for one file's format.
- **Revisit when:** M7.5 or M7.6 finds that the debug UI's input needs
  what M7.4's does not carry (then a change to it there, recorded).


## ADR-0057 — Typed text, a UI's events and capture: `Event::Text`, an X input method in the environment's locale, `UiEvents`, and `Capture`

- **Status:** Accepted: the user chose a reader in nadir-input for a UI's
  repeats and text, and setting the character locale from the environment
  on Linux, on 2026-11-11
- **Date:** 2026-11-11
- **Context:**
  - M7.5 (ADR-0056) asks for typed text from the platform, key repeats and
    typed text within reach of a UI, and capturing the keyboard only or the
    mouse only from gameplay actions.
  - `Event` is `Copy`, and the platform spec already lists `Text(char)`.
  - `Input` is latched once a tick, ignores repeats, and hides keys from
    gameplay actions only in text mode, which hides the keys and the
    buttons together and leaves `ui_allowed` actions live.
  - On Linux, Xlib's input methods compose in the C library's `LC_CTYPE`,
    which a Rust program leaves at "C": there Xlib composes from
    `iso8859-1/Compose`, Latin-1 only. Measured here: a test Compose file's
    "é", "ő" and "€" came through in `en_US.UTF-8` and came out as
    mojibake in "C". `XMODIFIERS=@im=ibus` named a server that was not
    running, and `XOpenIM` failed with it; with `@im=none` it opened
    Xlib's own.
  - `nadir_debug::DebugInput` (M7.4) judges what typing goes to by the
    order of presses and edits in a frame, and lets go of a held widget
    without a click on a loss of the focus.
- **Decision:**
  - **`Event::Text(char)`**, after the key press that typed it, one event
    a character, a composed one included; a held key types again with each
    repeat; never a control character (Enter, Tab, Backspace, Escape and
    Delete are keys only). A key pressed with a shortcut's modifier types
    nothing: on Linux Control, Alt (Mod1) or Super (Mod4), from the event's
    own state, Alt Gr (Mod5) typing; on Windows Control without Alt (with
    Alt it is Alt Gr), or the Windows key, as `GetKeyState` gives them for
    the message, Alt alone being the window menu's (`WM_SYSCHAR`); on macOS
    ⌘, or Control without Option, from the press's own `modifierFlags`,
    Option typing. Each reads what was held with the press itself, so a
    modifier that went down before the window had the focus counts. The pure rules are in
    nadir-platform's `text` module, tested on every system.
  - **Linux:** opening the window takes `LC_CTYPE` from the environment if
    it is still "C" or "POSIX" (as GLFW does), and puts "C" back if Xlib
    cannot work in it. It then opens the input method `XMODIFIERS` names,
    or else Xlib's own (`@im=none`), with a destroy callback, and an input
    context of no preedit and no status for the window. Every event goes to
    `XFilterEvent`, after it is decoded: Xlib's own input method zeroes
    the keycode of the press that ends a Compose sequence when it takes it.
    A key press or release it takes is still a key (a dead key is a key);
    only its text is the input method's, which comes as a key press of
    keycode 0 that `Xutf8LookupString` reads. A press no input method took,
    of a keycode whose last taken press is as late or later by the
    server's 32-bit clock, is a copy that a server sent back, and is left
    out (GLFW's rule). Focus changes outside a grab go to `XSetICFocus` and
    `XUnsetICFocus`. If the input method stops, Xlib frees it, and nothing
    more is typed. Xlib keeps the state of locales and input methods for
    the whole process, unlocked without `XInitThreads`: one window at a
    time has an input method, and one opened on another thread meanwhile
    types nothing.
  - **Windows:** `WM_CHAR`, its UTF-16 surrogates joined. A key press that
    an input method editor took (`VK_PROCESSKEY`) is still a key, by its
    scan code, as on Linux: under an editor that composes by default
    (Microsoft Pinyin), gameplay would lose every letter otherwise.
  - **macOS:** a key press's `characters`, without Apple's function-key
    characters (U+F700 to U+F7FF). No input method (`NSTextInputClient`):
    a backlog item.
  - **`nadir_input::UiEvents`**, the user's reader: a UI owns one, feeds it
    the same window events, and clears it every frame. It keeps the keys,
    repeats included, the typed text, and the pointer, the buttons, the
    wheel and the loss of the focus among them, in order: a click and
    typing in one frame then go where they happened, as `DebugInput`
    judges them. A move right after a move replaces it. Past 4096 events,
    the oldest half is dropped.
  - **The loss of the focus before its releases:** every backend now
    reports `Focused(false)` first and then a release for each key and
    button held, which came before it until now. A UI can then tell them
    from the user's own releases, and lets go of a held widget with no
    click; a real click just before the loss stays a click. `Input`
    releases everything on `Focused(false)` either way.
  - **`nadir_input::Capture { keyboard, mouse }`** and
    `Input::set_capture`, in order with the events: a captured device's
    keys or buttons, held when its capture begins or pressed while it
    lasts, are hidden from every action until released, `ui_allowed` ones
    too (Escape that leaves a debug field does not pause the game); while
    the mouse is captured the wheel's turns are not counted; the pointer
    stays. Text mode is unchanged, and the two combine.
- **Consequences:**
  - A new variant of `Event`, which is not `#[non_exhaustive]`: an
    exhaustive match on it breaks. None in the workspace was. The order of
    a focus loss and its releases changed; nothing in the workspace relied
    on it.
  - The Linux window changes a process-wide setting. Setting it races with
    another thread's C code that reads the locale meanwhile; the engine
    opens the window before its audio thread, its other threads are Rust
    code, and `Platform::new` says to open the window first. A program that
    has set its own locale keeps it. The window tests that open windows run
    one at a time (`--ignored --test-threads=1`).
  - On Linux and Windows, a key that an input method takes while it
    composes (Japanese, say) still reaches gameplay and a UI as a key: a
    UI's text field may take Backspace or Enter meant for the composition.
    Neither shows the text being composed.
  - `Capture` is one value. M7.6 sets it from the debug UI's
    `wants_mouse` and `wants_keyboard`, which are the last frame's: a press
    in the frame the pointer arrives over a window reaches the game for one
    tick. The roadmap's M7.6 note says what to do about it, and that the
    game's own UI must be combined with it.
- **Alternatives considered:**
  - The facade handing each frame's window events to each UI, with
    nothing new in nadir-input (the user chose the reader).
  - Leaving the locale alone: Latin-1 composing only (the user chose to
    set it).
  - Keys and text only in the reader: a click and typing in one frame
    would lose their order.
  - The releases kept before the focus loss, and `UiEvents` moving it
    before the releases right before it: a real click just before the loss
    would be lost too.
  - Capture as a second text mode, with `ui_allowed` actions live: the
    debug UI and the game would both take the same Escape.
  - Shortcuts from the keys the translator saw go down: a modifier held as
    the window gains the focus would be missed, and X's Alt could not be
    told from Alt Gr.
  - Keys that a Windows input method editor took left out, as GLFW does:
    gameplay would lose them.
- **Revisit when:** a game needs text from an input method shown as it is
  composed (preedit), or on macOS from an input method at all; or the
  input method server's restart must bring typing back without a restart
  of the game.

## ADR-0058 — M7.6: the debug UI in the game: windows a game adds on keys of their own, the engine's pixel font made in memory, capture decided at each press, `debug_ui.jsonc`, `WindowSize`, and nadir-debug for crates.io

- **Status:** Accepted: the user chose a game API with the sandbox's own
  window, a toggle key for each window, a pixel font in the facade's
  source, and the window's scale factor rounded to a whole number, and to
  do it as one task across four packages, on 2026-11-13; the rest follows
  the roadmap's notes from M7.4 and M7.5
- **Date:** 2026-11-13
- **Context:**
  - M7.6 (ADR-0056) asks, under `dev`, for the window's size as a
    resource; the debug UI fed from the window's events, drawn after the
    game's UI at the settings' free scale in a font of the engine's;
    gameplay actions held off while it wants the pointer or the keyboard;
    its windows' places in `debug_ui.jsonc` in the user config directory;
    and the spec's golden of a fixed debug window layout. Its manual check
    is a debug window in `cargo dev` that drags, collapses, scrolls, takes
    typed text and keeps its place across runs.
  - No tool exists to show until M7.7. The spec gives each tool a key
    (F1 to F7, the backtick) and no key for the UI as a whole.
  - The repository has no font, and the asset server reads only from its
    source: a texture or a font cannot be made from bytes in code.
    `DebugUi::new` takes a font, its metrics, and a texture of white
    texels.
  - There is no settings file until M9.3, whose note asks for a default
    UI scale from the window's scale factor. A pixel font at a scale that
    is not whole draws its texels at uneven widths (ADR-0055).
  - `DebugUi::wants_mouse` is the last frame's: a press in the frame the
    pointer comes over a window would reach the game (M7.5's note).
  - `Capture` is one value, which a game's own UI may set too (ADR-0057).
  - nadir-debug has `publish = false` until the facade uses it
    (ADR-0036, ADR-0056); then `cargo xtask crates` asks for its
    metadata, `LICENSE` and `NOTICE`, and a README (ADR-0039).
  - `App::update` runs in tests, headless runs and recordings, which
    must not write to the player's folders.
- **Decision:**
  - **Windows:** with `dev`, `App::add_debug_window(toggle, title, first,
    window)`, `window` a `DebugWindow`, `fn(&World, &mut nadir::debug::Ui)`;
    the facade re-exports nadir-debug as `nadir::debug`. A window starts
    hidden; a press of its key that is not a repeat shows or hides it, a
    text field's keyboard or not, and the game's actions see the key as any
    other. The open windows are filled in the order added, after the frame
    stages, inside `App::update`, so after the game's UI. The sandbox adds
    one on F8, under its `dev`: a note to type, what the last frame drew,
    and every entity's place.
  - **The UI:** made the first time a window is open, then given every
    frame, open windows or none, so that a field or a held widget whose
    window closes lets go. Before it is made, its input is fed and cleared
    each frame (`DebugInput::clear`). The window's events reach it through
    a `UiEvents` of the facade's, in order, cleared every frame.
  - **The font:** a 5 × 7 pixel font of printable ASCII, drawn as rows of
    `#` in the facade's source, monospaced (6 pixels a character, 10 a
    line). With `dev`, the asset server's source is `EngineFiles`: four
    files, the font file, its atlas, the atlas's page and a 1 × 1 white
    texture, at `nadir/debug/font.font.kbj`, `font.kbj`, `font_0.qoi` and
    `white.qoi`, made in memory as the cook would write them, with
    nadir-codec, the first time one is read, and never changed; any other
    path is the game's loose files, and a game file at one of those four
    paths is hidden. They load in `Scope::Global`. A character the font
    lacks draws a box. nadir-codec becomes an optional normal dependency of
    the facade, with nadir-debug, both turned on by `dev`; the dependency
    matrix allows both.
  - **Scale:** `UiScale::Free` of the window's scale factor rounded to the
    nearest whole number, and at least 1, from `Event::ScaleFactorChanged`,
    until M9.3's setting; 1 in `App::offscreen`.
  - **Capture:** the keys at the start of each frame, from the debug UI's
    last `wants_keyboard`. The mouse as each event reaches `Input`, before
    a press of a mouse button or a turn of the wheel: the UI's while it
    holds the left button from a press on one of its windows, the game's
    while the game holds it from a press elsewhere, and, while nobody holds
    it, the UI's if `DebugUi::is_over(Input::pointer())`, new in
    nadir-debug, finds a window or an open list drawn in the last frame
    there. A press of the left button decides who holds it, until its
    release or a loss of the focus; the facade keeps that itself, from the
    events, so that a release and a press in one frame each go where they
    happened. Where the pointer rests decides nothing, so a button the game
    holds stays the game's as the pointer passes a window. The facade calls
    `Input::set_capture` only when what it holds back changes: it touches
    the capture while the debug UI wants something, and once more to let
    go. A replay still plays, as its ticks come from the replay.
  - **Places:** only `App::run` keeps them, in
    `<config>/debug_ui.jsonc` (`user_dirs`), read before the loop and
    given to the UI when it is made, and written whole, through a
    `.tmp` file beside it and a rename, each time `places_revision`
    changes, synced before the rename. The file is JSONC, version 1: `{ "version": 1, "windows": [ {
    "name", "x", "y", "w", "h", "collapsed" } ] }`, a window named by its
    explicit ID or its title, in the debug UI's units, after a comment
    line. Read leniently: not there is no places; larger than 1 MiB, not
    UTF-8 or JSONC, not an object, or of another version is a warning and
    no places; a window without a name, finite numbers or its collapse is
    left out with a warning; members it does not know are ignored.
  - **`WindowSize`:** a resource of `dev`, the size of the inside of the
    window in physical pixels, set before each frame by `App::run` and by
    `Offscreen::frame`; `App::update` alone leaves it, zero until set.
  - **The golden:** `debug_window`, in the facade's unit tests behind
    `dev` (`debug_ui::golden`), drawn by `App::offscreen` at 320 × 180
    over a game UI box: `Tools`, most kinds of widget (not the plot, whose
    lines are rotated sprites, nor the drag, the colored label or the
    color edit), taller than it so that it scrolls, and `Stats` collapsed
    in front. It departs from ADR-0017's scenes in GL test binaries: the
    debug UI is only in the facade's `dev`, whose unit tests hold it. `cargo xtask golden` runs it as its third command.
  - **crates.io:** nadir-debug leaves `publish = false`, with its own
    description, the workspace's other metadata, copies of `LICENSE` and
    `NOTICE`, and a README in ADR-0039's shape whose example `src/lib.rs`
    tests; `[workspace.dependencies]` gets it; xtask's crates test lists
    it.
  - **Four packages:** the facade, nadir-debug (`is_over` and its
    metadata), the sandbox (its window) and xtask (the golden's command
    and the crates test), past CLAUDE.md's three, as the user chose.
- **Consequences:**
  - A game builds its debug windows from `nadir::debug`, as M7.7 and
    M7.10 to M7.12 will build the engine's tools, each on its spec key;
    F8 is the sandbox's.
  - Opening the debug UI the first time allocates once (the font's files,
    its loads, the UI's buffers: about 3,600 allocations in `cargo dev`);
    a steady frame with a window open allocates nothing (a facade test,
    and `cargo dev`'s reports).
  - A game that sets `Input::set_capture` itself has it replaced while
    the debug UI wants the pointer or the keyboard, and released to
    nothing after, in development builds only. M9.2's game UI must combine
    the two.
  - A capture set at a frame's start from the last frame lags a frame for
    keys: a key typed in the frame a field is clicked reaches the game for
    a tick. A press is decided by the windows drawn in the frame before it,
    as nadir-debug decides a press it takes a frame late by those of the
    frame before that: they differ only for a window that moved between
    the two. While the debug UI holds the left button, a button the game
    held is released for it, as `Capture` holds the whole mouse.
  - A window's place is restored by its name after a `##`
    (`set_place("##a##b")`), so that an explicit ID with `##` in it keeps
    its place.
  - The debug UI's text is ASCII; other characters draw a box, though a
    text field holds them.
  - `debug_ui.jsonc` is read by a reader of the facade's, which has unit
    tests of hand-made files but no fuzz target: xtask, which runs them,
    may not depend on the facade. It reads only a file the engine writes,
    in development builds.
  - `WindowSize` is a `dev` resource; M9.2's game UI will want it in every
    build.
  - The crates go to crates.io as 15, from the next release.
- **Alternatives considered:**
  - A window of the engine's own, with no game API (the user chose the
    game's API); one key for the whole debug UI, or none (the user chose a
    key a window).
  - A font cooked from a BMFont in an engine assets folder: cook and xtask
    changes, and a game from crates.io would cook the engine's assets too
    (the user chose the font in source). The cooked files checked in as
    bytes: not reviewable. An asset server API to add assets made in
    code: a change to nadir-assets for one font.
  - `Free(scale_factor)` unrounded, or twice it (the user chose whole).
  - The capture of the last frame only, as `wants_mouse` gives it: the
    press in the frame the pointer arrives reaches the game for a tick, and
    a button the game holds is released as the pointer passes a window.
  - A hit test in nadir-debug that also asks who held the button at the
    end of the last frame: a release and a press in one frame would go by
    the old holder (a review found one click going to both, and one lost).
  - The facade setting the capture every frame, `NONE` while hidden: a
    game's own capture lost in every development build.
  - `debug_ui.jsonc` written by every `App::update` and `App::offscreen`:
    tests and recordings would write to the player's folders.
  - The places as an object keyed by name: a duplicated key is a parse
    error that loses the file.
  - `WindowSize` in every build: the task asks for it under `dev`.
- **Revisit when:** M9.2's game UI sets the capture or needs the window's
  size outside `dev`; M9.3's settings give the UI scale; a tool needs text
  beyond ASCII; or a fuzz harness can run the facade's readers.

## ADR-0059 — M7.7: the stats overlay and the profiler in nadir-debug, frames collected as the next starts, nadir-debug → nadir-codec for the trace, `dev` turns on `profile`, and the GPU timings split to M7.8

- **Status:** Accepted: the user chose, on 2026-11-13, to split the GL
  timer queries off into a new task (M7.8), to let nadir-debug depend on
  nadir-codec for the trace, and to have the facade's `dev` turn on
  nadir-core's `profile`; the rest follows the spec and the roadmap's
  notes; ADR-0060 splits M7.8 again: the GPU row in the profiler is M7.9
- **Date:** 2026-11-13
- **Context:**
  - M7.7 asks for the overlay, the profiler's ring, graph and scope tree,
    a Chrome trace export, and GL timer queries. The timer queries need
    GL bindings in nadir-sys, a query API and a `Caps` flag in nadir-gfx
    and queries around render's passes: with the tools in nadir-debug and
    the facade, five crates, past CLAUDE.md's three.
  - The spec writes the trace "with our own JSON writer" and tests that it
    parses with our parser, in nadir-debug: both are nadir-codec's, which
    the dependency matrix did not let nadir-debug depend on.
  - Nothing turned on nadir-core's `profile`: `profile_scope!`, which the
    schedule puts around each system, recorded nothing in `cargo dev`.
  - The facade collected the scopes at the end of `App::update`, before
    the frame is drawn: a frame's drawing landed in the next frame's
    records.
  - nadir-debug may not depend on the facade's `FrameAllocs`, nor on
    nadir-platform (M3.5's note): the overlay takes plain numbers.
  - A swap with vsync may wait for the display: a frame's time through
    the present is about 16.7 ms on such drivers whatever the work.
- **Decision:**
  - **Split:** M7.7 is the overlay, the profiler and the trace, in
    nadir-debug and the facade; the GL timer queries, and the GPU row in
    the profiler, are M7.8 (sys, gfx, render, the facade), after M7.7.
  - **The matrix:** nadir-debug may depend on nadir-codec (layer 1, below
    it): `Profiler::trace_json` builds a `json::Value` and writes it with
    `json::to_string_compact`, and its tests parse it with `json::parse`.
  - **`dev` turns on `nadir-core/profile`**, from the facade's
    `[features]`: every development build records each system's scope and
    the engine's (`nadir::tick`, `nadir::frame_stages`, `nadir::debug_ui`,
    and in `App::run` `nadir::render`, `nadir::present`,
    `nadir::finish_loads`). Release builds record none.
  - **Frames:** `App::update` collects the scopes as it starts, so that a
    frame is one update and its drawing; with `dev` it pushes the last
    frame to the profiler with when it started, its length (to this
    frame's start) and the processor's work on it: the update, and in
    `App::run` the drawing and the hot reload, less the present.
  - **The ring:** `Profiler` keeps the last 300 frames, their records in
    one pool of 32,768 made at its first push, each frame's in one run of
    it; a frame that does not fit before the end starts at the start,
    dropping the oldest frames in its way. Pausing keeps the frames; the
    frame rate, over the last 60 frames, counts on.
  - **The graph** shows each frame's processor time, 0 to 33 ms, rather
    than its length, which the limiter and vsync hold at the frame's
    interval.
  - **The tree** orders a frame's scopes from the order they ended and
    their depths: each scope's descendants are the run of deeper ones just
    before it. Sorting by start time put a scope under the wrong parent
    when two started on one tick of the clock, as the review found: rare
    on Linux, common at Windows' 100 ns.
  - **The windows:** the facade's own, hidden at start, before the
    game's: `Stats##nadir::stats` on F1 and `Profiler##nadir::profiler`
    on F3, each an ordinary debug window that drags and keeps its place.
  - **The trace** is Chrome trace event JSON: a `thread_name` event, then
    for each frame a complete event `frame` (`args`: `index`, `cpu_ms`)
    and its scopes', in the order they started, on `pid` 1 and `tid` 1, in
    whole microseconds from the oldest frame's start, each start and end
    rounded down. A first trace of the sandbox in fractional microseconds
    had 26 pairs of frames whose `ts + dur`, added in floating point, came
    out past the next frame's `ts`: a reader that rounds or truncates each
    to nanoseconds could nest one frame in the other. Rounding every
    instant down keeps nesting and order exact. "Write trace" writes it, from `App::run`, to
    `trace-<UTC time>.json` in the logs folder, beside `nadir.log`.
- **Consequences:**
  - `App::update` collects the scopes at its start rather than its end, in
    every build: a frame's records are those since the last frame
    started.
  - Development builds time two `Instant`s a system and a tick, and keep
    a pool of about 1.8 MB from their first frame.
  - Until the ring is full (300 frames), the profiler's graph grows the
    UI's buffers as it draws more lines; after that a frame of the open
    tools allocates nothing (a facade test).
  - The overlay counts draw calls as the world's and the UI's instanced
    draws, not the blit onto the window.
  - The overlay is a window that takes the mouse over it: a window with
    no title bar that lets the pointer through is still not built.
  - A game window on F1 or F3 shows with the engine's.
  - Traces from two writes in one second overwrite each other.
  - The trace's resolution is a microsecond, as the profiler's tree shows
    (0.001 ms): a scope shorter than that may be an instant, beside its
    parent if it falls on the parent's end.
  - nadir-debug from crates.io depends on nadir-codec.
- **Alternatives considered:**
  - All of M7.7 in one task across five crates (the user chose to split).
  - The facade turning the profiler's events into JSON and writing them,
    nadir-debug untouched: the parse test outside `cargo test -p
    nadir-debug` (the user chose the matrix edge). A JSON writer of
    nadir-debug's own: a second writer to keep.
  - A `profile` feature of its own on the facade and the sandbox (the
    user chose `dev`).
  - Collecting at the end of `App::update`, as before: a frame's drawing
    in the next frame's tree.
  - A fixed run of records for each of the 300 frames: a frame of many
    ticks, the one worth reading, cut short.
  - The frame's length in the graph: flat at the frame's interval under
    the limiter and vsync.
  - Fractional microseconds in the trace: nanoseconds kept, but frames
    that meet may overlap by one in a reader's arithmetic.
  - An overlay window with no chrome that takes no input: an addition to
    `Frame` the overlay does not need.
- **Revisit when:** M7.8 adds the GPU's timings; M7.11's console adds
  `profile dump [path]`; the scopes of other threads (the asset workers,
  the audio thread) are wanted; or the overlay should let the pointer
  through.

## ADR-0060 — M7.8 split in two: GPU timers in gfx and render (M7.8), the profiler's GPU row and track (M7.9); timers a device resource, `ResourceId` and `ResourceKind` `#[non_exhaustive]`, the renderer's ring read two renders later, and times past the wall clock dropped

- **Status:** Accepted: the user chose, on 2026-11-14, to split M7.8 in
  two, the timers (sys, gfx, render) and showing them (nadir-debug, the
  facade); the rest follows the spec and the roadmap's notes; ADR-0061
  shows the times in the profiler (M7.9)
- **Date:** 2026-11-14
- **Context:**
  - M7.8, split from M7.7 (ADR-0059), asks for the GL query
    declarations, a `Caps` flag and a query API in nadir-gfx, render
    timing each pass, and the profiler's GPU time and a GPU track in the
    trace: nadir-sys, nadir-gfx, nadir-render, nadir-debug and the facade,
    five crates, past CLAUDE.md's three.
  - GL 3.3 core has timer queries (`GL_TIME_ELAPSED`), but lets a driver
    give their counter 0 bits, whose results mean nothing. One query of
    the target runs at a time; a query's result asked for before the
    query has run, or while it runs, is `GL_INVALID_OPERATION`, and one
    asked for before it is available waits for the GPU. A query deleted
    while it runs runs on until a `glEndQuery`.
  - `ResourceId` and `ResourceKind` are public enums, not
    `#[non_exhaustive]`.
  - `FrameStats` is a public struct, not `#[non_exhaustive]`, built as a
    literal in the facade's tests (ADR-0023): a field more would break
    them, and the facade is outside this half.
  - The renderer draws two passes: the world into the virtual image, and
    the output (the blit, then the UI). A pass borrows the device, so a
    timer starts and stops between passes.
  - llvmpipe (Mesa 26.1.6, LLVM 20.1.2) gives the timer over a context's
    first drawing about 43,400 s, near 12 hours: in this session, a timer
    around the first frame's 64 blended layers gave 43,411 s, and an
    untimed frame first made every later timer right (5 µs to 21 ms). An
    empty span before the first drawing gave 1 ns, and the drawing after
    it hours again.
- **Decision:**
  - **Split:** M7.8 is the timers, in nadir-sys, nadir-gfx and
    nadir-render; M7.9 shows them, in nadir-debug and the facade, after
    M7.8.
  - **nadir-sys:** `GLuint64`; `GL_TIME_ELAPSED`, `GL_QUERY_COUNTER_BITS`,
    `GL_QUERY_RESULT` and `GL_QUERY_RESULT_AVAILABLE`; the function types
    of `glGenQueries`, `glDeleteQueries`, `glBeginQuery`, `glEndQuery`,
    `glGetQueryiv` (the counter's bits, for the flag),
    `glGetQueryObjectiv` and `glGetQueryObjectui64v`, from
    `GL/glcorearb.h` of libglvnd 1.7.0. The loader looks up 67
    functions.
  - **`Caps::timer_queries`:** whether `GL_TIME_ELAPSED`'s counter has
    any bits.
  - **Timers are a resource of the device,** named by a generational
    `TimerId`, as the others are:
    - `Device::create_timer`, `GfxError::Unsupported` (new) on a device
      without the flag;
    - `begin_timer(id)`, inside a frame and outside a pass, one running
      at a time (`FrameOrder` otherwise); starting a timer again drops its
      last result;
    - `end_timer()`, `FrameOrder` while none runs;
    - `timer_result(id) -> Option<Duration>`, which never waits: `None`
      for a timer that never ran or runs, and while GL says its result is
      not available; the result itself is asked of GL once, and kept;
    - `destroy`, which ends a running timer first;
    - `end_frame` while a timer runs stops it, and fails with
      `FrameOrder` without showing the frame.
  - **`ResourceId::Timer` and `ResourceKind::Timer`,** and both enums
    become `#[non_exhaustive]`: a break for a `match` on either with no
    `_` arm, as ADR-0038 has types become `#[non_exhaustive]` in the task
    that first adds to them. The release after 0.3.0 raises the version
    (ADR-0050).
  - **The renderer:** `Renderer::set_gpu_timing(on)`, off at first, and
    `gpu_timing()`; `Renderer::gpu_times() -> &[GpuTimes]`, the times the
    last `render` read back, oldest first; `GpuTimes { renders_ago, world,
    output }`, `#[non_exhaustive]`, with `total()`. `FrameStats` is
    unchanged.
  - **The ring:** four slots of two timers (world, output), made at each
    slot's first render. A render reads back the renders at least two
    before it, oldest first, a slot only once both its timers have
    results, and asks GL only up to its first timer without one. It then
    takes its own slot, render number mod 4, or goes untimed while that
    slot still waits. A slot waits only once its render ends: a render
    that fails is not waited for. Each pass's timer stops whether the pass
    fails or not. The times read are a `Vec` of four made with the ring.
  - **A time longer than the wall time since its render started** cannot
    be right, as the GPU did the work after the render started and before
    the result came: it is dropped, with a warning the first time.
- **Consequences:**
  - With timing on, a render makes four timer calls, and asks GL whether
    about two results are there and for them: no wait, and no allocation
    once the four slots are made. Off, nothing changes: no game turns it
    on until M7.9, under `dev`.
  - llvmpipe's reading of a context's first drawing is dropped, with one
    warning; a driver whose readings are all wrong shows no times.
  - The blit and the UI share the output's one time.
  - `GL_TIME_ELAPSED` gives lengths, not when: a GPU track in the trace
    (M7.9) places them, after the processor's `nadir::render` scope or
    one after another from the frame's start, or declares `glQueryCounter`
    with `GL_TIMESTAMP` to read where they began.
  - The renderer has no teardown: its eight timers last until the device
    drops, as its buffers do.
  - A `match` outside the workspace on `ResourceId` or `ResourceKind` with
    no `_` arm stops compiling.
- **Alternatives considered:**
  - All of M7.8 across five crates (the user chose the split).
  - The GPU times in `FrameStats`: a field more breaks the facade's test
    literal, so the facade would be a fourth crate; and `FrameStats` says
    what this frame drew, not one two renders back.
  - Timers without ids, a ring of the device's own: render's ring could
    then be tested only on a GPU, and Metal's counter samples fit ids as
    well.
  - A timer begun by `begin_pass` and ended as the `Pass` drops: a drop
    cannot return an error.
  - Reading a render's times as soon as they are there: a latency that
    changes from render to render, where the spec and M7.7's note give
    two.
  - Three slots: a GPU one render behind would leave a render in three
    untimed.
  - Timers past their bound kept: a 12-hour frame in M7.9's graph and
    trace, on CI's renderer.
  - An untimed drawing made by `Device::new`, to get past llvmpipe's
    first: work in every device for one driver's mistake.
- **Revisit when:** M7.9 shows the times; M10.2's Metal backend times its
  passes (counter samples at stage boundaries, or a command buffer's
  `GPUStartTime` and `GPUEndTime`, which time the frame alone); a new pass
  in the renderer (debug draw, post) wants a timer of its own; or a Mesa
  release times a context's first drawing right.

## ADR-0061 — M7.9: the profiler's GPU time and the trace's GPU track; timing on in the main loop under `dev`, each time given to its frame by counting renders, a second graph on the processor's scale, and the passes placed one after another from the drawing's start

- **Status:** Accepted: the user accepted, on 2026-11-14, the choices
  as recorded: the GPU graph on the processor's scale, times given to
  their frames by counting renders, the passes placed from the
  drawing's start, no timing in `App::offscreen`, and `Ui::plot`
  drawing a value with no finite one beside it as a dot; the same day,
  at the user's request, the bounds on how early the GPU track's starts
  are were made exact: from the world pass's timer, for a frame placed
  after the frame before too, and less the trace's rounding
- **Date:** 2026-11-14
- **Context:**
  - M7.8 built the timers (ADR-0060): `Renderer::set_gpu_timing`, and
    `Renderer::gpu_times`, each `GpuTimes` read back two renders or more
    after its render, saying how many (`renders_ago`). M7.9 asks for the
    profiler's GPU time beside the processor's, the renderer's timing on
    under `dev`, and a GPU track in the trace.
  - The facade pushes a frame to the profiler as the next starts
    (ADR-0059), so a GPU time comes after its frame was pushed. A frame
    not drawn (a modal one, on Windows and macOS) is no render: renders
    and frames are counted apart.
  - `GL_TIME_ELAPSED` gives how long, not when the GPU did the work.
  - The profiler's window is 360 × 300 units at first; its graph is 60
    high, 0 to 33 ms, with the selected frame's tree under it.
  - Seen in this session: on a headless context (NVIDIA 595.104.02 and
    llvmpipe), under the 60 Hz limiter, the results came in pairs: every
    other render read back the two before it, three and two renders back,
    and the next none. In a window (llvmpipe, Intel UHD), two back.
- **Decision:**
  - **nadir-debug** (additions only):
    - `GpuTiming { submitted, world, output }`, `#[non_exhaustive]`, with
      `new` and `total`: when the processor started the frame's drawing,
      and the two passes' times;
    - `ProfiledFrame::gpu: Option<GpuTiming>`, a field more of a
      `#[non_exhaustive]` struct;
    - `Profiler::next_index`: the number the frame being run will get;
    - `Profiler::set_gpu(index, timing) -> bool`: for a frame it holds,
      and `false` for one dropped, pushed while paused, or not pushed.
  - **The window:** a second graph, "GPU ms", under the processor's, on
    the same scale (0 to 33 ms) and with the same frame selected; a frame
    without a GPU time is a gap. Hovering either says the frame, with its
    GPU time when it has one; clicking either selects. Under the selected
    frame's line: `GPU t ms: world w, output o`, or `no GPU time`; then
    the tree.
  - **The trace:** when a frame held has a GPU time, a second track,
    `tid` 2, named `gpu` by a `thread_name` event; for each frame with a
    time, an event `frame` (`args`: `index`, `gpu_ms`) over its passes,
    `world` then `output`. A frame's passes start at the later of when its
    drawing started and when the frame before on the track ended: a GPU
    doing one frame's work after another's. The lengths are measured; the
    starts an estimate. Taking the timers' times as exact, a frame's
    start is never before its drawing started, nor after the GPU started
    its world pass's timer: a frame placed from its drawing's start is
    early by at least the time until the renderer began timing its world
    pass, and one placed after the frame before by at least as much as
    that one, less up to a microsecond for the rounding. Instants are
    rounded down to microseconds as the rest of the trace is, so the
    passes meet and the track's frames never cross.
  - **`Ui::plot`** draws a value with no finite one beside it as a dot,
    not only a plot's one value: a frame with a GPU time between two
    without one would otherwise not show.
  - **The facade:** the main loop (`App::run`) turns the renderer's timing
    on under `dev` before its first frame. After each frame drawn,
    `DebugTools::rendered(submitted, gpu_times)` keeps, for the last 8
    renders by render number modulo 8, the frame each drew and when its
    drawing started, and gives each time read back to the frame its
    `renders_ago` points at; a time 8 or more renders back is dropped. A
    frame that fails to draw ends the loop, so the renderer's count and
    the facade's stay in step. `App::offscreen` does not time.
- **Consequences:**
  - `cargo dev` times every render (ADR-0060's four timer calls) and
    allocates nothing more once the ring is made: the facade's
    steady-frame test, through the main loop, passes with timing on.
  - The newest two or three frames have no GPU time yet; on llvmpipe, nor
    has the first (ADR-0060).
  - On the processor's scale, a GPU time under a millisecond is a line on
    the graph's floor: the numbers are in the labels, and the graph shows
    how far under the frame's budget the GPU is.
  - The GPU track's starts are an estimate, and early: a frame placed
    from its drawing's start begins before the renderer issued its passes
    (in `cargo dev`, the drawing started 10 to 72 µs before the
    `nadir::render` scope, which issues them), one placed after the frame
    before is early by at least as much as that one (less the rounding),
    and a driver that starts a frame's passes after the next frame's
    drawing begins shows them sooner still; a GPU-bound game shows the
    queue growing.
  - The profiler's tree starts lower, by the second graph and the GPU's
    line: its window scrolls sooner.
  - `App::offscreen`'s recordings have no GPU times.
- **Alternatives considered:**
  - Both times in one graph: `Ui::plot` draws one series, and a second is
    a change to the widget this does not need.
  - The GPU graph on a scale of its own (the largest time held): a line
    that fills its graph, but not to be compared with the processor's by
    eye, and a scale that changes as the frames go by.
  - Counting frames, not renders: after a modal frame, each time would go
    to the frame after its own.
  - Placing the passes after the frame's `nadir::render` scope: the
    profiler would look a scope up by the facade's name, and
    `App::offscreen` draws with none. From the frame's start: sooner
    still, by the frame's update. `glQueryCounter` with `GL_TIMESTAMP` would
    place them exactly: bindings and a device API more, in nadir-sys and
    nadir-gfx, three crates past this task's two.
  - Timing in `App::offscreen` too: recordings want no GPU times, and on
    llvmpipe each would log ADR-0060's warning.
  - Timing only while the profiler is open: its GPU graph would start
    empty each time it opens.
- **Revisit when:** M10.2's Metal backend gives its times (the facade
  counts one `gpu_times` read a render, by `renders_ago`); the renderer
  times a third pass; or a GPU capture (RenderDoc, Instruments) shows a
  frame's passes starting more than a frame later than the trace places
  them.

## ADR-0062 — M7.10: the inspector in nadir-debug, over nadir-ecs and nadir-scene; `World::entities_into`, `Registration::remove` and `Reflect::variants`; edits as values through `apply_value`; prefabs written beside the log

- **Status:** Accepted in part: on 2026-11-14 the user chose a listing of
  every entity alive in nadir-ecs (four crates: ecs, scene, debug and the
  facade), the prefabs written into a `prefabs` folder beside the log
  file, and a saved prefab leaving out `Transform` and `SaveId`; the rest
  is Proposed
- **Date:** 2026-11-14
- **Context:**
  - M7.10 asks for the entity list with a filter, component editors via
    `Reflect`, adding and removing a component, despawning, and "save as
    prefab", which writes JSONC (`docs/subsystems/debug-tools.md`); its
    test, a component edited through `Reflect` changing the world's
    value.
  - `World` could not list its entities, and a `Registration` could not
    remove its type's component (M4.2's note). `Reflect` has no way to a
    value's concrete type, and no list of an enum's variants but in the
    error `UnknownVariant`.
  - The facade reflects `Sprite`, `Collider` and `Animator` by hand as
    one value each (`ReflectKind::Primitive`), whose data is an object;
    `Sprite` and `Collider` apply only the members a value names.
  - A debug window runs after the frame stages with `&World`; commands it
    queues apply after the next tick or frame (ADR-0058). The running game
    knows its cooked folder (`Config::assets`), not the source `assets/`.
- **Decision:**
  - **nadir-ecs:** `World::entities_into(&mut Vec<Entity>)` empties the
    buffer and puts every entity alive in it, by slot number, keeping its
    allocation: nothing stays borrowed, so commands may spawn while the
    list is walked.
  - **nadir-scene** (additions only): `Registration::remove(commands,
    entity)`, as `Commands::remove` of the type; `Reflect::variants()`, a
    provided method, `&[]` by default, which `reflect_enum!` gives its
    enum's names and `reflect_newtype!` forwards.
  - **nadir-debug** depends on nadir-ecs and nadir-scene, as the matrix
    allows. `Inspector` (`new`, `selected`, `select`, `prefab_name`,
    `set_note`, `show(world, ui, cx) -> InspectorResponse`, `prefab(world,
    leave_out, cx) -> Option<String>`) and `InspectorResponse {
    save_prefab }`, `#[non_exhaustive]`:
    - **the list:** the filter, a field; its words each match an entity's
      number (`3v1`) or a component's name it has, ignoring case; a page
      of 16 rows, each a button of the number and the component names,
      `<` and `>` past 16;
    - **editing,** each value through its `Reflect` impl: a struct's
      fields are rows, a struct in one a node, a list's elements rows under
      a node, an option its value or `none`, an enum a combo of its
      `variants`, and anything else is edited as its data
      (`to_value`): a boolean a checkbox, a float a drag (0.1 a unit), a
      whole number (a `u64` past an `i64`, written as digits, too), a
      string or an asset path a text field applied on Enter or a press
      elsewhere and dropped on Escape or when its field was not drawn in
      the frame before (the UI's frames counted), a `Color` a color edit,
      as is a string that writes one (`#rrggbb`, `#rrggbbaa`) among the
      members of a value reflected whole, whose types its data does not
      say (by its type's name otherwise: a newtype of a `String` is text),
      a list of one to four numbers a row in a scope of its label's, an
      object's members rows under a node, a value's own members inline. A
      change is applied at once with `apply_value`: of a member, as an
      object naming it alone; of a list's element, as the whole list. One
      refused is
      not set, and the note says why, naming the component and the
      field (the context's path), as the log does with `warn!`: a window
      cuts a long note at its edge;
    - **structure** through the world's commands: "Despawn"; "Add" of a
      type the entity lacks, made from the JSONC typed in a field beside
      its combo, `{}` at first (an empty object, which a struct of defaults
      reads; `0` for a number's newtype, `[0, 0]` for a position's,
      `"Down"` for an enum, `{"texture": ...}` for a sprite); each node's
      "Remove";
    - **save as prefab:** a name the prefab reader takes
      (`nadir_codec::prefab::is_name`: lowercase letters, digits and `_`),
      at most 64 bytes, then `InspectorResponse::save_prefab`; the
      caller writes `prefab`'s text: a comment line, then `{"name",
      "components"}` of each registered component the entity has, in the
      registry's order, but those `leave_out` names.
  - **The facade,** under `dev`: the inspector on F2, `nadir::inspector`,
    first at (584, 8) to (944, 508). Its context is `loading_context` in
    `Scope::Level`, so a path typed for a handle loads in the level's
    scope. With it open, the selected entity is outlined, a world unit
    outside it, in front of every sprite (layer 255, `Fixed(u32::MAX)`),
    in amber, with the UI's white texel: its sprite as drawn (its place
    `alpha` of the way from the last tick's, a parent's chain as
    `extract_sprites` follows it, mirrored about its pivot, unrotated), or
    its collider's bounds, or a box 8 units wide at its place. "Save as prefab"
    writes `<name>.jsonc` into `prefabs` in the logs folder `App::run`
    names, leaving out `Transform` and `SaveId`, and says where in the note
    and the log; elsewhere, that prefabs are written only by `App::run`.
    A name whose file in a game's assets, `data/prefabs/<name>.jsonc`, is
    no asset path (`AssetPath::new`: a Windows device's, as `nul`) is not
    written, and the note says why.
- **Consequences:**
  - Every entity is listed, with or without a reflected component, and
    can be despawned; one with none shows no components.
  - A component open in the window builds its value every frame, which
    allocates, and so do the context's resources (`with_resource`) while
    the inspector is open: the stats overlay's allocations count them. A
    frame of the list alone grows nothing once its buffers have grown.
  - A component reflected whole is edited by its data's shape: a
    `Sprite`'s `texture` is a text field of its path, its `sort` the
    text `YSort`. Members the engine rewrites each frame (an animated
    sprite's texture and region) are rewritten after an edit.
  - An option that is `None`, a list's length, and a value the data
    writes as `null` cannot be changed in the window; a float shows three
    decimals and is dragged as an `f32`.
  - A saved prefab goes beside the log, not into the game's assets: it is
    copied into `assets/data/prefabs/` by hand, and a name already there
    is written over.
  - A component whose `to_value` warns (a handle the server does not
    know, a clip with no name) warns each frame its node is open.
  - "Add" needs the type's data shape for anything but a struct of
    defaults: the note says what the type expected (``expected an
    integer, found an object``). Added on 2026-11-14, after the check in
    `cargo dev` found "Add" from an empty object failing for every
    newtype and enum (`SaveId`, `Velocity`, `Facing`).
  - A review of the code and of the check's captures the same day found,
    all fixed with a test each: the rows of numbers of one scope sharing
    their unlabeled widgets, so a drag of a sprite's `pivot.x` moved its
    `size.x`; an edit kept while its window was closed, then written over
    a value the game had changed; `-` allowed in a prefab's name, which
    the prefab reader refuses; a `u64` past an `i64` that could not be
    typed back to a small number; a newtype of a `String` that wrote a
    color edited as a color; a Windows device's name written as a prefab.
- **Alternatives considered:**
  - Listing only the entities with a reflected component, from the
    registry's walks (three crates): an entity of the game's unregistered
    types alone could not be found or despawned.
  - `World::entities() -> impl Iterator`: it would hold the arena borrowed
    while the inspector queues commands, and `Commands::spawn` would panic.
  - `Reflect: Any`, to edit an `f32` or a `Vec2` in place with no value
    built: the values reflected whole (`Sprite`, `Collider`) need the data
    path anyway, and one path is less code.
  - The enum's variants from the error of applying an empty name: it
    leans on how a type fails, which a type written by hand need not share.
  - A drag for whole numbers: there is no integer drag past `i32`
    (M7.4), and a typed number is exact.
  - "Add" from a default value of each type (a `FromValue::empty`, zero
    for numbers, the first variant for an enum): a change to nadir-scene's
    trait, its macros and its built-in impls, and still no way to add a
    `Sprite`, `Collider` or `Animator`, which need data; typed data covers
    every type.
  - Writing the prefab into the source `assets/data/prefabs/`, where the
    cook and the hot reload would take it: the game knows only its cooked
    folder, and it could write over a prefab in the repository (the user's
    choice).
  - Keeping `Transform` and `SaveId` in a prefab: a spawn places the entity,
    and a save number shared by every spawn would break saves (M9.4).
- **Revisit when:** M9.4 adds the `saved` flag (a prefab may want only
  saved components); the debug UI gets rows called back only in view (the
  list could scroll instead of paging); a game needs to set an option, a
  list's length or a `null`; or the inspector's allocations get in the
  way of reading the stats overlay.

## ADR-0063 — M7.11: the console in nadir-debug, commands registered by usage and handed back to run; `log::since` in nadir-core, `AssetServer::reload_all` in nadir-assets; `timescale` scales each frame's length; `god` left to games

- **Status:** Accepted in part: on 2026-11-14 the user chose `god` left to
  games, the time scale built now for `timescale` (M7.12 adds its keys),
  and `AssetServer::reload_all` in nadir-assets, four crates in all (core,
  assets, debug and the facade); the rest is Proposed
- **Date:** 2026-11-14
- **Context:**
  - M7.11 asks for the command registry, history, completion, the log view
    and the initial commands (`docs/subsystems/debug-tools.md`: `help`,
    `schedule`, `spawn`, `tp`, `god`, `timescale`, `level`, `reload`,
    `profile dump`, `log level`, `quit`), with unit tests of parsing and
    completion; games register their own commands.
  - The engine has no health or damage for `god`; no time scale (M7.12's
    F7); no way to quit but closing the window; and no way to read the
    asset server's paths all at once. A debug window runs after the frame
    stages with `&World`; `load_level` needs `&mut World`.
  - The log's ring (`nadir_core::log`) is read only whole, by `tail`, which
    copies every record it gives: read each frame, the 1000 records would
    be 1000 allocations a frame, and no reader could tell new ones from old.
  - The engine's pixel font draws printable ASCII; other characters draw a
    box (ADR-0058).
- **Decision:**
  - **nadir-core:** `log::since(cursor, each) -> u64`: each record logged
    after the process's first `cursor` that the ring still holds, oldest
    first, and the count logged so far, the next cursor. The ring counts
    the records pushed. It allocates nothing; `each` runs with the log's
    lock held, so it must not log, nor call another `log` function.
  - **nadir-assets:** `AssetServer::reload_all() -> usize`, as `reload` of
    every path each storage holds, each type its own.
  - **nadir-debug:** `Console<C>`, `Args`, `ConsoleOut`, `ConsoleError`
    (`#[non_exhaustive]`), `CONSOLE_LINES` (1000) and `CONSOLE_HISTORY`
    (100):
    - a command is registered by its **usage**, whose first word is its
      name, and the caller's value `C`, which `run_line` and `show` hand
      back with its arguments for the caller to run: the console needs to
      know nothing of the world or the app. A usage's words after the name
      are words, values (`<x>`, `[x]` optional) or choices (`<a|b>`), from
      which the console checks a line before it runs (each word as typed,
      each choice one of its own, ignoring case and then spelled as the usage
      spells it, required ones there, no more than the usage has), and
      completes;
    - **lines** split at whitespace, double quotes grouping, `\"` and `\\`
      their only escapes, so a Windows path keeps its backslashes;
    - **completion** of the last word: names, then the usage's words and
      choices; one match whole with a space after it, several as far as
      they agree, then listed in the log;
    - **history** of 100 lines, a repeat kept once, Up and Down back to the
      line being typed;
    - **the log** of 1000 lines, strings reused: lines run (after `>`),
      what commands print, errors in red, records the caller adds, `WARN`
      amber and `ERROR` red;
    - **the window:** the newest lines that fit, bottom first, then the
      command line across the window (a crate-private whole-row text field),
      the rows sized whole so the window does not scroll once its size is
      settled, only the lines in view formatted; the command line takes the keyboard when the console is
      shown after a frame it was not, that frame's typing and keys not its;
      the wheel and PageUp and PageDown scroll the log, which holds its
      lines as more come, until a line is run, which brings it back to
      the newest;
    - **the input** ends a frame at a press of Enter, Tab, Up, Down, PageUp
      or PageDown, the keys a field leaves to its caller, so that each is
      handled in order with the typing: text after Enter goes to the next
      line, and Up then Enter runs the line recalled.
  - **The facade,** under `dev`: the console on the backtick
    (`Key::Grave`), `nadir::console`, first at (8, 316) to (944, 556),
    reading the log with `since` while it is open. The text a window's
    toggle types as it is pressed is fed to no debug field. `ConsoleCommand`
    (`fn(&World, &Args, &mut ConsoleOut) -> Result<(), ConsoleError>`) and
    `App::add_console_command(usage, help, command)`; a usage that starts
    with no name is logged as an error and not added. The engine's
    commands: `schedule`; `spawn <prefab> [x] [y]` (loaded into the
    library in `Scope::Level` if need be, spawned through commands at the
    place or where the camera looks); `tp <x> <y>` (each `Player`, its
    `PrevTransform` too); `timescale <scale>`, 0.25 to 4, which multiplies
    each frame's length before the fixed clock sees it; `level <name>`,
    loaded by `App::update` after the debug UI's frame; `reload`
    (`reload_all`); `profile dump [path]` (to the path, its folder made, or
    beside the log); `log level <target> <error|warn|info|debug|trace>`;
    `quit`, which ends `App::run`'s loop. `god` is the game's to add.
    Messages are ASCII ("2 times real time"), for the pixel font.
- **Consequences:**
  - A game adds a command with one line and a function, and gets its
    arguments checked and completed from its usage. Values (a prefab's, a
    level's, a target's name) do not complete: a spawn of a missing prefab
    says the library's error.
  - The time scale scales ticks, the frame's `dt`, tiles and clips alike,
    and works under a replay, whose ticks it plays faster or slower; the
    hitch clamp (250 ms) applies after it. It is kept in the debug tools,
    for M7.12's F7 to set.
  - A console spawn is not the level's: unloading the level leaves it, and
    its assets in `Scope::Level` go. A teleport and a spawn are not input,
    so a replay does not hold them (M4.7's note).
  - `level` runs after the frame's debug UI, so the new level shows from
    the next frame; its success is the log's `loaded the level` record.
  - `reload` reads files in `App::update` too, but only a drawn frame
    finishes them, and only `App::run`'s hot reload remakes the level.
  - Reading the log while the console is open takes the log's lock once a
    frame. Records that left the ring while it was closed are not shown.
  - A backtick cannot be typed into the command line, nor into any debug
    field: it toggles the console (ADR-0058). On a layout where that key is
    dead, its accent comes with the next key and is typed into the line.
  - A frame's caller keys come one a frame: a burst of them (a key held
    past its repeat rate on a slow frame) is handled over as many frames.
  - A review of the change the same day, a workflow of five reviewers and
    a skeptic for each finding, upheld 15 findings of 18, all minor, all
    fixed: text after Enter in one frame joined to the line run; a wheel
    turn that is not finite stopping the log's scroll for good; Tab and Up
    acting in the frame that opens the console; the backtick typed into
    another debug field as it toggles; `spawn rock 5` refused as missing
    an optional argument; a row's slack that could scroll the window;
    Tab's matches on one line, cut at the edge; and five claims of the
    docs, narrowed.
- **Alternatives considered:**
  - Commands as `fn(&mut Context)` stored in nadir-debug: a context
    borrowing the world, the schedule and the profiler cannot be named in
    a type the debug tools keep across frames; handing the command back
    keeps nadir-debug free of the facade's types.
  - Commands that check their own arguments: each would repeat the usage;
    a usage the console reads gives help, checks and completion from one
    string.
  - Reading the log with `tail` each frame: 1000 allocations a frame, and
    no way to tell which records are new.
  - A `GodMode` resource in the facade: nothing in the engine would read
    it (the user's choice).
  - Leaving `timescale` to M7.12: the console's command set would ship
    short of one, and M7.12 would build the same scale.
  - `reload` from the hot reload's watcher only: it does not see files
    changed while nothing watched them, nor a source that cannot tell.
- **Revisit when:** M7.12 adds F7 (the scale's range and keys); M9.1's game
  states change how levels load; a game needs completion of values (a
  completion hook in the console); or the history should outlive a run.

## ADR-0064 — M7.12: the debug drawing as the facade's sprites in a window of checkboxes on F4; the time controls as the time the clock is given; `CollisionWorld::hash_cells`

- **Status:** Accepted in part: on 2026-11-14 the user chose the overlays
  drawn as sprites in the facade (render's `DebugDrawList` left unbuilt),
  F4 as a window of checkboxes, the camera's overlay as its cross and view
  with the nav grid and paths left to M9.5, and a corner label for the
  time's state; the rest is Proposed. ADR-0069 adds the nav grid and the
  paths (M9.5)
- **Date:** 2026-11-14
- **Context:**
  - M7.12 asks for F4's overlays (colliders, triggers, the spatial hash's
    cells, a nav grid, the current paths, chunk bounds, camera bounds) and
    F5 to F7's time controls (pause, step a tick, scale 0.25 to 4), checked
    by hand in the sandbox (`docs/subsystems/debug-tools.md`, "Tools").
  - render's spec plans a `DebugDrawList` in `RenderFrame`, not built; the
    inspector's outline (ADR-0062) already draws sprites of the debug UI's
    white texel in the world's top layer. The hash's cells were private
    (M4.3's note). Pathfinding is M9.5's, and the engine has no camera
    limits.
  - The console's `timescale` (ADR-0063) already scales each frame's
    length before the fixed clock. A step must go through `App::update`,
    which takes a replay's next tick (M4.7's note); the clock's ticks and
    `alpha` give `RenderFrame::time`, which animated tiles and clips show
    (M4.5, M4.6).
- **Decision:**
  - **nadir-collision:** `CollisionWorld::hash_cells(each)`, each cell
    that holds colliders as the last rebuild left it, its rect and count,
    row by row, allocating nothing.
  - **The facade,** under `dev`, in `debug_ui/draw.rs` and
    `debug_ui/time.rs`:
    - a window of the engine's on F4, `nadir::debug_draw`, at (952, 8) to
      (1092, 128): a checkbox for each overlay, its name in its color;
      the ticked ones draw while it is open, collapsed or not; at first
      colliders, triggers and the tile grid;
    - the overlays (colliders, triggers, the collision grid's solid
      cells, the hash's cells and counts, tile layers' chunks, the
      camera's cross and view), drawn as sprites of the white texel, a
      virtual pixel wide, in layer 255 at `Fixed(u32::MAX)`, culled to the
      view, entities where the frame draws them; the hash's counts as
      world texts in the debug font;
    - F5 pause, F6 step a tick (pausing first; repeats step on), F7 and
      Shift+F7 the scale through 0.25, 0.5, 1, 2 and 4, wrapping, taken as
      the window's events come, before the clock; `DebugTools::game_time`
      gives the clock none while paused but a tick's length, rounded up to
      a nanosecond, for each step, and the scaled length otherwise;
    - a label at the screen's top-right while the time is not real, on a
      panel, `paused`, `paused, x0.5` or `time x2`; each change logged.
- **Consequences:**
  - Overlays are a virtual pixel wide at any zoom of the world, and drawn
    only in development builds; they show where the frame draws each
    entity, between its last two ticks, not where the collision world last
    held it (the hash's cells are the last rebuild's).
  - Pausing pauses ticks, tiles and clips alike, through the clock; sound
    plays on. A step from a pause keeps the frame's place between two
    ticks, so it shows the same blend of them; once in 50 million steps
    one would run two ticks.
  - The keys work while a debug field has the keyboard (they type
    nothing); the game's actions see them while no debug field has it, as
    they see the window toggles.
  - A review the same day, a workflow of four reviewers and a skeptic for
    each finding, upheld 9 of 14 findings, all minor, all fixed: an outline
    off the pixel grid drawn open or overlapping (now its corners are put
    on whole pixels first); a child's collider drawn a tick ahead of its
    root's sprite; boxes under two pixels thick drawing nothing; the label
    over a window's title strip at the screen's right (now under the
    windows); a change of scale while paused said to run; and four docs
    (the game's actions and the capture, a step's log level, and nadir-
    debug's, the architecture's and the game loop's "not built" lines).
  - A nav grid and the current paths wait for M9.5; render's
    `DebugDrawList` stays unbuilt until a need for lines a screen pixel
    wide, or debug drawing outside `dev`.
- **Alternatives considered:**
  - render's `DebugDrawList` now: a list type, a renderer pass and its
    tests in render, for lines that sprites already draw (the user's
    choice).
  - F4 toggling every overlay with no window: no way to choose what
    draws, and the hash's cells and chunks crowd the colliders.
  - A pause that skips `run_fixed`: tiles and clips would run on (M4.5's
    note), and a replay would not step.
  - A step of exactly one tick through a new `FixedClock` method: exact
    where the rounded tick is right but for 1 in 50 million steps, and a
    change to nadir-core for it.
  - The time's state only in the log: nothing on screen would say why the
    game stopped.
- **Revisit when:** M9.5 adds pathfinding (its overlays); camera limits
  exist; sound should pause with the game; or a game needs debug drawing
  in a release build.

## ADR-0065 — M8.1: gamepads on Linux read from evdev; `GamepadButton` by place with Xbox names in nadir-core; `GamepadId` never reused; events that add up to the state; face buttons by label for xpad, by place for Sony and Nintendo; `poll_gamepads` apart from `pump_events`, read regardless of focus

- **Status:** Accepted: the user accepted it as written on 2026-11-14; a
  real Xbox pad, wired and on `xpad`, was checked by hand on 2026-11-21
  and read as this record says (the roadmap's M8.1); its face buttons by
  place for Sony's and Nintendo's vendor ids alone are superseded by
  ADR-0074, which reads them by place for the PlayStation and Nintendo
  families, told by the pad's driver too
- **Date:** 2026-11-14
- **Context:**
  - M8.1 asks for Linux gamepads: the evdev declarations, detection with
    `EVIOCGBIT`, ranges with `EVIOCGABS`, reads that do not wait, `inotify`
    on `/dev/input` (`IN_CREATE` and `IN_ATTRIB`) and the `Gamepad*`
    events. The platform spec already names `Event::GamepadConnected`,
    `GamepadDisconnected`, `GamepadButton` and `GamepadAxis` ("-1..1 raw, no
    deadzone"), `Platform::poll_gamepads` and `gamepad_state`, and core's
    spec `GamepadButton` and `GamepadAxis` ("standard layout, Xbox
    naming"), none of them built (M1.2's note left them for their first
    user).
  - The kernel's `Documentation/input/gamepad.rst` reports the face
    buttons by place ("Regardless of the labels on the buttons"), and
    `hid-playstation` (□ `BTN_WEST`, △ `BTN_NORTH`) and `hid-nintendo` (A
    `BTN_EAST`, X `BTN_NORTH`) do. `xpad` reports `BTN_A`, `BTN_B`,
    `BTN_X`, `BTN_Y` by the Xbox labels, and `BTN_X` is `BTN_NORTH`
    (0x133): X, on the left, comes on the top button's code. An Xbox pad
    over Bluetooth through `hid-generic` numbers its buttons the same way.
    SDL reads 0x133 and 0x134 by place for Sony's vendor id and by label
    otherwise. (Read from the drivers' sources on GitHub, 2026-11-14.)
  - The Switch Pro Controller's ZL and ZR are buttons only (`BTN_TL2`,
    `BTN_TR2`); `hid-playstation` reports L2 and R2 both as `ABS_Z`/`ABS_RZ`
    and as buttons. An Xbox pad over Bluetooth, on `hid-generic` or
    `hid-microsoft` (which remaps no axis), has no `ABS_RX`/`ABS_RY`: its
    right stick is `ABS_Z`/`ABS_RZ` and its triggers `ABS_BRAKE` (left) and
    `ABS_GAS` (right), as SDL's database maps it.
  - On `EVIOCGKEY`, the kernel takes the key records still queued for the
    reader out of its queue (`__evdev_flush_queue`); `EVIOCGABS` does not.
    A reader's queue holds 128 records for a pad with eight axes, more than
    one read of 64.
  - Only `nadir-input` (M8.4) will read pads, with deadzones, bindings and
    an active device. It latches every change in order (its spec,
    "Edge latching"), and releases what is held on `Focused(false)`.
- **Decision:**
  - **nadir-core:** `GamepadButton` (15: `A`, `B`, `X`, `Y` as the bottom,
    right, left and top face buttons; the bumpers; `Back`, `Start`,
    `Guide`; the sticks' presses; the d-pad's four) and `GamepadAxis` (the
    sticks' X and Y, the two triggers), each with `ALL` and `index`;
    `GamepadAxis::is_trigger`.
  - **nadir-platform:** `GamepadId` (from 1 in the order pads connect,
    never given twice by one `Platform`; `from_raw`/`raw` for tests and
    replays) and `GamepadState` (`name`, `pressed`, `axis`); the four
    events; `Platform::poll_gamepads(out)`, apart from `pump_events`, and
    `Platform::gamepad_state(id)`.
  - **The events add up to the state:** a pad connects at rest, and what
    is held on it follows as events; unplugged, it is put back at rest by
    events before `GamepadDisconnected`. Only changes are reported.
  - **Values:** a stick's axis -1 to 1, +Y down, linear on each side of the
    middle of the driver's range rounded up (so -32768/0/32767 and
    0/128/255 give exactly -1/0/1); a trigger 0 to 1; a trigger that is
    only a button 0 or 1, used only where the pad has no analog trigger
    there; the d-pad's hat as its four buttons. No dead zone.
  - **Linux:** the face buttons by place for Sony's (0x054c) and
    Nintendo's (0x057e) vendor ids, by label for every other; the axes'
    roles by what the pad has (the right stick on `ABS_RX`/`ABS_RY` and
    triggers on `ABS_Z`/`ABS_RZ`, or, without `ABS_RX` and `ABS_RY`, the
    right stick on `ABS_Z`/`ABS_RZ` and triggers on `ABS_BRAKE`/`ABS_GAS`);
    the first poll opens the pads already there, `inotify` the ones that
    come, each node not open tried on `IN_CREATE` or `IN_ATTRIB`;
    `SYN_DROPPED` drops to the next `SYN_REPORT`, then the rest of that read
    and everything still queued, as libevdev does, and reads the state
    again; `ENODEV` is a pad unplugged; a gamepad the first poll cannot
    open, by sysfs, logs a hint about `uaccess` and the `input` group.
  - **nadir-sys:** the evdev structs (`input_event`, `input_id`,
    `input_absinfo`), codes and the requests used (`EVIOCGID`,
    `EVIOCGNAME(256)`, `EVIOCGKEY(KEY_CNT / 8)`, three `EVIOCGBIT`s, ten
    `EVIOCGABS`s) as constants; `ioctl`, `inotify_init1`,
    `inotify_add_watch`, `inotify_event`, `timeval`, the flags, `ENODEV`
    and `asm-generic/ioctl.h`'s direction and size fields. Files are
    opened, read and closed through `std`.
  - Pads are read whether or not the window has the focus. Windows and
    macOS report none until M8.2 and M8.3.
- **Consequences:**
  - A reader can build each pad's state from the events alone, and an
    unplugged pad leaves nothing held; `nadir-input` (M8.4) needs no
    special case for a disconnect.
  - A game whose loop does not call `poll_gamepads` hears no pad: the
    facade must call it each frame beside `pump_events` (M8.4).
  - `A` means the bottom button on every pad: a Nintendo pad's A is `B`
    here, and a prompt table (M8.4) must map places to each family's
    labels. A pad of another maker whose driver reports by place (an
    8BitDo in a mode other than Switch or X-input, say) gets X and Y
    swapped until its vendor id joins the two.
  - After a `SYN_DROPPED`, the state read again is the device's at the
    time of the read, and what happened during the overflow is lost: a tap
    made then may never be reported. No key record older than that state
    is applied after it; an axis record that comes between the drain and
    that axis's `EVIOCGABS` can replay just after it, before newer ones,
    which adds an edge but ends at the device's value.
  - Under Steam Input, a PlayStation or Switch pad comes twice: its own
    node, and the virtual Xbox pad Steam makes of it. Steam lists the ids
    to skip in `SDL_GAMECONTROLLER_IGNORE_DEVICES`, which nothing reads
    yet (M8.4's note).
  - A pad of another layout than the four above (a DirectInput pad's
    buttons on `hid-generic`, say, or `hid-steam`'s own pad, which a Steam
    Deck or Steam Controller shows while Steam is not running, with its
    left trackpad on `ABS_HAT0X`/`ABS_HAT0Y` and its triggers on
    `ABS_HAT2X`/`ABS_HAT2Y`) is read with the standard codes, which may be
    wrong for it: a mapping database is backlog.
  - Checked with virtual pads through `/dev/uinput` on 2026-11-14 (see the
    roadmap's M8.1); a real Xbox pad, DualSense and Switch Pro on Linux
    are still to be checked by hand.
  - A review the same day (four reviewers, a skeptic for each finding)
    upheld six of ten distinct findings, all fixed but the Steam one,
    which is recorded: a resync that applied the rest of its read after
    `EVIOCGKEY`, leaving a button stuck in 25 of 130 trials on a virtual
    pad (none since); an Xbox pad over Bluetooth's right stick read as its
    triggers; a stick of two values that never reached 1, whose property
    test failed for about 1 seed in 280 (500 cases, each of a chance of 1
    in 139,999: 81, 694 and 1271 among the first 1300); Steam's
    duplicates; and two docs (the platform spec's axis range, nadir-sys's
    own). A second, smaller round on the fixes found three statements of
    these docs to correct, and nothing in the code.
- **Alternatives considered:**
  - Gamepad events from `pump_events`: one call for both, but the spec
    names `poll_gamepads`, and a tool may want a window's events without
    opening the pads.
  - The face buttons by place for every driver, as `gamepad.rst` asks: an
    Xbox pad's X and Y would be swapped, `xpad` being the driver most
    players' pads use.
  - Deciding by the driver's name in sysfs (`xpad`, `playstation`,
    `nintendo`): an Xbox pad over Bluetooth on `hid-generic` reports by
    label too, which the vendor id covers and the driver's name does not.
  - No events at connect or disconnect for what is held: a reader would
    have to read `gamepad_state` at the right moment, which the events of
    a whole poll come after.
  - Holding pads at rest while the window lacks the focus, as SDL does by
    default: a choice for the input layer, which already handles focus
    loss for keys (M8.4).
  - After a resync, applying the rest of the read, or only dropping the
    rest of the read: older key records would be applied over the state,
    or newer ones lost from the kernel's queue by `EVIOCGKEY` while older
    axis records replay. Draining first leaves only records newer than the
    drain.
  - Fixed roles for `ABS_Z` and `ABS_RZ` (triggers): an Xbox pad over
    Bluetooth would have no right stick and triggers half pulled at rest.
  - libevdev or SDL: third-party code (ADR-0003, rule 1).
- **Revisit when:** a pad tested on Linux reports its face buttons or its
  axes otherwise than its vendor id and its axes here say; a game ships
  on Steam (the ignore list); a game needs pads in the
  background or held while unfocused; M8.2 or M8.3 cannot keep the events
  adding up to the state; or a pad has buttons beyond the 15 (paddles, a
  touchpad's click, Share) that a game binds.

## ADR-0066 — The crates go to 0.4.0

- **Status:** Accepted; its version, 0.4.0, is superseded by ADR-0095 (0.5.0)
- **Date:** 2026-11-14
- **Context:**
  - `v0.3.0` tags `33f37db`, the raise to 0.3.0 (ADR-0044). crates.io
    takes a version only once, and the tag ruleset keeps a pushed tag
    from being moved or deleted (ADR-0036).
  - 25 commits have landed on `main` since: audio (M6.1 to M6.3, M6.6 to
    M6.9), text and the UI pass (M7.1 to M7.3), the debug UI and its
    tools (M7.4 to M7.12), Linux gamepads (M8.1), and a raise of CI's
    actions with its merge.
  - Some of them break code built against 0.3.0, among them:
    `PlatformError` becomes `#[non_exhaustive]` (ADR-0047, which expected
    it in 0.3.0, but M6.3 came after the tag); a `Config` literal without
    `..` no longer compiles (ADR-0051); `Event` gains `Event::Text`, and
    is not `#[non_exhaustive]` (ADR-0057); and `ResourceId` and
    `ResourceKind` become `#[non_exhaustive]` (ADR-0060). Cargo takes any
    0.3.x as compatible with 0.3.0.
  - nadir-audio (ADR-0050) and nadir-debug (ADR-0058) lost
    `publish = false` after 0.3.0, so this release is the first to put
    them on crates.io: 15 crates, 2 of them new, which the token's
    `publish-new` must reach, and which crates.io takes at once, within
    its 5 new crates (`docs/05-release.md`).
  - `make release` refuses a `VERSION` other than `v` and HEAD's
    `[workspace.package]` version, and one `origin` already has; the
    workflow's gate refuses a tag other than that version. With the
    workspace at 0.3.0, no tag gets through either.
  - The user asked on 2026-11-14 for every crate at 0.4.0, to publish
    them to crates.io.
- **Decision:**
  - **Every crate goes to 0.4.0**, `[workspace.package]`'s version and
    each of the 14 in `[workspace.dependencies]`, with the 18 packages of
    `Cargo.lock`, as `cargo xtask crates` checks. The next release is
    `make release VERSION=v0.4.0`.
  - The 15 crates' READMEs, the repository's README, `AGENTS.md`'s
    status, the facade's crate docs, `docs/05-release.md` and the
    `Makefile`'s examples name 0.4 (`nadir_engine = "0.4"`, `v0.4.0`),
    and the cook's cache examples name nadir-cook 0.4.0.
    `docs/05-release.md` names 0.4.0 where it said "the release after
    0.3.0", for nadir-audio and nadir-debug.
  - The roadmap's notes, the earlier ADRs and the diagrams' "as of
    commit" lines keep the versions they name, and "the release after
    0.3.0", as history: that release is this one. The debug UI's golden text and its font
    test keep `Nadir 0.3`, a sample of glyphs, not the version, as
    changing it changes the golden image.
  - This supersedes only ADR-0044's version.
- **Consequences:**
  - Good: `v0.4.0` is a tag neither `origin` nor crates.io has, so
    `make release` and the gate take it once CI passes on its commit;
    code that asks for `0.3` takes none of the breaks above until it asks
    for `0.4`; and nadir-audio and nadir-debug start on crates.io at the
    others' version, which the facade requires (`^0.4.0`).
  - Bad: a game on 0.3 edits its `Cargo.toml` to move, even where nothing
    it uses changed; crates whose changes since 0.3.0 break nothing go to
    0.4.0 too, as the workspace keeps one version (ADR-0036); the 0.3
    line ends at 0.3.0; and nadir-audio and nadir-debug have no 0.1, 0.2
    or 0.3 on crates.io.
  - Follow-up, for a maintainer, before the tag: the crates.io token
    keeps `publish-new`, and its `nadir-*` pattern reaches nadir-audio and
    nadir-debug. crates.io must give both names to this account: if
    another account has one, the crates job fails at that crate, after
    cargo has published the crates it comes after.
- **Alternatives considered:**
  - 0.3.1: Cargo takes it as compatible with 0.3 and gives it to code that
    asks for `0.3` at its next `cargo update`, breaks and all; and the
    user asked for 0.4.0.
  - Leaving the version at 0.3.0: `make release` and the gate refuse every
    tag until it changes.
  - Only the crates that changed at 0.4.0, or nadir-audio and nadir-debug
    at a first version of their own: the workspace's one version
    (ADR-0036) and `cargo xtask crates` require all of them to agree.
- **Revisit when:**
  - the crates reach 1.0, when a break needs a major version;
  - the crates stop sharing one version;
  - or crates.io refuses nadir-audio's or nadir-debug's name.

## ADR-0067 — M9.1: game states in nadir-scene, made between ticks by the facade; Loading takes no tick and waits for drawn loads; Paused holds the world; a failed level ends the run with Error::Level

- **Status:** Accepted: the user chose its four open points on 2026-11-18
  (Paused, the loading, a failed load, the sandbox), and accepted it as
  written the same day. ADR-0143 adds a game's own modes inside `InGame`, and
  has the facade make a transition that enter or exit systems queue before the
  next tick.
- **Date:** 2026-11-18
- **Context:**
  - M9.1 asks for the `GameState` machine with on-enter, on-exit and run
    conditions, a loading screen, and level transitions that unload the
    previous level's asset scope; its acceptance is the scene spec's state
    tests (enter and exit order, no transition mid-tick).
  - The scene spec sketches `GameState { Boot, Loading(LevelId), MainMenu,
    InGame, Paused }` and a `StateMachine` resource with the queued
    transition; the ECS spec's run condition is `fn(&World) -> bool`, a
    function pointer, so it cannot hold a state.
  - `load_level` needs `&mut World`, which no system has; a headless
    `App::update` finishes no asset load (ADR-0030); a transition must
    finish at a tick the simulation decides, with or without a window, or
    a replay drifts (ADR-0025, M4.7's note); the release dialog for a
    missing texture was left to this loading state (ADR-0038), which
    should say a broken pack's error (M5.13's note, ADR-0041).
  - A frame system sees only the last tick's input edges, and the same
    again in a frame of none (`App::add_actions`), so a menu read in
    frames alone misses presses.
  - `nadir::animate` steps by `RenderFrame::time`, saturating.
  - The facade's `Error` was `Eq` and exhaustive; ADR-0038 made it
    `#[non_exhaustive]` in the task that first adds to it. `LevelError`
    holds `PrefabError` and `ReflectError`, which are only `PartialEq`, and
    is about 128 bytes.
- **Decision:**
  - **nadir-scene** (`state.rs`): `LevelId` (a level's name, a `String`);
    `GameState` as the spec has it, `Clone` and `Eq`, `Boot` its default,
    shown as `Loading(field)`; `StateKind`, its variant without the level,
    with `condition()`, a `RunCondition` per kind by a `match` of five
    functions; `StateMachine` (`new`, `state`, `is`, `queued`, `set`: a
    later `set` replaces the queued one); `Transition { from:
    Option<GameState>, to }`; and `StateSystems`, the enter and exit
    systems, `fn(&World, &Transition)`, by kind. `StateSystems::apply`
    makes at most one transition: the first call enters the start state
    from `None`; then it takes the queued one, dropping one to the state
    it is in; it runs the old kind's exits while the machine is still in
    it, applies their commands, moves the machine, runs the new kind's
    enters and applies theirs. A transition those systems queue waits for
    the next call.
  - **nadir-ecs:** `run_system(world, name, system, context)`, public, so
    that the enter and exit systems are named in borrow panics and timed,
    as the schedule's are.
  - **The facade:** every `App` has a `StateMachine` in `Boot` and keeps
    the `StateSystems`; `App::add_fixed_system_in`,
    `App::add_frame_system_in`, `App::on_enter` and `App::on_exit`; the
    prelude has `GameState`, `LevelId`, `StateKind`, `StateMachine` and
    `Transition`. `App::update` makes a transition as the frame starts,
    after each tick, and after the frame stages.
  - **Loading** (the user's choice, "streamed over frames"): no tick runs
    and the clock is not told the time; the frame stages run, with the
    frame's real `dt`; `nadir::extract_sprites` and `nadir::extract_level`
    do not run, so the game's frame systems of `StateKind::Loading` draw
    the screen on the clear color. Once a frame's stages have run in the
    state, the next frame's start calls `load_level`, which unloads the
    last level and `Scope::Level`; later frames wait until
    `AssetServer::has_pending` is false where the frames finish loads
    (`App::run` with a device, `App::offscreen`), and not at all
    elsewhere; then the engine queues `InGame` and makes it.
  - **A failed level** (the user's choice, "dialog, then the game ends"):
    a `LevelError`, or without `dev` a failed texture of the level (its
    tile sets', its atlases' pages, its entities' sprites, as a
    `LevelError::Load` of its path), is logged; the game stays in
    `Loading`, running no tick; `App::run` ends with the new
    `Error::Level { name, error: Box<LevelError> }`, which `fatal` logs and
    shows; `Offscreen::frame` returns it. With `dev` a failed texture
    shows its placeholder and the game plays. `Error` becomes
    `#[non_exhaustive]` and is no longer `Eq`; the `LevelError` is boxed
    to keep `Result<_, Error>` small (clippy's `result_large_err`).
  - **Paused** (the user's choice, "ticks run, world frozen"): the ticks
    come, latched and recorded; `nadir::movement`, `nadir::parent_offsets`
    and `nadir::triggers` run only when not paused; `nadir::snapshot`
    runs, so the drawn position does not swing with `alpha`; and
    `RenderFrame::time` leaves out the time spent paused (held at the last
    frame's, then going on from it), so animators and animated tiles stand
    still and resume without a jump. `nadir::animate` itself has no
    condition.
  - **The sandbox** (the user's choice) keeps `App::load_level` at its
    setup; M9.2 moves it onto the states with its menus.
- **Consequences:**
  - Good: a transition queued in a tick is made after it, and the loading
    takes no tick, so a replay meets the same states at the same ticks
    whether the loading took one frame or thirty; a game that uses no
    state stays in `Boot`, where everything runs as before (the
    determinism test's hashes are unchanged); the enter and exit order,
    and the tick that finishes in its state, are tested in nadir-scene
    (7 tests) and through `App::update` and `App::offscreen` in the facade
    (7 tests, 2 of them drawn on llvmpipe).
  - Bad: a transition queued by a frame system is made at a frame
    boundary, which a replay does not reproduce; a game whose systems
    should run in two kinds of state adds them twice, or writes its own
    condition and its own schedule; the console's `schedule` does not list
    the enter and exit systems (the main loop logs them at debug level);
    `load_level` blocks the frame it runs in (about 500 ms for the biggest
    level the budget allows), so the screen stands still meanwhile; the
    clear color during the loading is the game's or the last level's
    until the screen sets it; `Error` lost `Eq` and its exhaustiveness, a
    break; a frame of the leftover time of the frame that entered
    `Loading` runs after it, at most a frame's ticks.
  - Follow-up: M9.2 builds the main and pause menus on these states and
    moves the sandbox onto them; a level's music and camera bounds
    (ADR-0051) could start in the loading state.
- **Alternatives considered:**
  - Paused stopping the clock, as F5 does: frame systems would see the
    last tick's edges every frame, so a pause menu could not read presses.
  - Loading in one frame with `finish_all_loads`: simpler, but a still
    screen and a window that does not answer while it loads.
  - A failed level going back to `MainMenu` with the error in a resource:
    not fatal, but the release dialog was promised to this state
    (ADR-0038), and the game has no menu yet.
  - On-enter systems as run conditions ("entered this tick"): the exit and
    enter order would follow the stages, and none would run in `Loading`,
    which has no tick.
  - Boxed closures as run conditions, `in_state(GameState::InGame)`: a
    break of nadir-ecs's `RunCondition`; the five kinds fit function
    pointers.
  - `fn(&mut World)` for the enter and exit systems: unlike every other
    system, and unnamed in panics.
  - A game's own state enum, generic: the spec fixes one, and no game asks
    for another yet.
  - `Error::Level` holding the error's text, to keep `Eq`: it would lose
    the source chain.
- **Revisit when:**
  - a game needs a state the enum does not have, or a system in two kinds
    of state that it cannot add twice;
  - a level's `load_level` takes over the 500 ms level-load budget
    (M11.6), so the loading screen needs to load in steps;
  - a replay drifts at a transition, or M8.4 changes the replay format;
  - or M9.2's menus need frame-queued transitions to be reproduced in
    replays.

## ADR-0068 — M9.4: saves in nadir-scene, the file's bytes in nadir-codec; a CRC-32 over all after it; `SaveId` and the prefab an entity came from in nadir-scene; a load replaces every saved entity, all or nothing

- **Status:** Accepted: the user chose its two open points on 2026-11-18
  (the scope, scene-level saves with the facade left to M9.8; and spawns
  that record their prefab), and accepted it as written the same day;
  ADR-0112 has `ksav::read` refuse a payload's members out of the order
  `SaveData::to_value` writes them; ADR-0141 has the facade flush the save's
  folder too, once the file is renamed into place
- **Date:** 2026-11-18
- **Context:**
  - M9.4 asks for the `.ksav` format, an atomic write with a `.bak`, a
    CRC, migration scaffolding with a version 1 fixture and a fuzz target;
    its acceptance is the scene spec's save tests (a round trip, a damaged
    file that falls back to its backup, migrations from stored fixtures,
    the reader fuzzed).
  - The spec sketches a header (magic `KSAV`, a `u16` version, the game's
    version, a UTC time, the payload's CRC-32) and a KBJ payload of
    `globals` by resource name and `entities`, each an `id`, a `prefab` if
    any and its `components`; only entities with a `SaveId`, and only
    components registered as `saved`.
  - `xtask`, which runs the fuzz targets, may depend only on `core` and
    `codec`. `SaveId` was the facade's, and the world-level counter that
    gives them out was not built (ADR-0020, M4.4). Nothing recorded the
    prefab an entity was spawned of.
  - Reflecting an `Entity` needs the map between entities and their save
    ids in the context (ADR-0020). A load must know every saved entity's
    new `Entity` before it reads a value that holds one; `Commands::spawn`
    gives one at once.
  - The facade's `loading_context` borrows world resources (the clips,
    the collision layers), so a load cannot take `&mut World`.
- **Decision:**
  - **nadir-codec `ksav`:** version 1's file is a 24-byte header,
    `"KSAV" | version u16 | game_version_len u16 | crc32 u32 | saved_at
    i64 | payload_size u32`, then the game's version in UTF-8, then the
    payload's KBJ to the end of the file. `saved_at` is in seconds since
    1970 UTC. The CRC-32 covers every byte after it, the time and the game
    version as well as the payload. `header` checks the container,
    `parse` decodes the payload too (a KBJ error is `BadPayload`, at its
    byte in the file), `encode` writes, and `read` checks version 1's
    payload, `{"next_id", "globals", "entities"}`, into a `SaveData` of
    `SavedEntity`s: ids unique, as reflection writes a `u64` (a string of
    digits past an `i64`), prefabs' and types' names as prefab files have
    them. `next_id` is the counter's, which the spec's sketch lacked, so
    that an id is not given out again after its entity is gone. Errors are
    `CodecError::Ksav`, `KsavEncode` and `KsavData`.
  - **nadir-scene `save`:** `SaveId` (moved from the facade, which
    re-exports it as `nadir::SaveId`); `SpawnedFrom(String)`, which
    `PrefabLibrary::spawn` and `spawn_level` give each entity, not in the
    registry; `SaveIds`, the counter, a resource; `SaveIdMap`, which the
    context holds (`ReflectContext::with_save_ids`). An `Entity` is written
    as its id, `null` with a warning without one, `[index, generation]`
    for a hash without one; read through the map, `UnknownEntity` for an
    id the save lacks. `TypeRegistry::register_saved_component` and
    `register_saved_resource` mark what saves keep; `register_components`
    registers `SaveId` and `SpawnedFrom` with the world.
  - **`capture`** writes each entity with a `SaveId` by id, its
    `SpawnedFrom` as its `prefab`, its saved components in the registry's
    order (never `SaveId`), the saved resources the world has, and the
    counter (the largest id plus one without one): the same world gives
    the same bytes. Two entities of one id are `DuplicateId`.
  - **`restore`** spawns every saved entity anew through commands, puts the
    map in the context, makes every value (an entity of a prefab as
    `spawn` makes one, its saved components over the prefab's; one of none
    of its saved components alone), and only then despawns the entities
    that had a `SaveId`, gives the new ones their components, replaces the
    saved resources (the world must have them) and sets `SaveIds`. One that
    fails changes nothing but the entities it reserved, despawned with the
    commands. An unknown component or resource is an error, as in prefabs
    and levels; a game fixes up an old save's `SaveData` before restoring
    it.
  - **Files:** `write_file` encodes, reads its bytes back as `read_file`
    would, then writes `<slot>.tmp` and `sync_all`s it, renames the save
    to `<slot>.bak` and the new file to the save. `read_file` reads, checks
    the CRC, migrates and checks the payload, and on any failure of the
    file reads the backup, with a warning and `LoadedSave::from_backup`
    saying why; neither is `SaveError::Unreadable`.
  - **Migrations:** `Migration = fn(&mut Value)`, `MIGRATIONS` (none: index
    `i` turns version `i + 1` into `i + 2`, checked against
    `ksav::VERSION` at compile time), `migrate(payload, version, list)`.
    Version 1's fixture, `crates/scene/tests/saves/v1.ksav`, is written by
    a script of its own and never again; a test checks that today's writer
    writes it byte for byte while version 1 is the newest.
  - **The fuzz target** `ksav` reads each input and a copy with its header
    and CRC mended, and asserts one encoding of every save.
- **Consequences:**
  - Good: a save that would not read is never written; a crash at any
    step leaves the last save or its backup; a damaged byte anywhere
    after the CRC is caught; a level's scenery, without a `SaveId`, stays
    through a load, and a killed enemy that had one stays gone; what only
    a prefab gives, such as a sprite, is not saved and follows the prefab;
    the world hash does not change (`SpawnedFrom` is not registered).
  - Bad: every spawned entity carries its prefab's name, a `String`; a
    save's entities get new `Entity`s, so a component that holds one of an
    entity without a `SaveId` loses it (an `Option<Entity>` reads `None`);
    resources are replaced at once, the entities when the commands are
    applied; a component an entity of a prefab lost comes back from the
    prefab on a load, even of a saved type, as version 1 writes no
    removals; a game that removes a component type needs to fix up its old
    saves itself, as the engine has no migrations of a game's data; the
    renames are not followed by a sync of the folder, so a power cut just
    after one may lose the newest save, keeping the one before.
  - Follow-up, M9.8's (its note): the facade's `App` keeps a `SaveIds`,
    saves and loads a slot in the user data folder, marks its components
    saved (`Transform`, `Facing`, `Player`) or not (`Velocity`, `Sprite`,
    `Collider`, `Animator`), reflects `Parent`, and gives a level's
    entities ids that do not change between runs.
- **Alternatives considered:**
  - The CRC of the payload alone, as the sketch has it: a damaged time or
    game version would read.
  - The container in nadir-scene: the fuzz target could not reach it.
  - Loading into `&mut World`, or a plan applied after: the facade's
    contexts borrow the world, and commands already give an entity at once.
  - Applying a save onto the entities that have its ids: entities the save
    lacks would have to be found and despawned anyway, and a level's would
    keep values the save does not name.
  - Unknown components as warnings: a load that silently drops data; a
    game can drop them from `SaveData` itself.
  - Registered components saved unless marked transient: the spec says
    `saved`, and a sprite saved over its prefab's would stop following it.
  - Keeping `SaveId` in the facade and passing the map in: every caller
    would build it, and the counter would sit apart from the saves.
- **Revisit when:**
  - a version 2 of the payload is needed (add its migration and fixture);
  - a game ships an update that removes or reshapes a saved component;
  - a save takes over 100 ms to write or read, or over 1 MiB;
  - or M9.8 finds the facade needs `restore` to change.

## ADR-0069 — M9.5: A* with a budgeted request queue and string-pulling for an agent's box in nadir-collision; flow fields; the facade's `Navigation` served by `nadir::navigation` after the triggers, on a grid of its own if given one; F4's nav grid and paths; the sandbox's guards and pack

- **Status:** Accepted: the user chose its two open points on 2026-11-18
  (the scope, a path queue in the facade, `Navigation`, with F4's
  overlays, over the game keeping its own; and the sandbox's enemies,
  guards that patrol and chase and a pack on a flow field), and accepted
  it as written the same day
- **Date:** 2026-11-18
- **Context:**
  - M9.5 asks for A* with a budget and smoothing, flow fields, and sandbox
    enemies that chase and patrol; its acceptance is the collision spec's
    A* tests (optimal lengths on hand-made grids, no corner cutting, an
    unreachable goal giving `None` within budget) and a recorded A*
    benchmark on 256 × 256 with 30% obstacles.
  - The spec sketches A* on the tile grid, 8-connected with an octile
    heuristic, no corner cut through solid cells, a `BinaryHeap` with a
    reused node arena, smoothing by string-pulling with a grid line of
    sight; a budget of N expansions a tick spread across a request queue
    in a fixed order; and flow fields (a Dijkstra integration field and a
    direction field) recomputed when the goal moves to another cell, at
    most once every 10 ticks.
  - nadir-collision depends only on nadir-core. The F4 debug drawing of
    M7.12 left a nav grid and the current paths to this task (ADR-0064),
    which the facade can draw only if it holds the paths.
  - An agent's position is its feet, which rest on a wall's edge when it
    stands against one: the cell under them can be the wall's.
  - The sandbox's trees and rocks are colliders on open cells: a path or a
    flow field over the tiles alone leads an agent into them, and one that
    meets a collider head-on stops there.
- **Decision:**
  - **A\* (`Pathfinder`):**
    - Steps cost `STRAIGHT_COST`, 1,000, and `DIAGONAL_COST`, 1,414:
      thousandths of a cell, so lengths are exact integers and ties are
      decided the same way on every run. The heuristic is the octile
      distance in the same units, consistent with them. A path longer than
      4,294,967 cells is not found.
    - A step to a corner needs both cells beside it open. Paths cross only
      cells in the grid and not solid.
    - The open cells are a `BinaryHeap` of (estimate, heuristic, index):
      of two equal estimates, the one nearer the goal first, then the
      lower index. Stale entries are skipped, not removed.
    - The arena is three `u32`s a cell (cost, parent, a state stamped
      with the search's number), kept and grown to the largest grid, so a
      search clears nothing; the stamps restart before they overflow. A
      grid of `u32::MAX` cells or more has no paths. Once the arena and the
      heap fit the largest search yet, a search allocates nothing.
    - `find_cells` gives the cells and the length; `limit` caps the
      expansions, the goal's own counted; a limit of 0 finds nothing.
      `expansions` says how many the last search took.
  - **Smoothing (`Pathfinder::find`, `PathRequest`):**
    - A request is from and to points, with a `clearance`, the half size
      of the agent's box. An end whose cell is solid or outside the grid
      uses the open cell of the eight around it nearest the point.
    - `line_of_sight(grid, from, to, clearance)`: the box, moving from
      `from` to `to`, comes no nearer than `EPSILON` to a solid cell,
      edges and corners included. It walks the grid column by column, the
      rows the box covers in each, so its cost is the cells under the
      box's path. Its arithmetic is in `f64`, from the end nearer the grid,
      widened by a bound on its rounding: the same answer both ways, and
      far from the grid an error toward no sight.
    - String-pulling over the centers of all the path's cells, then the
      goal: from each point kept, the furthest of the next points it sees,
      one after another and no more than 16 cells away, is the next kept;
      a point that sees not even the next keeps it, so the cells' own steps
      are the fallback at either end. Smoothing then costs about 16 cells
      of line of sight a cell of the path.
  - **The queue (`PathQueue<K>`):**
    - Requests by key, `u64` by default. A new request for a key replaces
      its old one, which keeps its place in the queue; one being searched
      that asks for other ends goes to the back, to start again there. The
      last path found stays until the new one comes.
    - `update(grid)` searches in the queue's order, carrying one search
      over to the next update when the budget runs out, until none waits
      or the budget is spent: 1,024 expansions an update by default, about
      0.2 ms, and 65,536 a search. The update that ends a search smooths
      its path, which the budget does not count.
    - Each `TileGrid` edit (`set_solid`, `clear`) and each new grid takes a
      new stamp, which a copy keeps: a search under way whose grid's stamp
      or size changed starts again, as does a flow field's `update`.
    - Results keep their buffers, so a steady tick allocates nothing.
  - **Flow fields (`FlowField`):** a Dijkstra from the goal's cell (the
    open one nearest it) over A*'s steps, costs in A*'s units, then a
    direction toward the neighbor of least cost-through, the first of
    A*'s neighbor order on a tie. `update(grid, goal, tick)` computes it
    on its first call, for a grid of another size or place or with a cell
    set since, or when the goal is in another cell and `EVERY`, 10, ticks
    have passed since the last; `direction_at(point)` is a unit vector,
    zero at the goal and off the field.
  - **The facade:**
    - `Navigation`, a resource of a `PathQueue<Entity>`, inserted by
      `App::new`. Systems `request` paths; `path(entity)` gives the last.
      `set_grid(Some(grid))` gives it a grid of its own to search in place
      of the grid of `Collisions`: the level's with its props' cells solid.
    - `nadir::navigation`, an engine system in `PostMovement` after
      `nadir::triggers`, not run while paused: forgets the paths of
      entities despawned, then updates the queue on its own grid or the
      grid of `Collisions`. A path asked in a tick's `Gameplay` is searched
      in that tick, there for the next one's if the budget lasted.
    - F4 gains "Nav grid", a dot in each open cell in view of the grid
      paths cross, off at first, and "Paths", each found path's legs and a
      mark at the end of each, on at first.
    - The prelude gains `Navigation`, `PathRequest` and `PathResult`.
  - **The sandbox:**
    - The enemies' grid (`NavGrid`): the collision grid with the cells
      under its solid, unmoving colliders on the world's layer set solid
      (the trees and rocks), made again when the level's grid or props
      change; `Navigation` searches it, and the pack's fields cross it.
    - Three guards, the person tinted red, walk rounds of cells and chase
      the person when they see them within 112 px past no wall, tree or
      rock (a `segment` on the world's layer), running straight at them
      when the enemies' grid gives them room and along a path asked every
      half second when not, and give up 3 s after they last saw them. One
      that makes no progress for 40 ticks asks again, at most once every 40.
    - Five violet pack members wait in a den in the south-west, hunt the
      person down a flow field while they are in the south, each heading
      for the middle of the next cell the field leads to, and go home down
      another, walking through the people on the way so that the first home
      do not bar the den to the rest.
    - They stop 14 px from the person. Their colliders are on the people's
      layer; the person's still stop at the world's only.
- **Consequences:**
  - The collision spec's A* tests pass, against a Dijkstra oracle written
    apart from the crate, on 6 hand-made grids and 300 random ones.
  - A review the same day, a workflow of seven reviewers and a skeptic or
    two for each finding, upheld 34 findings (some found twice), all fixed:
    a request re-asked while searched that held up every other key; the
    unbudgeted, quadratic smoothing (a 4,096-cell corridor's took 267 ms);
    searches and fields carrying on over an edited or replaced grid, to
    paths through walls; smoothing that skipped the start's and the goal's
    cells and cut a corner; a far end's rounding in the line of sight; the
    pack and the guards pinned on the trees and rocks that paths did not
    see (29 of 76 sampled cells of the south pinned a pack member); a
    stuck guard asking every tick; allocation claims; and docs. A sweep of
    119 cells of the south now leaves no pack member pinned, and each
    member home.
  - Of 27 bugs planted after the first five, 15 passed the tests: the new
    tests catch 14 of them, and the 15th, a flow field blind to its grid's
    place, can no longer happen, a grid elsewhere being another grid with
    another stamp. Of 7 more planted to undo the review's fixes, they catch
    6; the 7th, the line of sight walking from either end, gives the same
    answers on every input tried.
  - `astar_256`: a corner-to-corner search across 256 × 256 cells, 30%
    solid, smoothed for a 10 × 6 box: 22,264 expansions and 156 points, a
    median of 5.3 ms (p95 5.6 ms) on an i7-11800H before the review, of
    which the search was 4.2 ms, about 190 ns an expansion, and the
    smoothing 1.1 ms; so the queue's default budget is 1,024 expansions,
    not the 4,096 first written. After the review, under a load average of
    5 to 12 from another program, 5.6 to 7.1 ms with smoothing and, in the
    same runs, 5.4 ms without.
  - A* walks cells: an agent wider than a cell does not fit every path it
    finds, and paths and flow fields see a grid's tiles only, so a game
    marks its props' cells in a grid of its own.
  - A search too long for one update starts again whenever its request
    changes, or its grid: a chaser must not ask every tick, and a grid
    edited every tick starves the searches under way.
  - The person walks through the enemies, so the sandbox's tour and its
    tests are unchanged; the sandbox's frames draw 8 sprites more.
- **Alternatives considered:**
  - The game keeping its own queue (the user's choice was the facade's):
    the engine could not draw the paths on F4.
  - Costs in `f32`: equal lengths summed in another order could differ by
    a rounding step, and tie-breaking would follow it.
  - Integer costs of 10 and 14: 14 is 1% off √2, enough to take a longer
    path on a long diagonal.
  - Smoothing as a line only: a box would clip a wall's corner on every
    shortcut, and slide along it.
  - Smoothing with the world's `segment`: it stops at colliders, which
    move, and needs a `CollisionWorld`; the grid alone is the same on
    every tick.
  - Counting smoothing in the budget, or spreading it over updates: more
    state for a cost the 16-cell leg already bounds.
  - A fingerprint of the grid's cells to tell an edit: a pass over every
    cell at each search's start; the stamp costs nothing.
  - A* across colliders too, or a nav grid the engine derives from the
    level's static colliders: the spec puts A* on the tile grid; a grid of
    the game's own, given to `Navigation`, does it for now (backlog).
  - Ends in solid cells refused: an agent standing against a wall to its
    south would get no path.
- **Revisit when:**
  - a game needs agents wider than a cell, or props that move;
  - the queue's default budget takes over 0.5 ms of a tick in the
    profiler, or a path's smoothing shows in it;
  - a level is over 4,096 × 4,096 cells (the arena's 12 bytes a cell);
  - or M9.8's enemies need more than paths to a point, such as fleeing.

## ADR-0070 — M12: the studio, a development GUI in jabbott.dev's style for assets, LDtk level editing, demo launching with diagnostics, and bug tickets; the core binary of a release

- **Status:** Accepted: the user asked for the studio on 2026-11-18 and
  chose its four open points that day (levels edited as LDtk projects in
  the studio; a milestone M12 after M11; the demo as a release build with
  a `diagnostics` feature; Saira and JetBrains Mono baked as bitmap
  fonts), and accepted it as written the same day; ADR-0097 keeps it
  built from Nadir's own code, and gives it Cargobay's IDE style in
  place of its look; ADR-0107 lets M12.1 start before M11 ends
- **Date:** 2026-11-18
- **Context:**
  - The user asked for a GUI in the style of jabbott.dev for asset
    management, level creation and launching the game as a demo to
    collect data on bugs: a logging system that can be customized, for
    runtime inconsistencies, potential bugs, broken hierarchy and other
    metrics; bug tickets with optional screenshots, put in a ticket
    folder; and the GUI as the core binary that ships in production
    beside the crates.
  - ADR-0012 keeps levels in LDtk and the engine to no editor of its own
    but the debug inspector and console; `docs/00-overview.md` makes a
    general-purpose editor a non-goal. The cook reads LDtk 1.5.3 projects.
  - A release ships `nadir-cook`, the sandbox and the crates (ADR-0036).
    M11 plans the game's signed packages.
  - The facade draws nadir-debug's UI only with `dev`, which a release
    build leaves out (`cargo xtask release-no-dev`). The engine draws
    bitmap fonts only (ADR-0010); a TrueType rasterizer is backlog.
  - jabbott.dev's stylesheet (`assets/css/style.css`, read on
    2026-11-18) is a dark theme: background `#0b0c0d`, panels `#14181a`,
    text `#eef2f3`, accents teal `#5ccbcb` and amber `#f2c200`, Saira and
    JetBrains Mono from Google Fonts (SIL OFL 1.1), capitals letter-spaced,
    corners cut at 10 px, bracket corners on panels.
- **Decision:**
  - **The studio** (`tools/studio`, package `nadir-studio`, layer 6), a
    milestone of its own, M12, after M11: the game ships as M11 plans, and
    M12.12 makes the studio the core binary of the releases after it.
  - **Built from the engine:** the facade's window, nadir-debug's UI, the
    codecs, no third-party crate. It runs the cook and the demo as
    processes, so it links neither the game nor the cook (which share its
    layer), and nothing it does leaves the machine.
  - **Look:** jabbott.dev's palette, motifs and type, as M12's preamble in
    the roadmap lists them, through a theme for nadir-debug's UI whose
    default is the present look. Saira and JetBrains Mono are baked as
    bitmap fonts with a BMFont-compatible tool, cooked as fonts are, their
    license beside them.
  - **Levels:** the studio edits LDtk projects (tile layers, the IntGrid,
    entities and their fields), writing back as read what it does not
    edit, so that LDtk still opens them; ADR-0012's "no custom level
    editor" gives way to this, and LDtk stays a way to edit them.
  - **The demo build:** a release build with a facade feature,
    `diagnostics`, apart from `dev`: checks the engine runs (runtime
    inconsistencies, broken hierarchy, assets, timing, audio, paths, and
    the game's own), each on or off at a level and category the studio
    sets while it runs, metrics, and the log, as records of a versioned
    format of our own on the child's stdout, bounded so the game never
    waits. A shipped game has neither `dev` nor `diagnostics`.
  - **Tickets:** a folder in the project, `tickets/<time>-<slug>/`, of a
    ticket file of a versioned format of our own, an optional screenshot
    the renderer reads back from the last frame, the session's records,
    and its replay.
- **Consequences:**
  - Seven tasks, M12.1, M12.4, M12.6, M12.8, M12.9, M12.11 and M12.12,
    with new parsers (the diagnostics records, the ticket file) and an
    LDtk writer, each with fixtures and a fuzz target as
    `.claude/rules/parsers.md` asks.
  - nadir-debug gains a theme, and a way to draw its UI in a release
    build, each needing its own design and ADR in M12.1.
  - The renderer gains a readback of the presented frame, and the facade
    a feature that the release checks must keep out of a shipped game.
  - The engine owns an editor's upkeep: LDtk's format moves under it, and
    each LDtk version supported is pinned and tested.
  - The fonts are third-party assets under the SIL OFL 1.1: not crates,
    but their license ships beside them and in the release's notices.
  - On Windows and macOS, launching a child process, its pipes and the
    packages need checks on those systems.
- **Alternatives considered:**
  - Launching LDtk from the studio, ADR-0012 unchanged: no editing in the
    studio, which the user asked for.
  - A level format of the studio's own, LDtk only imported: a new format,
    parser and migrations, and artists lose LDtk.
  - The studio before M11, which M11.1 would wait for: delays the first
    release.
  - The demo as the `dev` build: slower than what players run, and with
    tools a bug report does not need.
  - The engine's pixel font with the site's colors only: less like the
    site.
  - A third-party GUI crate (egui, iced): against the dependency policy.
- **Revisit when:**
  - LDtk ships a version whose files the writer cannot round-trip;
  - the studio needs the network (an upload of tickets), which the
    overview's scope (no networking) and the privacy review that the
    crash upload awaits would have to allow;
  - a TrueType rasterizer lands, and the fonts could be read as they are;
  - or a second game uses the studio and its project model must change.

## ADR-0071 — M9.6: crash reports from a panic hook that `App::run` sets; a report for every panic, the dialog only for one that ends `App::run`, after the window closes; `unseen.txt` told of on the next launch; `os_description` in nadir-platform; Windows and macOS's folder-opening prompt and OS versions moved to M1.5 and M1.6; the build hash left to M11.1

- **Status:** Accepted: the user chose its two open points on 2026-11-19
  (Windows and macOS's prompt that opens the folder, and their OS
  versions, moved to M1.5 and M1.6 over bindings written now and unrun;
  and the build hash left to M11.1's packaging over `cargo xtask dist`
  setting it now), and accepted it as written on 2026-11-20
- **Date:** 2026-11-19
- **Context:**
  - M9.6 asks for a panic-hook report (message, backtrace, version, OS,
    GPU string, log tail), the native error dialog, and an "open crash
    folder" prompt on the next launch; its acceptance is that a forced
    panic, `--debug-panic` in development builds, gives a complete
    report. `docs/05-release.md` puts reports in `crashes/<utc-timestamp>.txt`
    in the user data folder, with the last 200 log lines, and has
    `App::run` install the hook.
  - Unit tests make `App`s by the hundred and some panic on purpose
    (`should_panic`): a hook that `App::new` set would write their
    reports into the player's data folder. Tests never call `App::run`,
    which opens a window.
  - The engine survives some panics: the asset workers turn a decoder's
    into a failed load (`read_and_decode`), and the audio thread's ends
    only the sound (`docs/03-platforms.md`). On Windows a message box runs
    the thread's window messages while it is open, the game's window
    procedure among them.
  - On Linux the error dialog is a line on stderr, and the game starts no
    other program (M1.4), so it cannot open a folder. Windows and macOS
    have only an OK box (`MessageBoxW`, `NSAlert`) bound, and no call that
    gives the system's version.
  - Nothing sets a build hash yet: `docs/05-release.md` says xtask will
    pass it in an environment variable.
- **Decision:**
  - **The hook:** `App::run` sets it before anything else, once in a
    process (a later `run` changes only the game it reports), and keeps
    the hook set before it, which runs first: the standard one writes the
    panic to stderr. `App::new`, `App::update` and `App::offscreen` set
    none, so a panic in a game's setup, before `run`, gets no report.
  - **The report:** one for every panic, on any thread, written by the
    hook into a new file of `crashes` in the data folder, named after the
    UTC time to the second (`DateTime::file_stamp`), then `-2` and on to
    `-100` within the same second, never over another. It has the game and
    studio, the engine's version (`CARGO_PKG_VERSION`) and the build's
    hash (`option_env!("NADIR_BUILD_HASH")`, `unknown` without it), debug
    or release and `dev`, the time, the system (`os_description`), the
    GPU (the device's renderer, vendor, backend and version once it is
    made, or why there is none), the thread, the panic's place and
    message, `Backtrace::force_capture`, and the log's last 200 records
    (`log::tail`). The hook logs where it went; where the data folder is
    unknown or the write fails, the log gets the report itself, without the
    log's records: they are in the log already, and with them each report
    so logged would hold the one before, twice its size. A report written
    but not named in `unseen.txt` is still written, with a warning.
  - **The dialog:** `App::run` runs the rest inside
    `crash::run_reporting`, a `catch_unwind`; a panic that comes out of it
    has already closed the window by unwinding, and is then shown with
    `show_error_dialog`, naming this thread's last report, and unwinds on
    (`resume_unwind`, exit code 101 from `main`). A panic on another thread, or one caught on the main
    thread, gets its report and no dialog.
  - **The next launch:** the hook names each report in `crashes/unseen.txt`,
    oldest first. `App::run`, after opening the log file, reads it (its
    last 64 KiB, a line kept only if it names a `.txt` file in the folder
    that is still there), removes it, and tells the player, in the log and
    with `show_error_dialog`: the latest report's path, and how many there
    were. On Windows the message box first sets the process's DPI
    awareness, as the window's backend does, since this box comes before
    the window.
    A list that cannot be removed is told of again next time, with a
    warning.
  - **`nadir_platform::os_description`:** one line. On Linux, `PRETTY_NAME`
    from `/etc/os-release` (`/usr/lib/os-release` only when that is not
    there), read as a shell reads it, the kernel's version from
    `/proc/sys/kernel/osrelease` and the architecture, as `Pop!_OS 24.04 LTS
    (Linux 7.2.15-76070215-generic, x86_64)`; each file 64 KiB at most, each
    part 200 characters, control characters made spaces. On Windows and
    macOS, the system's name and the architecture.
  - **Windows and macOS (the user's choice):** for now the next launch
    shows the same OK box, naming the report; a box that offers to open
    the folder (`MB_YESNO` and `ShellExecuteW`, an `NSAlert` with two
    buttons and `NSWorkspace`) and the system's version (`RtlGetVersion`,
    `sysctlbyname("kern.osproductversion")`) are M1.5's and M1.6's, where
    they can be run.
  - **The hash (the user's choice):** M11.1's packaging sets
    `NADIR_BUILD_HASH`; until then every report says `build unknown`.
  - **The sandbox:** `--debug-panic`, taken only with `dev` (without it,
    the parser refuses the argument), panics in a tick system at tick 120,
    two seconds in; refused with `--headless` and `--capture`, which do not
    call `App::run`.
- **Consequences:**
  - Good: a report for each panic, whichever thread it was on, with the
    GPU and the log before it; no test writes one into the player's
    folder; the dialog comes after the window has gone, so no window
    message runs mid-panic; every OS reports and tells the player today,
    and Linux's part was checked end to end.
  - The hook's test runs in a child process (the test binary again, with
    `NADIR_CRASH_TEST_FOLDER` set), since a hook is the whole process's.
  - Bad: a panic that a game catches, or a worker's, still leaves a
    report and a notice at the next launch, which says the game crashed.
  - Bad: a panic while the logger's lock is held on the panicking thread
    (its `since` callback, say) deadlocks or aborts in the hook's
    `log::tail`; nothing in the engine panics there.
  - Bad: with `panic = "abort"` the report is written but no dialog
    shows until the next launch's.
  - Bad: reports are never removed, however many there are; of a list of
    more than about 2,600 unseen names, the oldest are not told of.
  - Review: one round, five reviewers (the hook, the files, the docs, the
    task and the platforms, and bugs planted in a copy) and a skeptic for
    each of 12 serious findings, upheld 7, all fixed: the log's copy of an
    unwritten report holding the log, which doubled with each (40 MB after
    14 panics in the reviewer's trial); the M11.4 note; nadir-core's README;
    the next launch's box before the window's DPI awareness on Windows; and
    three gaps in the tests (the failure path, the Linux description, the
    hook set before and a second install). Of the low ones, fixed too: a
    report called unwritten when only its line in the list failed, a long
    list cut at its newest end, `os-release`'s quoting, a test's file in the
    shared temporary folder, and the child test's backtrace setting.
  - Follow-up: M1.5 and M1.6 (the prompt that opens the folder, the OS
    version), M11.1 (`NADIR_BUILD_HASH`), M11.4 (minidumps beside the
    reports), M11.11 (telling players where the reports are).
- **Alternatives considered:**
  - The hook from `App::new`: covers a game's setup, but the tests' panics
    would write reports into the player's folder.
  - The dialog from the hook: it would show for panics the engine
    survives, and on Windows run the window's messages mid-panic.
  - The bindings for Windows and macOS now (the user's other option):
    written and compiled here, run nowhere until M1.5 and M1.6, and a
    fourth crate.
  - `xdg-open` for the folder on Linux: starts another program, against
    M1.4's rule.
  - Knowing a crash by comparing the reports' times with the last launch:
    needs the launch's time kept anyway, and a clock that moved misleads
    it.
  - `uname` for Linux's version: a new binding, and it gives no
    distribution.
- **Revisit when:**
  - a game needs its setup reported before `App::run`;
  - a player's crashes folder is found with more than 100 reports in it,
    or a player asks to clear them;
  - a game builds with `panic = "abort"`;
  - or the opt-in uploader of `docs/05-release.md` is taken up.

## ADR-0072 — The demo page gains an instructions page, a developer's guide at jabbott.dev/Nadir/instructions/, whose Rust programs are the engine's compiled examples

- **Status:** Accepted: the page, in the demo page's style, and a large
  Instructions button below the demo that opens it, which the user asked
  for on 2026-11-20; and its address, its article layout, and its
  programs taken from the engine's examples, which the user accepted on
  2026-11-21. ADR-0088 moves its template to
  `site/pages/instructions.html`, inside the site's shared layout, and adds
  a ninth example, `guide_saves`.
- **Date:** 2026-11-20
- **Context:**
  - The demo page (ADR-0029) shows what the engine draws and lists its
    features, but nothing on it says how to build a game with the engine.
    The user asked for a large Instructions button below the demo window,
    opening a page in the demo page's style with a detailed guide for
    developers.
  - The facade's README (`crates/engine/README.md`) describes the API most
    fully, and its two examples run as doctests (ADR-0039). Code copied by
    hand into a web page compiles once, then drifts with the API, and
    nothing would notice.
  - The page runs no script but jabbott.dev's and its own, and building it
    makes no network calls (ADR-0029).
- **Decision:**
  - `site/instructions/index.html` is a second template. `cargo xtask site`
    fills it with the same values as the demo page and writes it to
    `target/site/instructions/index.html`, which Pages serves at
    `https://jabbott.dev/Nadir/instructions/`.
    - It has jabbott.dev's article layout: an article (`.article`,
      `.prose`) and a sidebar of its contents and this build.
    - It has the demo page's header and footer.
    - Its head has a description, the canonical address, Open Graph and
      Twitter cards with the first scene's poster, and a JSON-LD
      `TechArticle` with its breadcrumbs.
    - It loads `nadir.css`, which gains the guide's few styles.
      jabbott.dev's `site.js` gives its code blocks their copy buttons.
  - Each Rust program on it is an example of the engine,
    `crates/engine/examples/guide_<name>.rs`. There are 8: hello, world,
    reflect, hero, text_and_sound, states, dev_tools, and update.
    - `xtask site` copies each into the template's `{{example_<name>}}`
      placeholder, escaped, without the comments it starts with.
    - `cargo test --workspace --all-features` and clippy build examples,
      so a change that breaks one fails CI.
    - `GUIDE_EXAMPLES` in `xtask/src/site.rs` lists them, and a test fails
      if it and the template disagree.
  - The engine's version comes from `nadir_engine`'s in `cargo metadata`.
    `{{engine_version}}` is `0.4.0`, and `{{engine_requirement}}` is
    `0.4`, what a game's `Cargo.toml` asks for. `llms.txt` gives the
    version too.
  - The demo page gets a large Instructions button below the demo, and
    `llms.txt` lists the new page.
- **Consequences:**
  - Good:
    - The guide's code compiles against the commit the page was built from.
    - Its version and build numbers follow the workspace.
    - It needs no new tool, dependency, or script.
  - Bad:
    - No test checks the guide's prose. An API change must update it by
      hand, as it must the README.
    - The engine's package carries 8 more examples, which crates.io gets
      with it.
    - CI builds the examples with every feature on. Without `dev`, they
      are built only by hand.
    - jabbott.dev's `sitemap.xml` and `llms.txt`, in that site's
      repository, don't list the new page until they are changed there.
    - The page depends on more of jabbott.dev's classes than the demo page
      does: `.article`, `.prose`, `.layout`, `.sidebar`, `.list-rows` and
      `.read-progress`.
- **Alternatives considered:**
  - The guide as a Markdown file in the repository, which the button opens
    on GitHub: GitHub would show it outside the site's style, which the
    user asked for.
  - Code written into the HTML by hand: it would drift with the API,
    unchecked.
  - A doctest that includes the guide's code from outside the crate:
    `include_str!` of a file outside the package breaks its crates.io
    package.
  - A package of its own for the examples, such as `games/guide`: one more
    package, with no gain over examples, which the engine's package already
    compiles.
  - The README's sections turned into the page: `xtask` would need a
    Markdown renderer.
- **Revisit when:** the API reaches 1.0 and the guide needs a version per
  release; a second guide page is wanted; or jabbott.dev renames its
  article classes.

## ADR-0073 — M8.4: pads bound to actions through the input crate's change log; any pad drives the bindings; radial deadzones on `Input`, and a press and a release point for a half of an axis bound to a button; pads held back while the window lacks the focus; the active device live, not latched; replays unchanged; prompts and pad families moved to M8.5

- **Status:** Accepted: the user chose, on 2026-11-21, to split prompts and
  pad families off into a new task, M8.5, and the design of the M8.4 they
  saw with that choice (pad bindings, deadzones of 0.2 and 0.95 and 0.1, a
  press point of 0.5 and a release point of 0.4, any pad driving the
  bindings, pads held at rest in the background, the active device from
  presses and motion but not the pointer, no replay format change); and
  the details below that the choice did not show (the codes, the value
  rules, the errors, the prelude), which the user accepted on
  2026-11-22.
- **Date:** 2026-11-21
- **Context:**
  - M8.4 asked for pad bindings, deadzones, the active device and a table
    of button prompts in `assets/data/`. A prompt table needs to know
    which family a pad is of (Xbox, PlayStation, Nintendo), which only
    the platform can tell, and a loader that can read the data file, which
    `nadir-input` (core and platform only) cannot. With them the task
    spread over five crates: input, the facade, the sandbox, the platform
    and the facade's data loading. `CLAUDE.md` calls a task over three
    probably mis-scoped.
  - M8.1 (ADR-0065) left these to the input layer: the deadzones, whether
    a game hears pads in the background, and the facade's call of
    `Platform::poll_gamepads`.
  - Latching (M3.1) works on a log of presses and releases of codes, so
    that a tap between two ticks is not lost, text mode and captures hide
    what is held, and replays are bit-identical. Analog input has no
    presses of its own.
  - Replays, format version 1, store a `Button`'s held and edges but not
    its value (1 while held), and an `i16` per `Axis1` and two per `Axis2`
    (ADR-0025). The determinism test's fixtures compare a live recording
    with `replay.nrpl` byte for byte.
  - M8.1's check with a wired Xbox pad found its left stick stopping at
    -0.97 up and -0.99 left.
- **Decision:**
  - **Scope:** M8.4 is `nadir-input`, the facade's polling and the
    sandbox. A new task, M8.5, takes the pad families
    (`GamepadState`'s, from the platform), the prompt table in
    `assets/data/` and its loading, and Steam's list of pads to skip,
    which needs the same vendor and product ids. M9.2's menus depend on
    M8.5.
  - **Bindings:** `Binding::PadButton(GamepadButton)`, for a `Button` or an
    `Axis1` held at 1; `Binding::PadAxis { axis, sign }`, half of an axis,
    for a `Button` or an `Axis1`, a trigger's negative half refused
    (`BindErrorKind::NoNegativeHalf`); `Binding::PadStick(Stick)`, for an
    `Axis2`. Each reads every connected pad as one: a button is down while
    any pad holds it, a half of an axis is the largest any pad gives, and
    a stick is the longest. The game is single-player (overview), so a pad
    of its own per player is left for when one is not.
  - **Codes:** a pad's button, each half of an axis past the press point,
    each half past its deadzone, and each stick out of its deadzone are
    codes in the log, from `0x140`, down while any pad has them down. So
    taps, several bindings of one action, text mode and the 1024-change
    bound work for pads as for keys, and a `ui_allowed` action hears Start
    in text mode. A stick's half is its direction's x or y after the
    radial deadzone, so a stick pushed up does not also press left.
  - **Deadzones** (`Deadzones`, on `Input`, `set_deadzones`): a stick's is
    radial, inner 0.2 and outer 0.95, the length between rescaled to 0..1;
    a trigger counts from 0.1, rescaled; a half of an axis bound to a
    `Button` presses at 0.5 and lets go below 0.4. `set_deadzones` refuses
    a set out of order or range with `InputError::Deadzones`, and
    re-reads every stick and trigger at once. The settings file (M9.3)
    will set them per player.
  - **Values:** a `Button` is 1 while held, as before. An `Axis1` is 1
    when a key or button holds it, down or tapped, and otherwise the
    largest of its halves of axes at the latch. An `Axis2` adds its
    sticks at the latch to its composites, no longer than 1. A stick or
    trigger moved and let go between two ticks is held for that tick, with
    a value of 0: its value is the one at the latch. `Axis1` values are
    rounded toward zero to the stored steps (`quantize1`), as directions
    are.
  - **The focus:** the platform reads pads in the background. On
    `Focused(false)`, the input releases the keys and the mouse as before,
    and holds the pads back from every action: what they hold then, and
    what is pressed while the window lacks the focus, stays hidden until
    let go, so getting the focus back presses nothing. This is SDL's
    default.
  - **The active device** (`Input::active_device`, `Device`): the keyboard
    and mouse after a key's or mouse button's press or a turn of the wheel,
    not after a pointer move; a pad after its button's press or its stick
    or trigger past its deadzone, while the window has the focus; the
    keyboard and mouse again when that pad disconnects. It is live, not
    latched, and replays do not hold it.
  - **Replays:** unchanged, at version 1. A pad's analog values reach them
    only through `Axis1` and `Axis2`, which version 1 stores; a `Button`
    stays 0 or 1. The determinism fixtures do not change.
  - **The facade:** its event source's `poll_gamepads`, after
    `pump_events`, once a frame; the prelude gains `GamepadButton`,
    `GamepadAxis`, `Stick` and `AxisSign`.
  - **API breaks:** `Binding` gains three variants, `BindErrorKind` one and
    `InputError` one; none of the three is `#[non_exhaustive]`, so a match
    on them stops compiling (M3.1's note: the point).
- **Consequences:**
  - A game binds a pad as it binds keys, and the sandbox walks with the
    left stick. Checked by hand on Linux on 2026-11-21 with a wired Xbox
    pad: a recording of 10,396 ticks, 742 of them moving at less than
    full length (as little as 0.013), replayed headless to the same world
    hash.
  - Pads on Windows and macOS need only M8.2 and M8.3: the input layer
    reads the platform's events, whatever system they come from.
  - Within a frame, the window's events come before the pads': a key and a
    pad's button pressed in one frame keep each device's own order, not
    the order between them.
  - A game cannot yet show "A" or "✕" by family (M8.5), nor tell one
    player's pad from another's.
  - Codes take a sixth word in `CodeSet`, a few bytes more in each
    `Devices` copy that latching makes per action.
- **Alternatives considered:**
  - All of M8.4 at once: five crates in one change, against `CLAUDE.md`'s
    rule; the user chose the split.
  - Analog values sampled at the latch only, with no codes: a tap between
    ticks would be lost, and text mode, captures and the focus would need
    rules of their own for pads.
  - One threshold for a half of an axis bound to a button, its deadzone:
    a stick pushed up, a little to the side, would press left too, and a
    value at the threshold would flicker. A press point of 0.5 and a
    release point below it is Unity's default.
  - Analog values for a `Button`: replay format version 2 and a reader for
    version 1, and the determinism fixtures blessed again (M8.4's note from
    M4.7); an `Axis1` gives the same value without them.
  - Hearing pads in the background: a game in the background would react
    to a pad used for another program.
  - The pointer's moves switching to the keyboard and mouse: a nudge of
    the mouse on the desk would flip the prompts while the player holds a
    pad.
  - A trigger's negative half bound and never moving: a binding that can
    never fire is a mistake to report, not to keep.
- **Revisit when:** a game has two players at once (a pad of its own per
  player); a pad's half of an axis needs another press point than every
  other's; a game must hear pads in the background; or a game needs an
  analog value from a `Button` action.

## ADR-0074 — M8.5: a pad's family from its Linux driver, then its vendor id; face buttons by place for the PlayStation and Nintendo families; Steam's lists and virtual pad skipped as SDL skips them; the facade's `Gamepads` resource and `ButtonPrompts` asset

- **Status:** Accepted: the user chose, on 2026-11-22, three things put to
  them with the family's rule from the driver, then the vendor id: the face
  buttons read by place for the PlayStation and Nintendo families, however
  told (amending ADR-0065); Steam's virtual pad skipped as SDL skips it; and
  a prompt table, `data/input/prompts.kbj` loaded as an asset, with labels
  for the triggers and the sticks as well as the 15 buttons; and the
  details below that the choices did not show (the drivers named,
  `GamepadFamily`'s place and shape, the `Gamepads` resource and how the
  loop keeps it, the table's strictness and labels, the 64 KiB bound on a
  list file, and `nadir-codec` as a regular dependency of the facade),
  which the user accepted as written the same day.
- **Date:** 2026-11-22
- **Context:**
  - M8.5 asks for a pad's family (Xbox, PlayStation, Nintendo, other) in
    `GamepadState`, from its vendor id and, on Linux, its driver; the facade
    keeping each connected pad's family for the game; a prompt table per
    family in `assets/data/`, cooked and loaded; and, on Linux, skipping the
    pads Steam lists. ADR-0073 split it off M8.4.
  - A `GamepadButton` names a place (ADR-0065): `A` is the bottom face
    button on every pad, which a Nintendo pad labels B.
  - Vendor ids alone miss many pads. M8.1's wired pad is PDP's
    (`0e6f:0303`) on `xpad`. On this machine's kernel (7.2), the modules'
    aliases show that `hid-nintendo` also takes Hori's pads (`0x0f0d`) and
    `hid-sony` several other makers' devices (Logitech, Mad Catz, PDP,
    RedOctane, Harmonix and more), and `xpad`'s source lists over fifty
    other makers' vendor ids (read on GitHub, 2026-11-22). A device's driver
    is the link `/sys/class/input/eventN/device/device/driver`; for the wired
    pad it is `xpad`. The bare strings `playstation`, `sony`, `nintendo`
    and `microsoft` are in those drivers' modules, as their registered names
    would be; the kernel's sources for them could not be read that day (the
    site refused, too many requests).
  - ADR-0065 reads the face buttons by place for Sony's and Nintendo's
    vendor ids only, so a Hori pad on `hid-nintendo`, which reports by
    place, gets X and Y swapped, and its prompts, by family, would name the
    wrong button.
  - Steam reads a PlayStation or Switch pad itself and gives the game a
    virtual Xbox pad for it, leaving the real node open. SDL's source
    (read on GitHub, 2026-11-22: SDL2's `SDL_gamecontroller.c`, SDL3's
    `SDL_joystick.c` and `usb_ids.h`) skips:
    - the pads listed in `SDL_GAMECONTROLLER_IGNORE_DEVICES`, or, where
      `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT` gives any pair, every pad
      it does not list;
    - Steam's virtual pad, `0x28de/0x11ff`, unless
      `SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD` is true, before
      either list.
    It reads a list by finding each `0x` and reading a number after it with
    `strtol`, cast to 16 bits, two numbers to a pair, and reads the list
    from a file for a value of `@` and a path.
  - The facade's loop has the platform; `App::update` does not. A data
    file's meaning is checked where the game loads it (the cook's data job),
    and the facade read KBJ only in `dev` builds.
- **Decision:**
  - **nadir-platform:** `GamepadFamily` (`Xbox`, `PlayStation`, `Nintendo`,
    `Other`; `#[non_exhaustive]`, with `ALL`, `index` and `name`) and
    `GamepadState::family`. On Linux:
    - The family is the driver's, if it is `xpad` or `microsoft` (Xbox),
      `playstation` or `sony` (PlayStation), or `nintendo` (Nintendo);
      otherwise the vendor id's: Microsoft's `0x045e`, Sony's `0x054c`,
      Nintendo's `0x057e`, or `Other`. Valve's pads, the Steam Deck's and
      Steam's virtual pad, are `Other`.
    - The face buttons are read by place for the PlayStation and Nintendo
      families, and by label for the others. For Sony's and Nintendo's
      vendor ids nothing changes.
    - The three variables are read once, as the gamepads start, as SDL
      reads them: each `0x` and its hexadecimal digits a number, its low
      16 bits kept after a number past a 64-bit `long` becomes the largest
      that is not, `0x` with no digit 0, a vendor id with no product id
      after it dropped; `@` and a path read from the file, at most 64 KiB,
      a longer file or one that cannot be read giving no pair and a
      warning; true unless empty, starting with `0`, or `false` in any
      case.
    - A pad skipped is logged and gets no id, and nothing is reported of it.
      The connection's log line names its driver and family.
  - **The facade:** the resource `Gamepads` (each connected pad's id and
    family, in the order they connected; `family`, `iter`), kept by
    `App::run`'s loop after each poll, from its event source's
    `gamepad_family`, which asks the platform's `gamepad_state`. A pad gone
    again within the poll, whose family is no longer known, is left out.
    `App::update` does not change it.
  - **The table:** the asset `ButtonPrompts`, read from KBJ at
    `ButtonPrompts::PATH`, `data/input/prompts.kbj`, cooked from
    `assets/data/input/prompts.jsonc` by the data job. An object for each
    family, by `GamepadFamily::name`, holds `buttons` (each `GamepadButton`
    by its variant's spelling), `triggers` (`LeftTrigger`, `RightTrigger`)
    and `sticks` (`Left`, `Right`), each label a string. A missing family,
    part or label, a name it does not know, or a label that is not a string
    fails the load as `AssetError::Invalid`, naming the place. `button`,
    `trigger` (`None` for a stick's axis) and `stick` give the labels.
  - The sandbox's table labels the Xbox family as the Xbox Series pad
    prints it (View, Menu), PlayStation as the DualSense does (✕, ○, □, △,
    Create, Options), Nintendo as the Switch Pro Controller does (its `A`
    labeled B, − and +, ZL and ZR), and `Other` with an Xbox pad's letters
    and the older Back, Start and Guide.
  - `nadir-codec` becomes a regular dependency of the facade, which the
    dependency matrix already allows ("all crates above"), not one for
    `dev` builds and tests alone.
  - `GamepadFamily`, `GamepadId`, `Gamepads` and `ButtonPrompts` are at
    the facade's root; the prelude gains `GamepadFamily`, `Gamepads` and
    `ButtonPrompts`.
- **Consequences:**
  - A game shows the prompt of the pad last used: `Input::active_device`,
    `Gamepads::family`, then `ButtonPrompts`. M9.2's menus can.
  - Checked by hand on 2026-11-22 with M8.1's wired pad: it connects as
    "Generic X-Box pad" (`0e6f:0303`, driver `xpad`), of the Xbox family,
    read by label; listed in `SDL_GAMECONTROLLER_IGNORE_DEVICES`, directly
    or in a file named with `@`, or left out of a non-empty
    `SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT`, it is skipped; listed in
    both, it is read.
  - A Hori pad on `hid-nintendo`, and another maker's device on
    `hid-sony`, now have their X and Y by place. Neither was tried on a real
    pad.
  - Under Steam, the game reads Steam's virtual pad, which is of the
    `Other` family, whatever pad it stands for: a DualSense played through
    Steam Input shows `Other`'s labels. Telling the real pad needs Steam's
    own interface (Steamworks), which the engine does not use.
  - A pad's family on Windows and macOS comes with their pads: XInput's
    are Xbox pads (M8.2), and GameController names a pad's kind (M8.3).
    `GamepadFamily::from_vendor` is shared.
  - A game that cooks no table, or a wrong one, gets the asset's failure,
    as for any asset; a game needs a table only if it shows prompts.
  - Release builds link `nadir-codec`'s code for KBJ, which the other
    crates they link (assets, render, audio, scene) already link.
- **Alternatives considered:**
  - The family from the vendor id alone, as the task's text could be read:
    the wired pad checked by hand, PDP's on `xpad`, would be `Other`.
  - The face buttons still by vendor id: the families' prompts and places
    would disagree on Hori's Switch pads (the user's choice).
  - Only the listed ids, not Steam's virtual pad: outside Steam, with
    Steam running, a game could hear one pad twice (the user's choice).
  - The family in `Event::GamepadConnected`: a breaking change of the
    platform's events, and of the input crate's match on them, for what one
    resource needs.
  - Keeping families in `App::update` from the events: it has no platform
    to ask, and would have to guess one.
  - A table of the 15 buttons only: a prompt for an action bound to a
    trigger or a stick would need a format change (the user's choice).
  - The table's reader in `nadir-codec`, fuzzed like the other cooked
    formats: the family is the platform's, which the codec cannot name, and
    the data job's rule puts a data file's meaning where the game loads it,
    as reflection does for prefabs; the KBJ beneath it is fuzzed.
  - A table built into the engine: the task puts it in `assets/data/`, so
    that a game's own labels, or a font without ✕, are the game's to set.
- **Revisit when:** a pad tested on Linux is of another family than its
  driver or vendor id says here, or reports its face buttons otherwise; a
  game ships through Steam (check that the virtual pad is read and the real
  one skipped); M8.2 or M8.3 cannot tell a pad's family; or a game needs a
  family the four do not cover, such as the Steam Deck's own labels.

## ADR-0075 — M20: Lua scripting for gameplay, run by an interpreter of our own in Rust (`nadir-script`) that ships inside the engine, before the first release; scripting is no longer a non-goal

- **Status:** Accepted: on 2026-11-22 the user decided that the engine
  uses Lua as its scripting language, with the interpreter included in the
  engine so that nobody has to install it, and chose an interpreter of our
  own over the reference C one, and a milestone before the release; the
  same day, the user accepted the design points under **Decision** that go
  beyond those choices (the parts of Lua left out, the limits, where a
  script's state lives, the crate's place in the layers) as written.
  Its Lua 5.4 and its interpreter written in `nadir-script` are
  superseded by ADR-0079: Lua 5.5, run by Lunite behind
  `nadir-script`. Its "no random hash seed" gives way to a seed the
  engine sets from the game's seed (ADR-0080), and its leaving out of
  finalizers and weak tables to ADR-0081, which keeps both. ADR-0082
  then makes the language Lunite's own, derived from Lua 5.5. Its
  place before the first release gives way to ADR-0105, on 2026-12-11:
  the first release ships without scripting, and M22 releases it.
- **Date:** 2026-11-22
- **Context:**
  - The user asked for Lua as the engine's scripting language, with its
    interpreter included in the engine, so that a game's developers and
    players install nothing.
  - `docs/00-overview.md` made scripting languages a non-goal ("Gameplay
    is Rust plus data files"), and its risk table names scripting as scope
    creep that needs an ADR.
  - The dependency policy (ADR-0002) counts vendored source code as a
    dependency, C included, and its approved set is empty. The reference
    interpreter (PUC-Rio Lua 5.4, in C, under the MIT license) would need a
    policy exception, a C compiler on every build machine and CI runner,
    and its C API bound in `nadir-sys` with `unsafe`.
  - Replays and the determinism test (ADR-0025) need a tick to give the
    same world from the same inputs. By default the reference interpreter
    seeds its string hashes from the time and an address, so the order in
    which `pairs` visits a table can change from run to run.
  - The engine's rules apply to scripts too: no `unsafe` outside three
    crates, no per-frame heap allocation in the hot paths, and a fuzz
    target for every parser of untrusted input. A mod may carry scripts,
    and a script is code.
- **Decision:**
  - **Lua 5.4, from an interpreter of our own.** A new crate,
    `nadir-script` (`crates/script`), in layer 2 with `core` as its only
    dependency, implements the Lua 5.4 language as its reference manual
    defines it, in safe Rust:
    - a lexer and a parser;
    - a compiler to a bytecode of our own (the instructions of a virtual
      machine, held in memory only: scripts ship as source and are
      compiled when loaded, so no bytecode is ever read from a file);
    - the virtual machine that runs it;
    - a garbage collector (which frees the tables, strings, and functions
      that nothing refers to any more) over arenas of its own (reused
      arrays of objects, found by generational handles);
    - a subset of the standard library.
    It ships in the game binary, so nothing is installed.
  - **Left out of Lua:** finalizers (`__gc`) and weak tables (`__mode`),
    since scripts hold no OS resources for a collector to free; the `io`,
    `os`, `package`, and `debug` libraries (but `debug.traceback`);
    `dofile`, `loadfile`, `string.dump`, and binary chunks. That way a
    script reaches only what the engine gives it. `require` loads the game's
    cooked scripts, and `print` writes to the engine's log. The spec,
    `docs/subsystems/script.md`, lists every difference from the manual.
  - **Deterministic:** no random hash seed, so the same program visits a
    table's keys in the same order in every run and on every system.
    `math.random` draws from a `Pcg32` (the engine's seeded generator) of
    the state's own, which the engine seeds. No script reads the clock,
    and `tostring` of a table or a function gives an id, not an address.
    Float functions such as `math.sin` fall under ADR-0025's rules for
    tick systems, as Rust's do.
  - **Bounded:** each state has a memory cap, and each call from the
    engine an instruction budget. Lua calls do not recurse on the Rust
    stack. A runaway loop, a deep recursion, or an allocation storm in a
    script is then a Lua error with a traceback, never a hang, a crash, or
    a stack overflow. The interpreter reuses its arenas, so a script that
    makes no new tables or strings allocates nothing from the system once
    warmed up.
  - **In the engine (the facade):**
    - Scripts are assets, `assets/scripts/**/*.lua`. The cook checks that
      each one compiles, and fails with its file, line, and column if not;
      it packs the source. `nadir-cook` gains `script` in its row of the
      dependency matrix.
    - A `Script` component runs an entity's hooks (`on_spawn`, `on_tick`,
      `on_event`, `on_despawn`: the functions of a script the engine calls
      at those moments) from an engine system in the tick's `Gameplay`
      stage.
    - Scripts read and write reflected components by field name, through
      nadir-scene's reflection; spawn prefabs and despawn through
      `Commands`; send and read events; read input actions; play sounds;
      query collision; and call the functions a game adds.
    - A script's state that must last lives in reflected components, not
      in Lua globals, so saves, the inspector, the world hash, and replays
      see it.
    - An error stops that entity's script and is logged with its
      traceback, and the game goes on.
  - **Dev tools:** scripts hot reload in `cargo dev`, the console gains a
    `lua` command, and the profiler shows the time of each script's hooks.
  - **Fuzzing:** `xtask` gains `script` in its row of the dependency
    matrix, for a fuzz target, `lua`, that compiles each input and runs
    what compiles under a small budget and memory cap.
  - **Place:** a milestone, M20, of eight tasks (then M13.1 to M13.8),
    after M9.8, the vertical slice's level. M11.1 (packaging) waits for
    M20.5, so the first release can be scripted. The backlog, then
    numbered as well, becomes M14+.
  - **Conformance:** tests of our own, written from the manual. Lua's own
    test suite (MIT) is not committed, as that would bring third-party
    code into the repository; whether to run it outside the repository as
    a check is decided with the user in the standard library's task (then
    M13.4).
- **Consequences:**
  - The largest subsystem yet: XL in the overview's scale (6,000 lines or
    more). It pushes goal 3's estimate (35,000 to 45,000 lines of Rust at
    M11) up, and the release waits for it.
  - Lua code that relies on what is left out, or on behavior the manual
    leaves to the implementation (the reference interpreter's `pairs`
    order, or the addresses `tostring` prints), behaves differently here.
    The spec lists the differences.
  - Speed: an interpreter in safe Rust, over arenas and handles, is likely
    slower than the reference C one. M20.5 measures the sandbox's scripts
    and proposes a scripting budget for the overview, for the user to set;
    M11.6 measures it on the min-spec machine with the others.
  - New untrusted input: scripts from mods are code. The defenses are the
    sandbox (no files, OS, or clock; bounded memory and time) and the
    fuzz target, and the security pass (M11.7) covers them.
  - New docs: the spec, the facade's scripting API, a guide example, and
    nadir-script's README for crates.io.
  - The studio's diagnostics (M12.8) can report script errors as one of
    their checks.
- **Alternatives considered:**
  - The reference C Lua 5.4, vendored and compiled into the engine: full
    compatibility and speed, but third-party C code against the
    dependency policy, a C compiler in every build, `unsafe` bindings, and
    a random hash seed to turn off for replays. The user chose our own.
  - A Lua crate written in Rust by others: a third-party crate, against
    the policy; none was evaluated.
  - A scripting language of our own: smaller to build, but the user asked
    for Lua, whose manual, books, editor support, and users already exist.
  - Data files only, as before: what the overview had; the user asked for
    scripting.
  - M20 after the studio (M12): the first release would ship without
    scripting. The user chose before the release.
- **Revisit when:**
  - the sandbox's scripts miss the scripting budget the user sets in M20.5,
    after optimization;
  - a game or a mod needs a part of Lua left out here (finalizers, weak
    tables, a library), or a feature of a Lua release after 5.4;
  - or the interpreter's tasks (then M13.1 to M13.4) take more than about
    eight engineer-weeks, when the reference C interpreter's case under the
    policy's criterion 1 (a build cost above four engineer-weeks, for a
    capability not central to the engine) would be weighed again.

## ADR-0076 — M9.2: the menu kit in the facade, read from the game's actions in ticks; rebinding capture on `Input` (`begin_rebind`); `WindowSize` and `VirtualResolution` in every build; `DisplaySettings` and `Quit`; the sandbox on the game states, with its menus and font

- **Status:** Accepted: the user chose four points on 2026-11-23: one task
  across nadir-input, the facade and the sandbox; the rebinding capture on
  nadir-input's `Input`, renamed from the spec's `begin_capture`; the menus
  reading the game's own actions in tick systems; and a Display page of
  fullscreen and vsync. The user accepted the rest, the agent's design, as
  written the same day.
- **Date:** 2026-11-23
- **Context:**
  - M9.2 asks for focusable buttons, sliders and toggles in the facade,
    with keyboard, mouse and gamepad navigation; the main menu, the pause
    menu and settings (display, audio, controls with rebinding); unit
    tests of the focus navigation; and, by hand, every menu fully usable
    with a gamepad alone and with a mouse alone.
  - `input.md` had the UI call `begin_capture(action, slot)` for a
    rebinding: the next non-modifier press becomes the binding, Escape
    cancels, and a conflict goes back to the UI. `Input` already has
    `set_capture` and `capture`, which hold devices back from the actions
    (ADR-0057), a different thing.
  - A frame system sees only the last tick's edges, and a transition
    queued from a frame is not reproduced by a replay (ADR-0067); the
    pointer is live and not in replays (ADR-0025).
  - `WindowSize` was a resource of `dev` only (ADR-0058, whose revisit
    trigger is this task); the virtual resolution was in `Config` alone.
  - The platform can enter and leave fullscreen and set the GL swap
    interval while the game runs; a game had no way to ask for either, nor
    to end `App::run` but by its window closing.
  - The sandbox loaded its field at setup and had no font; ADR-0067 left
    moving it onto `Boot` → `MainMenu` → `Loading("field")` → `InGame` ⇄
    `Paused` to this task, and ADR-0074 its prompts' table, whose
    PlayStation and Nintendo labels need ✕ ○ □ △ and −.
- **Decision:**
  - **nadir-input:** `Input::begin_rebind(kind)`, `rebound()`,
    `cancel_rebind()` and `is_rebinding()`, and the enum `Rebound` (`Bound`
    with the binding, or `Canceled`). The next press, among the events
    after the call, of any device: a key, a mouse button, a pad's button,
    or a half of a pad's axis reaching the press point; held before, it
    counts once let go and pressed again. For a `Button` or an `Axis1`, a
    key, mouse button, pad button or `PadAxis`; for an `Axis2`, a stick
    (`PadStick`), and no key or button. Escape cancels; Shift, Control,
    Alt and Super are passed over, and so is a press held back by a
    capture, or a pad's while the window lacks the focus. The press
    reaches the actions too. The rebinding takes no action and slot: the
    caller keeps them, and places the binding with `ActionMap::conflict`
    and `bind`.
  - **The facade's menu kit, `nadir::menu`:** immediate mode, in two
    systems. A tick system reads a `MenuInput` (`MenuInput::read`: the
    game's actions named by a `MenuActions<A>` (up, down, left, right,
    confirm, back, and a click bound to the left mouse button), latched as
    `Press`es, and the pointer in UI units) and lists a page's items on the
    `MenuPage` that `Menu::begin` gives: `title`, `text`, `space`,
    `button`, `binding` (a label and a value, acting as a button), `toggle`
    and `slider` (whole numbers, a step), each returning what the player
    did to it in the tick; a frame system draws the last tick's items with
    `Menu::draw`, into `RenderFrame::ui`, in a `MenuStyle` (a font, a white
    region of a texture for every box, `MenuColors`, the UI scale, the
    column's alignment, top, width, row height, gap and padding).
    - Up and down move the focus over the focusable items, wrapping
      around; held, a direction repeats after `REPEAT_DELAY` (24 ticks),
      then every `REPEAT_EVERY` (6). A direction in a page's first tick,
      before it has items, moves on from the first item as the tick ends.
    - Left and right step the focused slider or flip the focused toggle;
      confirm activates the focused button or binding row, or flips the
      toggle.
    - The mouse: the pointer focuses an item when it moves onto it, not
      where it rests; a click pressed and released on an item activates
      it; pressed on a slider and dragged, it sets the slider.
      `MenuInput::pointer_only` makes a menu of the mouse alone, whose
      focus is the item under the pointer; `MenuInput::quiet` a tick that
      acts on nothing.
    - Rows are a column at the left, middle or right of the UI; the draw is
      a backdrop over the UI unless clear, a panel, each row's box (the
      focused one in the focus color with an accent bar) and its text,
      which is not measured. No allocation once the menu has held as much.
  - **Resources of every build:** `WindowSize` (no longer `dev` only), set
    by `App::run` and `Offscreen::frame` as before; `VirtualResolution`,
    `Config::virtual_resolution` for systems to read; `DisplaySettings`
    (`fullscreen`, `vsync`), from the `Config`, which `App::run` applies
    after each frame that changed it, and into which it puts back a vsync
    the driver refused, with a warning; and `Quit`, whose `request` ends
    `App::run` after the frame. `App::update` and `App::offscreen` act on
    neither.
  - **The sandbox:** a pixel font, `assets/fonts/menu.fnt` and its page,
    and a 4 × 4 white image, written by `games/sandbox/make_font.py` from
    the debug font's ASCII glyphs and five symbols; nine actions in place
    of one (move, pause, the four directions, confirm, back, click, with
    the bindings `actions` gives), which changes its replays' header and
    ticks; the field on the game states, from `Boot` to the main menu in its
    window, and from `Loading("field")` in recordings, replays and
    captures (the capture runs the loading before its frames, so they are
    all play); the stress scenes in `InGame` from the start, with no menus.
    The person, the music's areas, the pond and the enemies spawn as the
    game enters from the loading, through commands, and despawn as it
    enters the main menu or the loading; the field's gameplay systems run
    in `InGame` alone. The menus: main (Play, Settings, Quit), pause
    (Resume, Settings, Main menu, Quit; the pause action and back resume),
    Settings, Display (fullscreen, vsync), Audio (each bus from 0 to 100 by
    10, applied over 50 ms) and Controls (the eleven gameplay bindings,
    each a row rebound by the next press; a taken key or button swaps with
    its row, or nothing changes if that row cannot take the old binding;
    keys of a composite take keys alone; a left click cancels, as Escape
    does; Defaults), each page with a Back button and a last line naming
    choose and back for the device last used, from `ButtonPrompts`. A Pause
    button at the top-right, for the mouse, shows while the pointer has
    moved in the last 3 s. The settings last for the session.
- **Consequences:**
  - Good: every page is usable with the keys, a pad or the mouse alone (the
    sandbox's tests drive each way through the game's frames; on Linux,
    the window was driven by synthetic X events and a uinput pad); keyboard
    and pad menus replay; the kit has 20 unit tests of its focus, widgets,
    layout and drawing; a steady menu frame allocates nothing (a `dev`
    test).
  - Bad: a click does not replay, as the pointer is not recorded; the kit
    measures no text; the controls page fills the screen at 480 × 270, so
    a game with more bindings needs scrolling, which the kit lacks; the
    sandbox's recordings from before are refused (another action set); the
    rebinding hears the live events alone; a game's actions for its menus
    share keys with its gameplay on purpose, and the sandbox looks for
    conflicts among its gameplay rows alone; a change of fullscreen by the
    window manager is not seen by `DisplaySettings`.
  - The settings are lost at the end of the game: M9.3's settings file
    keeps `DisplaySettings`, the bus volumes and the bindings.
  - The game UI sets no capture, so ADR-0058's combination of the two is
    still not needed.
- **Alternatives considered:**
  - The rebinding in the facade, fed the window's events: the press points
    of pads' axes repeated outside nadir-input. The spec's `begin_capture`
    name: beside `set_capture`, which means something else (the user chose
    `begin_rebind`).
  - The kit reading raw window events each frame: no actions to add, but
    frame-queued transitions that replays miss, and menu keys outside the
    action map and the settings file (the user chose the actions).
  - A retained menu, declared once with callbacks: systems keep no
    closures with state here, and immediate mode keeps a page's items next
    to what they do.
  - Drawing in the tick: `RenderFrame` is cleared before each frame's
    stages, and a frame may have no tick.
  - A frame-rate limit and a UI scale on the Display page (the user chose
    fullscreen and vsync).
  - The virtual resolution inside `WindowSize`: a break of its public
    tuple; or given in `MenuStyle`: a second copy for a game to keep.
  - Opening the pause menu by the keys and pad alone: a player with a mouse
    alone could not pause.
- **Revisit when:** a game's page has more rows than its screen holds (then
  scrolling); a game needs a menu clicked in a replay to replay (then the
  pointer in the replay format); M9.3's settings file loads these settings;
  a driver refuses a vsync change the platform cannot report beforehand;
  or a game's UI needs a capture beside the debug UI's.

## ADR-0077 — M9.3: the settings file, `settings.jsonc`, read by nadir-codec over the game's defaults, each setting falling back alone, and written back over the file it read; loaded and saved by `App::run` from the engine's resources; `Volumes` a resource the buses follow; `UiSettings`; names for nadir-core's keys and buttons

- **Status:** Accepted: the user chose four points on 2026-11-23: one
  task across the five crates it touches; version 1 holding, besides what
  the menus change (fullscreen, vsync, the bus volumes, the bindings), the
  UI scale, the pads' deadzones, the log's levels and a language; bindings
  written as objects; and saving automatic, from the engine comparing its
  resources after each frame. The user accepted the rest, the agent's
  design, as written the same day. ADR-0141 has a thread write the file
  while the game runs.
- **Date:** 2026-11-23
- **Context:**
  - M9.3 asks for `settings.jsonc` loaded, validated and saved, unknown
    keys preserved, invalid values falling back to defaults with a warning,
    a test for each fallback rule and a registered fuzz target. Its notes
    ask for the bus volumes (ADR-0048), the UI scale as a free scale from
    1/8 to 64 with a default from the window's scale factor (ADR-0055),
    which replaces the debug UI's rounded scale (ADR-0058), the bindings by
    action name (M3.1), and what the sandbox's menus change for the session
    (ADR-0076, whose revisit trigger is this task). `core.md` and
    `input.md` promised the log's levels and the deadzones from the file.
  - `xtask`, which runs the fuzzer, may depend on nadir-core and
    nadir-codec alone, so a fuzzed reader has to live in nadir-codec, as
    the prefab, level and save files' do. nadir-codec cannot see
    nadir-input's `Binding` or the facade's types.
  - nadir-core's `Key`, `MouseButton`, `GamepadButton` and `GamepadAxis`
    had no names to read back but their `Debug` text.
  - The facade had the display settings in `DisplaySettings`, the volumes
    in `Config` and the sandbox's `Menus`, the deadzones on `Input`, and
    the bindings in the game's `ActionMap`.
- **Decision:**
  - **The format, version 1** (`docs/subsystems/assets-and-codecs.md`,
    "Settings file reader and writer"): a JSONC object of `version`, and
    the sections `display` (`fullscreen`, `vsync`), `audio` (`music`,
    `sfx`, `ui`, `ambience`, whole percents from 0 to 100), `ui` (`scale`,
    `null` or 1/8 to 64; `language`, 1 to 35 ASCII letters, digits and
    `-`), `input` (`deadzones`, five numbers from 0 to 1; `bindings`, an
    array of at most 4 slots per action name) and `log` (`level`, and
    `targets` by module path, each a lowercase level's name). A binding is
    an object whose member says what it is: `key`, `mouse`, `keys` (four
    keys' names), `pad`, `pad_axis` with `sign` (`+` or `-`, which a
    trigger lacks), or `stick` (`Left` or `Right`).
  - **nadir-core:** `name` and `from_name` on the four input enums, the
    variants' names, case-sensitive; `Key`'s are made by the macro that
    declares it, so that the two cannot disagree.
  - **nadir-codec's `settings`:** `read(text, &defaults, limits)` starts
    from the game's defaults and takes each setting the file gives; a
    missing one keeps its default quietly, one of the wrong type or range
    keeps it with a `Warning` (`Invalid`), a slot that is not a binding
    keeps the default's slot, an action that is not an array of at most 4
    keeps its defaults, an unknown member is a warning (`Unknown`) and is
    kept in the source, as are the bindings of an action the defaults lack
    (`UnknownAction`), and a log target that is not a module path or lacks
    a level is left out (`LeftOut`). Refused whole: over 1 MiB, not JSONC,
    not an object, no whole `version` of 1 or more, or a newer version
    (`ErrorKind::NewerVersion`). `write(&settings, source)` writes over the
    tree read, each setting in place, a new one at the end of its object,
    every unknown member where it was; over 1 MiB with the source, it
    writes the settings alone. The deadzones' rules together, and which
    kinds of action a binding drives, are left to nadir-input. The
    module's mirror of a binding (`settings::Binding`, `Sign`, `Stick`)
    has nadir-input's six cases.
  - **The fuzz target `settings`:** reads each input over a game's
    defaults of two actions and asserts each setting in its range, the
    defaults' actions alone, no trigger's negative half, each target a
    module path, and the text written over the source read back as the
    same settings, with warnings only of members kept, and written again
    as the same text.
  - **The facade:** `App::run` reads the file from the game's config
    folder (`user_dirs`) before the window opens, and applies it to
    `Config`'s fullscreen, vsync and volumes, `DisplaySettings`, `Volumes`,
    `UiSettings`, `Input::set_deadzones`, the log (`set_level`,
    `set_target_level`), and the game's `ActionMap`, through a typed hook
    that `App::add_actions` keeps with the game's default map. A binding
    `ActionMap::bind` refuses keeps the slot's default, and deadzones that
    `set_deadzones` refuses keep theirs, each with a warning naming the
    file. After each frame of the loop, after `apply_display`, and after
    the frame that quits, it compares those resources and the map with what
    it last read or wrote, which allocates nothing, and on a change writes
    the whole file through a temporary file, synced and renamed over it. A
    file not there is the defaults, quietly; one that cannot be read, the
    defaults with a warning, kept as `settings.jsonc.bad` at the first
    write (not written over if that rename fails); a newer game's, the
    defaults, never written over, the run's changes lasting for the run. A
    failed write is a warning, tried again at the next change. The log's
    levels are written back as read: the console's `log` lasts for the
    run. `App::update` and `App::offscreen` never touch the file.
  - **`Volumes` is a resource**, from `Config::volumes`, and after the
    frame stages `App::update` moves each bus whose percent it changed to
    it, over 50 ms; `App::run` sets the buses at once from the file. A
    game may still call `Audio::set_bus_volume` for a fade of its own,
    which the file does not keep.
  - **`UiSettings`**, a new resource: `scale: Option<f32>` (the player's
    free UI scale, `None` for one from the window's scale factor) and
    `language: String` (`en` by default), which nothing in the engine reads
    yet. The debug UI draws at its scale where it has one, and otherwise at
    the window's scale factor rounded to a whole number, as before. The
    file writes a scale held to 1/8 to 64, NaN as 1, as the renderer holds
    a free scale; a percent above 100 as 100; and each `f32` as its
    shortest decimal (`0.2`, not `0.20000000298023224`).
  - **The sandbox:** its audio page sets the `Volumes` resource, and
    `Menus` keeps no volumes of its own; it saves nothing itself.
- **Consequences:**
  - Good: a player's display, audio, controls, UI scale, deadzones and
    log levels outlast the run, with no saving code in the game; each
    wrong value costs that value alone; a hand edit, a newer game's file
    and members of another tool's survive; the fuzz target reaches every
    rule of the reader and the writer's round trip. Tests: 20 unit tests
    and 4 of the hand-written vectors in nadir-codec, a test of the names
    in nadir-core, 12 of the facade's rules (one more with `dev`, that a
    frame with no change allocates nothing), one of the loop writing after
    the changing frame and the quitting one, one of a bus following
    `Volumes`, and one of the debug UI taking the player's scale. On Linux,
    the sandbox read a hand-edited file with three warnings, and wrote the
    music's change from its audio page through synthetic X key events,
    keeping the unknown member and the edited binding; the next run warned
    of the unknown member alone.
  - Bad: comments in the file are lost at the first write; the file is
    long, every binding on lines of its own (the JSON writer's pretty
    form); a write runs on the main thread with a sync, so a frame that
    changes a setting may take a few milliseconds more on a slow disk; a
    driver's refusal of vsync off is written as vsync on; a binding object
    with an extra member is refused whole rather than read without it; the
    language is kept but drives nothing; a game's own menus do not read
    `UiSettings::scale` unless it sets their style from it.
  - nadir-codec's `Settings` and the facade's resources are two copies of
    the same values, joined by hand in `crates/engine/src/settings.rs`; a
    setting added later touches both, and bumps the version (parsers
    rule).
- **Alternatives considered:**
  - The reader in the facade, through nadir-scene's reflection (`fields()`
    and `field_mut()`, M4.2's note): no fuzz target, as `xtask` cannot
    depend on the facade or nadir-scene, and reflection has no ranges or
    binding shapes to check.
  - Bindings as strings (`"key W"`, `"pad_axis RightTrigger +"`): shorter
    by hand, but a grammar of its own (the user chose objects).
  - An explicit `Settings` resource the game marks for saving: game code
    to forget (the user chose saving from the engine's comparison).
  - Writing over a file that cannot be read without keeping it: a hand
    edit with one typo lost; never writing over it: a damaged file stops
    every save until the player deletes it.
  - Writing over a newer game's file: going back to the newer game would
    lose its settings.
  - Leaving the buses to the game (`Audio::set_bus_volume` alone): two
    homes for one volume, either of which could be changed without the
    other.
  - Keeping the console's `log` levels in the file: a debugging command
    changing the player's file.
- **Revisit when:** a setting is added or changed (then version 2, with a
  migration from 1); a write's sync shows as a frame spike in a profile; a
  game localizes its text (then `language` drives it); a game's menus need
  the free UI scale (then they read `UiSettings`); or players lose comments
  they wrote and ask for them (then a writer that keeps JSONC comments).

## ADR-0078 — M9.7: the facade's saves, split from M9.8: `Saves` slots in the data folder, made between ticks; a load through its level's loading, restored after the game enters `InGame`; the level file's version 2, each entity with an id made of its LDtk iid; `Parent` reflected and saved

- **Status:** Accepted: the user chose four points on 2026-11-24: M9.8
  split in two, the facade's saves first (this task, M9.7) and the
  level's content after (M9.8); a level's entities saved by ids made of
  their LDtk instance ids (iids), a change to the level file's format;
  the content's design for M9.8, which is not built here (gems that open
  a gate in the south, whose crossing wins, and enemies whose catch
  sends the person back to the last save point); and the determinism
  test's hashes blessed again for `Parent`'s registration. The user
  accepted the rest, the agent's design, as written the same day. ADR-0141
  has a thread write the saves while the game runs, so a save's event comes
  once its file is on the disk. ADR-0143 has a save or a load that enter or
  exit systems ask for made before the next tick.
- **Date:** 2026-11-24
- **Context:**
  - M9.8 asked for one complete level: LDtk and Aseprite content,
    enemies, pickups, music, a save point and a win condition. M9.4's note
    on it (ADR-0068) left the facade's part of saves to it: a `SaveIds` in
    every `App`, a slot in the user data folder written with `write_file`
    and read with `read_file`, telling the player of a backup read, a load
    after its level (`PrefabLibrary::load_save`, then `restore`), the
    engine's components marked saved or not, `Parent` reflected by hand,
    and ids for a level's entities that do not change between runs. Done
    as one task, it touched the facade, nadir-codec, the cook and the
    sandbox, past the three crates `CLAUDE.md` allows a task.
  - A level's entities had no id of their own: the level file's
    `EntityEntry` held a prefab, a position and overrides. LDtk gives each
    entity instance an iid, a UUID string, when it is placed, and keeps it
    as the entity is moved or edited; nadir-codec's LDtk reader reads it
    already.
  - `SaveIds` gives out ids from 1 up. A level's ids must never meet them.
  - Events sent between ticks reach no tick reader: a tick clears the
    tick's buffer as it starts (`docs/subsystems/ecs.md`).
  - `restore` makes an entity of its prefab and its saved components
    alone: a level's override of an unsaved component (a collider's
    offset, say) would be lost on a load.
  - `Parent` holds an `Entity`, which saves write as its entity's
    `SaveId` since M9.4; one whose entity has none is written as `null`,
    with a warning, and cannot be read back.
- **Decision:**
  - **The split:** M9.7, "facade and cook: saves in the game", is this
    task, before M9.8 in the roadmap; M9.8 depends on it and keeps the
    content, with the user's design in its notes.
  - **The level file, version 2** (`crates/codec/src/level.rs`;
    `docs/subsystems/assets-and-codecs.md`, "Level file"): each entity
    has an `id`, a whole number from `level::MIN_ID`, 2^62, to 2^63 − 1,
    that no entity before it in the level has (`ErrorKind::DuplicateId`).
    Version 1 is not supported, as any other version: the cook makes the
    files, and its cache knows its own build (its `cooker` holds a hash of
    its executable), so a new cook makes every level again. The fuzz
    target checks the range and that no two ids are one; its four seeds
    are version 2, `field.klvl` the field as the cook makes it now.
  - **The cook:** an entity's id is `MIN_ID | (fnv1a64(iid) & (MIN_ID −
    1))`: 2^62 plus the low 62 bits of the 64-bit FNV-1a hash of its iid's
    bytes. Two entities of a level with one id are refused, naming both:
    one iid twice (a hand edit), or two iids that hash alike, which a
    level of n entities meets with a chance of about n² / 2^63. The cook's
    test holds two ids as written numbers, so that a change to how they
    are made, which would lose every save of a level's entities, fails
    there.
  - **The facade's level:** `load_level` gives each entity of a level its
    `SaveId` from the file, and `CurrentLevel` keeps each id's overrides.
  - **`Saves`**, a resource of every `App`: slots named by 1 to 64
    lowercase ASCII letters, digits, `_` and `-`, each a file
    `<slot>.ksav` in `Saves::folder`, which `App::run` makes `saves` in
    the game's data folder unless the game set one (`set_folder`); `path`,
    `exists`, `save`, `load` and `loading`. A save or load asked for is
    made after the tick, or the frame stages, that asked, before the
    transition they queued, and the last asked for wins. Neither is made
    while the game is loading a level.
    - **A save** fails if a saved entity's `Parent` has no `SaveId`; it
      sets the resource `SavedLevel` to the `CurrentLevel`'s name, empty
      for none, then `capture`s the world, makes the folder, and
      `write_file`s it with `Config::version`, new, the game's version.
    - **A load** `read_file`s the slot, then, for a save of a level, goes
      to `GameState::Loading` of it. Once the game enters `InGame` from
      that loading, after its enter systems, which `Saves::loading` tells
      of a load to come, it prepends the level's overrides of each saved
      entity of the level's ids to its saved components, loads the save's
      prefabs, and `restore`s it, in `Scope::Level` (`Scope::Global` with
      no level). `CurrentLevel` drops its entities the restore despawned
      and adopts the restored ones of its ids, so that the next load
      takes them away. A game that leaves the loading for another state
      first gets a failed load. A save of no level is restored at once.
    - **Its outcome** is a `SaveEvent` (`Saved`, `Loaded` with
      `from_backup`, `SaveFailed`, `LoadFailed` with `missing`), held
      until the next tick, where the engine's `nadir::saves`, after
      `nadir::snapshot` in the tick's `Input` stage, sends it to the
      tick's readers and the frame's.
  - **What is saved:** `Transform`, `Player`, `Facing` and `Parent` are
    registered with `register_saved_component`; `Velocity`, `Sprite`,
    `Collider`, `Animator` and `SaveId` are not (a `SaveId` is the
    entity's id in the save). `App::register_saved_component` and
    `App::register_saved_resource` are new, for a game's own types.
  - **`Parent`** is reflected by hand in `reflected.rs`, as
    `{"entity": <save id>, "offset": [x, y]}`, the offset optional; only a
    context with save ids reads or writes its entity, so a prefab or a
    level cannot give one. The inspector's "Save as prefab" leaves it
    out with `Transform` and `SaveId`.
  - nadir-scene's `restore` and `capture` are unchanged: ADR-0068's
    revisit trigger ("M9.8 finds the facade needs `restore` to change")
    did not fire.
- **Consequences:**
  - A level's entity is saved by the same id from one cook to the next,
    as long as it keeps its iid in LDtk: one deleted and placed again is
    another entity, and a save of the old one restores nothing of it.
  - Registering `Parent` changes every world hash, which includes each
    registered type's name even with no components: the determinism
    test's `hashes.txt` was blessed again, with the user's agreement. Its
    replay was the same, byte for byte; each of the 7,212 hashes by type
    of the 12 types before (601 ticks) was the same; every whole hash of
    the 601 changed, and the new `Parent` column is one value throughout.
  - `Config` gains `version`: a game that writes `Config` out whole, field
    by field, not with `..Config::default()`, must add it.
  - A load gives the saved entities new `Entity`s. A game that holds one
    across a load (the sandbox's `Field::spawned` list) holds a dead one;
    it holds the `SaveId` instead, or finds the entity again by a
    component, or despawns its saved entities by their `SaveId` when it
    clears. A game entity restored without a prefab gets its saved
    components alone: the sandbox's person needs a prefab for its sprite,
    collider and animator to come back (M9.8).
  - A save is made on the main thread, and `write_file` waits for the
    disk to flush the file (`sync_all`); not yet measured.
  - A load of a save whose level no longer exists fails as any failed
    level does: `App::run` ends with `Error::Level`, after the dialog.
  - A game component that holds an `Entity` meets `Parent`'s problem: an
    entity without a `SaveId` is written as `null`, and the save does not
    load. Only `Parent` is checked before a save.
- **Alternatives considered:**
  - All of M9.8 in one task: four crates and the content in one diff (the
    user chose the split).
  - Ids by the order a level lists its entities: no format change, but a
    level edited between a save and its load gives the save's values to
    other entities (the user chose the iids).
  - The iid's UUID parsed for its 128 bits: an LDtk iid is not promised to
    be a UUID, and the level file would need two numbers or a string per
    entity. A hash of the iid's bytes takes any string.
  - Level ids from 1, beside the counter's: the two would meet. A range
    from 2^62 keeps every id below 2^63, so it is written as an integer,
    not the string a larger one needs (ADR-0020).
  - Sending `SaveEvent` at once, between ticks: tick readers, such as
    the menus (ADR-0076), would never see it. A result the game polls
    (`take_finished`) has one reader and no frame of its own.
  - Restoring before the game's enter systems of `InGame`: a game would
    have to tell a load from a new game in every enter system to keep from
    spawning twice. After them, a game's new-game spawns are replaced, and
    `Saves::loading` is there for one that wants to know.
  - Restoring a load in place, without the level's loading: what the save
    does not hold (an enemy's place, an unsaved component) would stay as
    the game left it, not as the level starts.
  - The level's overrides in nadir-scene's `restore`: a change to its
    contract, and the save's entities do not know the level; prepending
    them to the saved components in the facade gives the same layers, in
    the same order, prefab first.
  - The save's level in the payload, beside `next_id`: a change to the
    KSAV format (version 2, with a migration). A saved resource,
    `SavedLevel`, uses the globals version 1 already has.
  - A save on a thread of its own: a background write and its result to
    join, for a write not yet measured.
- **Revisit when:** a save's write shows as a frame spike in a profile
  (then the write moves to a thread); a game holds entities across loads
  in more places than a list (then the facade hands out the old entity
  for each new one); a game's own component holds an `Entity` and a save
  of it fails to load (then the check covers every reflected `Entity`); a
  level's entity placed again is expected to keep its save (then ids
  from a field the designer sets); or a game wants more than one level in
  a save (then the save holds each level's entities, by level).

## ADR-0079 — M20: Lua 5.5 run by Lunite, the user's own Lua in Rust, taken from crates.io as first-party code behind `nadir-script`; the interpreter's work moves to Lunite's roadmap; ADR-0075's parts of Lua left out, limits and engine side stay

- **Status:** Accepted: on 2026-11-24 the user said that Nadir's Lua
  scripting will be based on Lunite, and accepted the rest, the agent's
  draft, as written the same day. The user then said that Lunite is Lua
  5.5, not 5.4, so the language Nadir offers is Lua 5.5, and this record
  says so in place of the draft's 5.4. Its context and its bad
  consequences were then brought up to date with Lunite's design
  documents (its commit `6cb5042`), the same day; the decision is
  otherwise as accepted. ADR-0080 settles its requirement 1: a seed the
  engine sets from the game's seed, bounded probe steps, and hashing by
  handle. ADR-0081 replaces its requirement 7 and keeps finalizers and
  weak tables, with loops collected at one point of each tick.
  Lunite's ADR-0022 answers its requirement 10: the JIT is an
  optional `jit` feature of the `lunite` crate, off by default.
  ADR-0082 replaces its Lua 5.5 with Lunite's own language, derived
  from Lua 5.5, and reads requirement 9 in Lunite's wording.
  ADR-0083 drops the condition that a Lunite crate forbid `unsafe`,
  and the first half of requirement 10; the JIT stays out. ADR-0084
  widens its first-party rule to every crate that only the user's
  accounts own and publish; Lunite's stay in `nadir-script` alone.
  ADR-0086 asks Lunite for an early crates.io release, after its M4
  and without its JIT, for M20.1 to wait for in place of its M12.
  Lunite was named Lunaferra until 2026-12-21, when the user renamed it,
  its crates and its command. This log took the new name on 2026-12-29,
  and no decision changed. The roadmap's renumbering of 2026-12-30 gave
  other tasks the IDs of the three tasks this record removes.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0075 (Lua 5.4 scripting, run by an interpreter of our own in safe
    Rust that ships inside the engine) puts the whole interpreter in a
    new crate, `nadir-script`: the lexer (M20.1), the parser and compiler
    (then M13.2), the virtual machine and garbage collector (then M13.3),
    and the standard library (then M13.4). M20.2 to M20.5 connect it to
    the engine, the dev tools and the sandbox. The overview sizes `script`
    XL (6,000 lines or more). No M20 task is started: M20.1 waits for
    M9.8, which is not ticked, and M11.1 (packaging) waits for M20.5.
  - ADR-0075 chose Lua 5.4. Among its triggers to revisit is a need for
    "a feature of a Lua release after 5.4".
  - On 2026-11-24 the user said that Nadir's Lua will be based around
    Lunite, the user's own Lua implementation in Rust
    (<https://github.com/jabbott-iii/Lunite>, MIT license), and that
    Lunite is Lua 5.5. On that date it holds its rules, its design
    documents, its decision log and its roadmap (its commit `6cb5042`),
    but no Cargo workspace, no code, and no crate on crates.io.
  - Lunite's plans, from those documents on 2026-11-24:
    - Lua 5.5, checked against PUC-Rio Lua 5.5.1 (the reference
      interpreter) and its error messages' wording (its ADR-0001), as a
      superset: optional types, classes, `++` and compound assignment
      work in every chunk, and strict checks are off unless a host or a
      chunk turns them on (its ADR-0004);
    - crates for the syntax, the bytecode, the compiler, the virtual
      machine, the standard library, a just-in-time (JIT) compiler for
      x86-64 (one that turns bytecode into machine code while a script
      runs), the embedding API (the Rust functions a host program calls
      to run Lua, crate `lunite`, which depends on the JIT's crate),
      and analysis tools: a type checker, a linter, a formatter, and
      language and debug servers;
    - memory freed by reference counting in arenas, with no garbage
      collector, so a loop of values lives until its state is dropped;
      finalizers run at known points, and weak tables are kept (its
      ADR-0003 and `docs/specs/memory.md`);
    - the heap in safe Rust, and `unsafe` only in `lunite-jit` (its
      ADR-0011 and ADR-0013);
    - the virtual machine as the sandbox (its ADR-0014): a host picks
      each state's libraries; `io`, `package`, `debug`, the rest of
      `os` and precompiled chunks are off by default, but `os`'s time
      functions are on; memory, instruction and call-depth limits,
      which no `pcall` catches, and library work counted against the
      instruction limit (`docs/specs/sandbox.md`);
    - string hashes seeded per state from Rust's `RandomState`, and
      `tostring` printing addresses for tables and functions
      (`docs/specs/vm.md`, `docs/04-quality.md`);
    - the interpreter on Linux x86-64 first, and Linux and macOS on
      AArch64 and Windows on x86-64 in its backlog (`docs/03-platforms.md`);
    - its first release on crates.io in M12, its last milestone, after
      the JIT, the type checker, the linter and the language servers;
    - no third-party code, with the user's GitHub and crates.io accounts
      as its allowed publishers; Rust 1.100.0, with
      `rust-version = "1.100"`.
  - Nadir's rules allow no package from outside the workspace:
    `AGENTS.md` (rule 1), ADR-0002 (build it ourselves, with an empty
    approved set), `docs/02-dependency-policy.md`, and
    `.claude/rules/dependencies.md`, whose **Allowed publishers** is
    "none", the project's own author included.
  - `cargo xtask deps` fails a path package from outside the workspace
    even when it is listed (it counts as vendored code). It passes a
    crates.io or Git package only at the exact version that
    `xtask/deps-allowlist.txt` lists with its ADR. It cannot read a
    package's owners.
  - Nadir publishes 15 crates to crates.io (ADR-0036). crates.io accepts
    a crate only if each of its normal dependencies is on crates.io, so a
    published crate that uses Lunite needs Lunite there first.
  - Nadir pins Rust 1.99.0 (`rust-toolchain.toml`). Cargo refuses to
    build a crate whose `rust-version` is newer than the toolchain.
  - Nadir is Apache-2.0. A game that ships the engine carries
    `LICENSES.txt`, which lists our license, `NOTICE`, and the licenses
    of approved dependencies (`docs/05-release.md`). The MIT license asks
    that its copyright and permission notice go with every copy of the
    code, and a game's binary would hold a copy of Lunite's code.
  - What Nadir needs from its interpreter, all from ADR-0075 and M20:
    the same order of a table's keys in every run, a seeded
    `math.random`, no clock, a memory cap and an instruction budget that
    no `pcall` catches, no Lua call that recurses on the Rust stack, no
    binary chunks, no finalizers or weak tables, no allocation in a
    steady tick, and errors that name the chunk, the line and the token.
- **Decision** (the user chose Lunite on 2026-11-24, and Lua 5.5 with
  it, and accepted the rest, the agent's draft, the same day):
  - **Lunite runs Nadir's Lua.** Nadir no longer writes its own lexer,
    parser, compiler, virtual machine, garbage collector or standard
    library. `nadir-script` (`crates/script`, layer 2, with `core` as its
    only workspace dependency) stays, as the one Nadir crate that uses
    Lunite. It wraps Lunite's embedding API and gives the facade the
    state that ADR-0075 describes: its caps, its seeded random generator,
    each script's own environment, and errors with tracebacks. No
    Lunite type appears in another crate's public API, so replacing
    Lunite changes one crate.
  - **Lua 5.5, not 5.4.** The language Nadir offers is the one the Lua
    5.5 reference manual (<https://www.lua.org/manual/5.5/>) defines, as
    Lunite implements it, without the parts that ADR-0075 leaves out.
  - **What stays from ADR-0075:**
    - the parts of Lua left out: finalizers (`__gc`), weak tables
      (`__mode`), the `io`, `os`, `package` and `debug` libraries (but
      `debug.traceback`), `dofile`, `loadfile`, `string.dump` and binary
      chunks;
    - determinism, the memory cap and the instruction budget;
    - scripts as cooked assets, the `Script` component and its hooks,
      the script API, and lasting state in reflected components;
    - the dev tools (hot reload, the console's `lua` command, the
      profiler's scopes), the scripting budget, and the `lua` fuzz
      target, which now runs through `nadir-script`;
    - `docs/subsystems/script.md`, which lists every difference from the
      manual, Lunite's included.
  - **First party, by a narrow rule:** Nadir's allowed publishers become
    the user's own accounts (<https://github.com/jabbott-iii> and
    <https://crates.io/users/jabbott-iii>), for Lunite's crates only.
    A Lunite crate counts as first party only while all of these hold:
    - the user is its only owner on crates.io (`cargo owner --list`);
    - its source is the Lunite repository above;
    - its own dependency tree holds only Lunite's crates;
    - and it sets `unsafe_code = "forbid"`.

    Any other crate of the user's needs an ADR of its own. ADR-0002's
    set of approved third-party crates stays empty.
  - **Pinned as the policy pins:** `nadir-script`'s manifest, and no
    other, names Lunite's crates, from crates.io, by exact versions
    (`= x.y.z`). Each is listed in `xtask/deps-allowlist.txt` as
    `name version ADR-0079`, so `cargo xtask deps` still names every
    outside package. Nadir uses no Git or path dependency on Lunite,
    even pinned, because Nadir's own crates.io release could not ship
    it. Updating Lunite is a change of its own. That change runs
    `cargo tree` before and after, and rereads the manifests of the
    crates Nadir links for `unsafe` and outside dependencies, since
    `cargo xtask unsafe-audit` reads only this repository's files.
  - **What Lunite must give Nadir**, for Lunite's roadmap. Each is
    tested in Lunite, and again through `nadir-script` in Nadir:
    1. A table's keys come in the same order in every run and on every
       system: there is no random hash seed, or the host sets it.
    2. A host can replace or remove any library function, so that
       `math.random` and `math.randomseed` draw from nadir-core's
       `Pcg32`, `print` writes to Nadir's log, and `require` finds only
       the game's cooked scripts.
    3. `tostring` of a table or a function gives an id, never an
       address.
    4. A script reaches the clock, the environment, files or processes
       only through what a host registers.
    5. Each state has a memory cap, and each call from the host an
       instruction budget. Either one unwinds past any `pcall`, with a
       traceback.
    6. Lua-to-Lua calls run in the machine's own loop, calls nested
       between the host and Lua have a cap, and the parser has nesting
       limits, so no script can overflow the Rust stack.
    7. A host can make a state without finalizers, weak tables or the
       loading of binary chunks.
    8. A collection starts from the bytes allocated, never from the
       time, and the arenas are reused, so a steady loop that makes no
       new tables or strings allocates nothing from the system.
    9. Errors name the chunk, the line and the token, as PUC-Rio's do.
    10. The interpreter and the collector are safe Rust, in crates that
        forbid `unsafe`. The JIT is a crate of its own, or a feature off
        by default.
    11. Every crate Nadir links builds on Nadir's six targets (x86_64
        and aarch64; Windows with MSVC, macOS and Linux) with Nadir's
        pinned toolchain.
    12. Lunite fuzzes its compiler and virtual machine, as its testing
        rule plans already.
  - **No JIT in Nadir.** Nadir runs Lunite's interpreter only. The JIT
    needs `unsafe` and memory that holds machine code, covers x86-64
    alone at first, and needs the `com.apple.security.cs.allow-jit`
    entitlement under macOS's hardened runtime (the code-signing mode
    that notarization requires). Nadir's rule 3 keeps
    `unsafe` to `nadir-sys`, `nadir-platform` and `nadir-gfx`. Turning
    the JIT on needs an ADR of its own.
  - **The roadmap:**
    - M20.1 becomes "script: the crate over Lunite, its spec, and the
      fuzz target": the crate and its place in the layers, the spec,
      the allowlist entries, and Nadir's tests of the requirements above
      through `nadir-script`. It depends on M9.8 and on a Lunite
      release on crates.io that meets them.
    - The tasks that were then M13.2 to M13.4 leave Nadir's roadmap for
      Lunite's, with a dated note under M20's heading. Their IDs are not
      reused. M20.2 depends on M20.1.
    - M20.2 to M20.5 stay as written.
  - **The toolchain:** a Lunite crate's `rust-version` must be no newer
    than Nadir's pinned toolchain. Nadir moves to the toolchain that
    Lunite's first release needs, in a commit of its own before the
    one that adds the dependency.
  - **The license:** each game package's `LICENSES.txt` lists Lunite's
    license and copyright notice beside ours. `NOTICE` stays as it is,
    since the MIT license asks nothing of it. If Lunite's license
    changes, `LICENSES.txt` follows.
- **Consequences:**
  - Good:
    - Nadir drops its largest planned subsystem, the XL interpreter, and
      M20 shrinks from eight tasks to five, so the release waits on less
      of Nadir's own work.
    - The user keeps one Lua implementation, not two. Lunite's
      conformance scripts, checked against PUC-Rio's output, catch
      differences that ADR-0075's tests, written from the manual alone,
      could miss.
    - Lunite's analysis tools, once built, can check a game's scripts.
  - Bad:
    - Nadir's first release waits on another repository's: M20.1 cannot
      start until Lunite is on crates.io and meets the requirements,
      and M11.1 waits for M20.5. Lunite plans its first crates.io
      release as its last milestone (M12), so Nadir waits for all of
      Lunite's plan unless Lunite publishes earlier.
    - As planned on 2026-11-24, Lunite differs from six of the
      requirements above: its hash seed is random (1); `tostring` prints
      addresses (3); finalizers and weak tables are always there (7);
      with no collector, a loop of tables lives until its state is
      dropped, and Nadir's one state lasts the whole game (8); `lunite`
      depends on the JIT's crate (10); and it plans only Linux on x86-64,
      with no macOS on x86-64 or Windows on AArch64 (11). Its new syntax
      also works in every chunk, beyond the Lua 5.5 manual. Each needs a
      change to Lunite's plan, or a new decision here, before M20.1.
    - `Cargo.lock` holds packages from outside the workspace for the
      first time. A takeover of the user's crates.io account would reach
      Nadir; exact pins, and updates reviewed as their own changes, are
      the defense.
    - Lunite aims wider than Nadir (all of Lua 5.5, a JIT, analysis
      tools), so the options that turn its features off are Nadir's to
      keep tested.
    - Two projects' sandbox rules must agree. A change to Lunite's
      embedding API means a change in `nadir-script`.
  - Follow-up work:
    - Lunite (its own tasks): the requirements above, and a release on
      crates.io.
    - Nadir, done in the change that accepted this record:
      - ADR-0075's status line (its Lua 5.4 and its interpreter written
        in `nadir-script` superseded here) and ADR-0002's (Lunite's
        crates first party);
      - `AGENTS.md`: rule 1 and "Built from the ground up"; `CLAUDE.md`'s
        row for `dependencies.md`; `CONTRIBUTING.md`'s rule on crates;
      - `.claude/rules/dependencies.md`: **Allowed publishers** and
        **Approved exceptions**;
      - `docs/02-dependency-policy.md`: the rule, "What counts as a
        dependency", "Enforcement" and register row 35; the comment at
        the top of `xtask/deps-allowlist.txt`;
      - `docs/00-overview.md`: the Lua non-goal line, the `script` row
        of the scope estimate, and the two risk rows that cite ADR-0075;
      - `docs/01-architecture.md`: the dependency matrix's opening
        sentences;
      - `docs/roadmap.md`: M20's opening, and what were then M13.1 to
        M13.5;
      - `docs/features.jsonc`: the Lua scripting summary and its tasks;
      - `docs/05-release.md`: what `LICENSES.txt` lists.
- **Alternatives considered:**
  - Keep ADR-0075, with Nadir writing its own interpreter: against the
    user's direction, and two Lua interpreters by one author.
  - Lunite as a Git or path dependency: `cargo xtask deps` refuses the
    path, and crates.io refuses both, so Nadir's crates could not be
    released.
  - Lunite's code copied into the workspace as `crates/script`: two
    copies to keep in step, and Nadir's rule counts copied code as a
    dependency anyway.
  - Lunite as an approved third-party exception, under the policy's
    exception test: that test is for other people's code, and its
    criterion 1 asks for a capability "not central to the engine". A
    first-party rule says what is true.
  - Every crate the user publishes as first party: wider than this need;
    each other crate gets its own record.
  - Lunite's JIT on in Nadir: `unsafe` and machine code made at run
    time inside the game, x86-64 only, and a macOS entitlement, before
    any measured need.
- **Revisit when:**
  - Lunite cannot meet one of the requirements above, or a later
    release drops one;
  - a Lunite crate that Nadir links gains `unsafe`, a dependency from
    outside Lunite, or a crates.io owner other than the user;
  - M9.8 is ticked and no Lunite release on crates.io meets the
    requirements yet, which holds M20.1;
  - the sandbox's scripts miss the scripting budget set in M20.5 with
    the interpreter alone (the JIT question);
  - Lunite moves to a Lua release after 5.5;
  - or Lunite's license changes.

## ADR-0080 — M20: each Lua state's hash seed set by the engine from the game's seed; Lunite keeps a random default, bounds the probe steps of a table lookup, and hashes tables and engine values by handle

- **Status:** Accepted: on 2026-11-24 the user chose the agent's three
  recommendations: Lunite's default seed stays random and a host may set
  a state's seed; Nadir sets it from the game's seed; and Lunite counts a
  table lookup's probe steps against the instruction limit, or caps them.
  Hashing by handle was the assumption those recommendations rested on,
  and this record makes it a requirement. ADR-0079's requirement 1 takes
  this form. Lunite's side: its commit `b073a43` added
  `Options::hash_seed`, and its ADR-0020 records the bounded probes and
  hashing by handle.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0079's requirement 1 asks that a table's keys come in the same
    order in every run and on every system: "there is no random hash
    seed, or the host sets it". ADR-0075 had chosen no random seed.
  - Lua's `pairs` visits a table's array part (the keys 1 to n) in order,
    whatever the seed; the seed decides the order of every other key. A
    script whose result depends on that order, such as "the first enemy
    found" or a sum of floats (whose rounding depends on the order), gives
    different worlds from the same inputs unless the order is the same in
    every run.
  - A recording is an initial seed plus each tick's actions (ADR-0025,
    `docs/04-quality.md`), and M20.2 seeds the game's `Pcg32` from the
    game's seed. Saves hold no seed (ADR-0078): a loaded game runs with
    the seed of its new session.
  - Lunite's plan, at its commit `6cb5042`, seeds each state's string
    hashes from Rust's `RandomState`, which changes every run, so that a
    script can't choose keys that collide, and its tables' hash part uses
    open addressing on that hash (`docs/specs/vm.md`). Its instruction
    limit counts bytecode instructions and the work inside some library
    calls (`docs/specs/sandbox.md`), but not the probe steps of a table
    lookup.
  - Hash flooding: keys chosen to land on the same slots make each lookup
    walk a long chain, so n such insertions take on the order of n² probe
    steps. Under a seed known in advance, a mod's script, or a level or
    mod file whose names a script uses as keys, could make one
    instruction run for seconds: a stalled tick that the instruction
    budget never sees.
  - PUC-Rio Lua hashes a table used as a key by its address, so such keys
    change order between runs whatever the seed. Lunite keeps its heap
    in arenas found by generational handles (its ADR-0011); its specs do
    not say how it hashes a table, a function, or a host's value used as
    a key.
- **Decision** (the user chose the first three points on 2026-11-24; the
  fourth was the assumption under them):
  - **A seed the host sets.** Lunite's embedding API lets a host give a
    state its hash seed when it makes the state. Its default stays a
    random seed per state, for hosts that need no replays.
  - **Nadir's seed from the game's seed.** Every Lua state of Nadir's gets
    a seed derived from the game's seed on a stream of its own (nadir-core's
    per-system streams), so seeding the hash takes nothing from
    `math.random`'s sequence. A recording's seed then fixes the order, and
    every run of a recording visits keys in the same order.
  - **Bounded probes.** Lunite counts each probe step of a table's
    lookups and insertions against the instruction limit, or caps how many
    steps one probe may take; which of the two is Lunite's design. No set
    of keys, even under a known seed, then makes one instruction run long.
  - **Hashed by handle.** Lunite hashes a table, a function, a coroutine,
    or a host's value used as a key by its handle or an id, never by an
    address, so the same seed gives the same order for those keys too.
- **Consequences:**
  - Good:
    - Replays and the determinism test hold with scripts that iterate
      `pairs`, whatever they do with the order.
    - A mod cannot know the seed of a player's run in advance, unless the
      game fixes its seed, and bounded probes limit the damage when it can.
    - Lunite's other hosts keep the random default.
  - Bad:
    - The order still depends on Lunite's hash function and on how its
      tables grow. A Lunite update that changes either changes the
      order, and can make an older recording diverge. Nadir pins exact
      versions, and the determinism test catches such a change.
    - A loaded save runs with a new session's seed, so its tables' keys
      may come in another order than in the session that saved it.
      Nothing replays from a save today.
    - Lasting script state (M20.3) must not be written in `pairs` order,
      or a save and the world hash would change with the seed.
    - A game that fixes its seed, as the determinism test does with its
      `SEED`, makes the seed known; bounded probes are then the defense.
  - Follow-up work:
    - Lunite (its own tasks): the seed option, the bounded probes and
      hashing by handle, in its `docs/specs/vm.md`, `docs/specs/sandbox.md`
      and roadmap.
    - Nadir: M20.1's wrapper takes the seed, and its tests check the order
      for string keys and for tables and entities used as keys; M20.2
      derives the seed; M20.3 writes script state in an order that does not
      depend on the seed, and records how in the ADR it already asks for.
- **Alternatives considered:**
  - A random seed in Nadir too: replays and the determinism test break for
    any script whose result depends on `pairs` order.
  - A fixed seed, as ADR-0075 had: the seed is public, so crafted keys
    could stall a tick unless probes are bounded, and it gains nothing over
    the game's seed.
  - Tables that keep their keys in the order they were added, as Python's
    dictionaries do: the order holds whatever the seed, but it is a larger
    redesign of Lunite's tables. Not chosen.
- **Revisit when:**
  - Lunite's design cannot let a host set the seed, or cannot bound the
    probe steps;
  - a replay or a test starts from a save, which then needs to hold the
    seed;
  - or a Lunite update changes the order, and recordings made before it
    must still replay.

## ADR-0081 — M20: finalizers and weak tables kept; the engine collects Lua's loops at one point of each tick, under a budget of its own; `collectgarbage` answers only `"count"`

- **Status:** Accepted: on 2026-11-24 the user chose the agent's
  recommendation over leaving both out: keep finalizers and weak tables,
  turn Lunite's automatic collection off and collect loops at one fixed
  point, give that collection's finalizers a budget of the engine's, let
  `collectgarbage` answer only `"count"`, and ask Lunite to count bytes
  alike on every target. It replaces ADR-0079's requirement 7.
  Lunite's side: its ADR-0021 counts the instruction limit for each
  call from the host, a collection's finalizers included, and counts
  bytes by fixed charges, the same on every target. ADR-0082 makes the
  language Lunite's own; what this record keeps and leaves out stays.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0075 left finalizers (`__gc`) and weak tables (`__mode`) out of
    Nadir's Lua, "since scripts hold no OS resources for a collector to
    free", when the plan was a tracing collector of Nadir's own, which
    frees values at times a script does not control. ADR-0079 made it
    Lunite's requirement 7: a state that a host can make without them.
  - Lunite frees memory by reference counting, with a loop collector on
    top (its ADR-0018 and `docs/specs/memory.md`):
    - a value is freed as soon as its last reference goes, and its
      finalizer runs at the next safe point, after the instruction that
      dropped it;
    - the loop collector frees the values that only loops keep alive. It
      runs when the bytes allocated since its last run pass a threshold
      the host sets, when a script calls `collectgarbage()`, or when the
      host calls `Lua::collect`; a host can turn the automatic runs off;
    - the same script, inputs, host calls, options and hash seed, on the
      same target, give the same collections in the same order;
    - an error in a finalizer becomes a warning, as in Lua 5.5;
    - before a memory limit stops a script, it collects loops once (its
      M3.2).
  - Nadir runs each entity's hooks under an instruction budget per call,
    and an error stops that entity's script alone (ADR-0075, M20.2). A
    finalizer that runs inside a hook counts against that hook's budget,
    and its error lands there.
  - Game state that depends on when loops are collected, such as a weak
    table that game logic reads, or a finalizer that changes the world,
    makes the world depend on the collector's schedule. Under a schedule
    of bytes allocated, that is the memory settings and how Lunite
    counts bytes, which it promises only on one target. Nadir's
    determinism test compares the same stored hashes on Linux, Windows
    and macOS in CI (ADR-0025, `docs/04-quality.md`).
  - Frames are not ticks: rendering runs at its own pace and interpolates
    between ticks, and the determinism test runs the same input in frames
    of mixed lengths.
- **Decision** (the user chose these points on 2026-11-24; the interval
  and the budget in `Config`, and the error for `collectgarbage`'s other
  options, are the agent's details within them):
  - **Finalizers and weak tables stay.** Nadir's Lua is Lua 5.5 without
    the `io`, `os`, `package` and `debug` libraries (but
    `debug.traceback`), `dofile`, `loadfile`, `string.dump` and binary
    chunks. ADR-0079's requirement 7 is dropped.
  - **The engine schedules the collection of loops.** Nadir turns
    Lunite's automatic runs off and collects a state's loops at the end
    of the tick's `Gameplay` stage, after every script hook of that tick:
    every tick, or every n ticks if the game sets n in `Config`. A count of
    ticks sets the schedule, not a count of bytes, so it is the same on
    every target and at every frame pace. n is part of the game's build;
    the settings file a player edits never holds it.
  - **A budget of its own.** The finalizers that run during that
    collection run under an instruction budget of the engine's, set in
    `Config`. An error in one is logged once with Lunite's warning, and
    stops no entity's script. A finalizer of a value outside any loop
    runs where Lunite runs it: right after the instruction that dropped
    the value's last reference, in that hook, under that hook's budget.
  - **`collectgarbage`.** Nadir replaces it with one that answers
    `"count"` and raises an error naming any other option, so no script
    can collect, stop or restart the collector, or move its schedule.
  - **What Lunite must give Nadir,** in place of requirement 7:
    1. Finalizers that `Lua::collect` runs count against the instruction
       budget of that call, as requirement 5's budget does for any call
       from the host. Lunite's plan already lets a host turn the
       automatic runs off and call `Lua::collect`.
    2. A state's allocated bytes counted the same on all six of Nadir's
       targets, so the memory cap, and the collection that Lunite runs
       before the cap stops a script, fall at the same point everywhere.
- **Consequences:**
  - Good:
    - Nadir's Lua is all of Lua 5.5 but its libraries for files, the OS
      and debugging. Lua code that caches in weak tables or cleans up in
      `__gc` runs, and Lunite needs no option to turn either off.
    - Loops are collected at one point in each tick, so state that
      depends on it is the same in every run, at every frame pace, and on
      every OS. A loop's finalizer costs the engine's budget, not an
      unrelated entity's.
  - Bad:
    - Loops wait until the end of the tick, or up to n ticks, to be freed,
      so a script that makes many loops in a tick holds more memory than
      under automatic runs. The memory cap still stops it, after Lunite
      collects once, and in that case the loop finalizers run inside the
      hook that reached the cap.
    - A collection every tick takes time that grows with the number of
      candidates (values whose count fell but not to zero). The profiler
      shows it (M20.4); a larger n trades memory for time.
    - Changing n changes when loop finalizers run and weak entries go, so
      it can make older recordings diverge, as any change to the game's
      build can.
    - A script that calls `collectgarbage("collect")`, as some Lua code
      does, gets an error. `docs/subsystems/script.md` lists the
      difference.
  - Follow-up work:
    - Lunite (its own tasks): the two requirements above; its
      `docs/specs/memory.md` promises the same collections only "on the
      same target".
    - Nadir: M20.1's wrapper turns the automatic runs off, collects under
      a budget, and replaces `collectgarbage`; M20.2 places the collection
      in the tick, with n and the budget in `Config`, and gives the
      determinism test loops with finalizers and a weak table; M20.4 adds
      a profile scope for the collection.
- **Alternatives considered:**
  - Leave both out, as requirement 7 had it: no game state can depend on
    collection, but Lunite needs a host option, ideally one that makes
    `setmetatable` with `__gc` or `__mode` an error, and Lua code that
    relies on them breaks.
  - Keep both under Lunite's automatic runs: loops are collected inside
    whichever hook passes the threshold, so a finalizer costs and fails
    in an unrelated entity's script, and the points hold only on one
    target and at one setting.
  - Collect between frames, as Lunite suggests for a host that cannot
    accept a pause inside its work: the number of frames per tick changes
    with the frame pace, so replays would diverge.
- **Revisit when:**
  - the collection at the end of each tick costs more than its share of
    the scripting budget set in M20.5;
  - Lunite cannot charge `Lua::collect`'s finalizers to a budget, or
    cannot count bytes alike on Nadir's six targets;
  - or a game needs `collectgarbage` beyond `"count"`.

## ADR-0082 — M20: scripts in Lunite's own language, with Python's operators and 0-based indexes, in place of Lua 5.5; what ADR-0075 and ADR-0081 leave out, and ADR-0079's requirements, stay

- **Status:** Accepted: on 2026-11-24 the user accepted the agent's
  proposal as drafted. ADR-0085 replaces its description of the
  language with Lunite's ADR-0023 to ADR-0026, which add f-strings,
  locals by default, lists, tuples and sets, and Python's truth; the
  rest of this record stays.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0079 chose Lunite to run Nadir's scripts, and with it Lua
    5.5: the language Nadir offers is the one the Lua 5.5 reference
    manual defines, as Lunite implements it, without what ADR-0075
    leaves out. Its requirement 9 asks for errors that name the chunk,
    the line and the token, as PUC-Rio's do, and it is to be revisited
    when Lunite moves to a Lua release after 5.5. ADR-0081 keeps
    finalizers and weak tables, and calls the result Lua 5.5 without
    four libraries and a few functions.
  - On 2026-11-24, Lunite's ADR-0023, accepted that day, made
    Lunite's language its own, derived from Lua 5.5, with no mode that
    runs Lua 5.5 scripts unchanged:
    - Python's operators: `**` raises to a power, `!=` tests
      inequality, `^` is bitwise XOR, `+` also joins strings, and Lua's
      `..`, `~=` and binary `~` are gone;
    - Python's `in`, `not in`, `is`, `is not`, chained comparisons and
      `x if c else y`;
    - no conversion between strings and numbers by an operator or a
      library function, so `"10" + 1` raises an error;
    - indexes from 0, with -1 the last, and ranges without their end, so
      `for i = 0, n do` runs n times.
  - Its ADR-0024, still proposed, settles what those choices leave
    open: only `nil` and `false` are false, as in Lua; `is` is a
    reserved word; no float stands in for an integer; and line numbers,
    argument numbers and stack levels still count from 1. Whether its
    files keep the `.lua` extension is still the owner's to decide.
  - Lunite's language keeps Lua's statements, values, tables,
    metatables, closures, coroutines and standard library apart from
    those changes, so ADR-0079's other requirements don't depend on it:
    key order, replaceable library functions, ids from `tostring`, the
    caps, no recursion on the Rust stack, collection by bytes, safe
    Rust, the six targets and fuzzing. Lunite's ADR-0021 and ADR-0022
    answer ADR-0081's two requests and requirement 10.
  - Nadir has no script yet: no task of M20 is ticked, the repository
    holds no `.lua` file, and `nadir-script` does not exist.
- **Decision** (the agent's proposal, which the user accepted as drafted
  on 2026-11-24):
  - **Scripts are in Lunite's language,** as Lunite's ADR-0023
    defines it, with the details its ADR-0024 settles, as the Lunite
    release Nadir pins implements it. Nadir leaves out what ADR-0075 and
    ADR-0081 leave out: the `io`, `os`, `package` and `debug` libraries
    (but `debug.traceback`), `dofile`, `loadfile`, `string.dump` and
    binary chunks, with `collectgarbage` answering only `"count"`.
    Finalizers and weak tables stay, collected as ADR-0081 schedules.
  - **ADR-0079's requirements stay,** with requirement 9 read as:
    errors name the chunk, the line and the token, in Lunite's
    wording, which is PUC-Rio's wherever the two languages share the
    construct.
  - **A Lunite release that changes the language** is a change of
    Nadir's own, as every Lunite update is (ADR-0079): it updates
    `docs/subsystems/script.md`, the sandbox's scripts and the `lua`
    fuzz target's seeds in the same change.
  - **Names wait for Lunite's.** The names in Nadir's plan that say
    Lua (the cook's `assets/scripts/**/*.lua`, the console's `lua`
    command, the `lua` fuzz target) follow the name and extension that
    Lunite settles; M20.1 renames them, before work starts, if
    Lunite's differ. Where Nadir's docs say Lua 5.5 for what Nadir
    offers, they say Lunite's language instead.
  - **The non-goal** "Scripting languages other than Lua" in
    `docs/00-overview.md` becomes "other than Lunite's".
- **Consequences:**
  - Good:
    - Nadir keeps Lunite, and the interpreter's work stays off Nadir's
      roadmap, as ADR-0079 planned. No script exists to port.
    - A game author who knows Python reads the operators, indexes and
      ranges as written, and a string that holds a number cannot change
      a sum unnoticed.
    - A list the engine hands a script keeps the indexes of its Rust
      slice, so the script API (M20.3) shifts no index.
  - Bad:
    - Nadir's scripts are not Lua. Lua tutorials and libraries need
      porting, and lua-language-server, StyLua and luacheck misread the
      files; editor support waits for Lunite's own tools (its M7 and
      M9).
    - The language's details are still moving (its ADR-0024 is
      proposed, and the extension open), so M20.1's spec and tests wait
      for them, as they already wait for a Lunite release.
    - Lua code ported in that squares with `x ^ 2` computes an XOR, with
      no error when `x` is an integer. Lunite's linter reports it (its
      M7.2); Nadir runs no linter on scripts yet.
    - "Lua" in Nadir's docs, the demo page's feature list and the
      roadmap reads wrong until each is renamed.
  - Follow-up:
    - ADR-0079's and ADR-0081's status lines point to this record.
    - Lua 5.5 becomes Lunite's language in `AGENTS.md`,
      `CONTRIBUTING.md`, `docs/00-overview.md` (the non-goal, the
      `script` row and the Lunite risk), `docs/01-architecture.md`,
      `docs/02-dependency-policy.md`, the Lua scripting feature's name
      and summary in `docs/features.jsonc`, and M20's opening, its
      language bullet and M20.1 in `docs/roadmap.md`.
    - M20.1's example error, `slime.lua:3: malformed number near
      '0x'`, takes Lunite's extension and wording.
- **Alternatives considered:**
  - Ask Lunite for a Lua 5.5 mode: its ADR-0023 turned down a mode
    per chunk, because every table passed between the two modes needs
    its integer keys shifted in the VM, the JIT and every library
    function.
  - Pin a Lunite release from before ADR-0023: none exists. Lunite
    has no code yet, and its first release (its M12) comes after the
    change.
  - Go back to Nadir's own Lua 5.5 interpreter, as ADR-0075 planned:
    Nadir keeps Lua, but takes back the XL interpreter that ADR-0079
    moved to Lunite (the removed tasks, then M13.2 to M13.4).
  - Another Lua 5.5 interpreter: rule 1 allows no third-party crate, and
    none of the dependency policy's reasons applies.
  - No scripting: gameplay stays in Rust and data files, and M20 is
    dropped, with its hot-reloaded gameplay code.
- **Revisit when:** Lunite adds a mode that runs Lua 5.5, changes its
  language again in a release Nadir would pin, or a game needs a Lua
  library it cannot port.

## ADR-0083 — M20: Lunite's crates may contain `unsafe`, first party by their owners, source and tree alone; the JIT stays out of Nadir

- **Status:** Accepted: on 2026-11-24 the user asked that crates with
  `unsafe` code be usable in Nadir as long as the accounts the
  dependency rule names own them. Keeping the rule to Lunite's
  crates, keeping the JIT out, and naming each linked crate that allows
  `unsafe` at every update are the agent's details within it. The same
  day, ADR-0084 widened the rule beyond Lunite's crates.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0079 counts a Lunite crate as first party only while four
    things hold: the user is its only owner on crates.io, its source is
    the Lunite repository, its own dependency tree holds only
    Lunite's crates, and it sets `unsafe_code = "forbid"`. Its
    requirement 10 asks that Lunite's interpreter and collector be
    safe Rust, in crates that forbid `unsafe`. The dependency rule
    (`.claude/rules/dependencies.md`) and `docs/02-dependency-policy.md`
    state the same conditions.
  - Nadir's rule 3 keeps `unsafe` to `nadir-sys`, `nadir-platform` and
    `nadir-gfx` among the workspace's crates. `cargo xtask unsafe-audit`
    reads only this repository's files, so it never checks a Lunite
    crate; the fourth condition was to be checked by reading each
    crate's manifest at every update.
  - Lunite plans `unsafe` in one crate, `lunite-jit`, which the
    `lunite` crate brings in only with its `jit` feature, off by
    default (Lunite's ADR-0013, proposed, and ADR-0022). Its other
    crates plan none, but a later release could add some, and the
    fourth condition would then bar that release from Nadir.
- **Decision** (the user's, on 2026-11-24, with the agent's details
  that the status line names):
  - **Ownership decides.** A Lunite crate is first party while the
    user is its only owner on crates.io, its source is the Lunite
    repository, and its own dependency tree holds only Lunite's
    crates, whether or not it uses `unsafe`. The condition that it set
    `unsafe_code = "forbid"` is dropped, and so is the first half of
    requirement 10: it asks only that the JIT be a crate of its own or
    a feature off by default, as Lunite's ADR-0022 makes it.
  - **Still Lunite's crates only.** The rule covers no other crate of
    the user's; each still needs an ADR of its own, as ADR-0079 says.
  - **The JIT stays out.** Nadir still runs Lunite's interpreter only,
    for ADR-0079's other reasons: the JIT covers x86-64 alone at first,
    and needs memory that holds machine code and macOS's
    `com.apple.security.cs.allow-jit` entitlement. Turning it on still
    needs an ADR of its own.
  - **Each update names the `unsafe`.** The change that adds or updates
    Lunite's crates rereads the manifests of the crates Nadir links,
    as before, and lists each one that allows `unsafe` in its
    description and in `docs/subsystems/script.md`.
  - **Rule 3 is about this workspace.** `AGENTS.md`'s rule 3 keeps
    `unsafe` to its three crates among Nadir's own, and says that
    Lunite's crates may contain it.
- **Consequences:**
  - Good: a Lunite release that uses `unsafe` in its interpreter, for
    speed or for a call into the OS, no longer bars Nadir from taking
    it.
  - Good: the conditions left are the ones the registry and the
    manifests answer: the owners, the source and the tree.
  - Bad: a Lunite crate Nadir links may hold `unsafe` code that
    Nadir's audit does not read, so a memory-safety bug there would
    reach Nadir's games. Lunite's own rules for `unsafe` (its
    ADR-0013) and its tests are what guard it.
  - Bad: a game binary may contain `unsafe` outside the three crates
    that rule 3 names, which a reader of the rule alone could miss.
  - Follow-up: ADR-0079's status line points to this record; the
    dependency rule, `docs/02-dependency-policy.md`, `AGENTS.md`'s rule
    3 and M20.1's spec follow.
- **Alternatives considered:**
  - Keep the condition: every Lunite crate Nadir links stays safe
    Rust, but no release that adds `unsafe` anywhere could be taken.
  - Drop it for every crate the user's accounts own, not only
    Lunite's: the user's other crates would come in without an ADR
    each.
  - Drop it and link the JIT too: faster scripts on x86-64, but the
    entitlement, the targets, and determinism between the interpreter
    and the JIT need a decision of their own.
- **Revisit when:** a memory-safety bug in a Lunite crate reaches a
  Nadir game, or Nadir wants the JIT or another crate of the user's.

## ADR-0084 — Every crate that only the user's accounts own and publish counts as first party, not Lunite's alone; each is approved, pinned and listed as Lunite's are

- **Status:** Accepted: on 2026-11-24, asked after ADR-0083 whether to
  widen its rule to every crate the user's accounts own, the user chose
  to. The conditions on owners, source and tree, the user's approval of
  each addition, the dependency matrix naming each use, and the policy's
  list of first-party crates are the agent's details within it.
- **Date:** 2026-11-24
- **Context:**
  - ADR-0079 counts the user's crates as first party for Lunite's
    alone, and asks an ADR of its own for any other crate of the
    user's. ADR-0083 dropped its condition that such a crate forbid
    `unsafe`, and kept that scope.
  - The dependency rule (`.claude/rules/dependencies.md`) calls a crate
    first party when its allowed publishers control every release of
    it: every owner crates.io lists is one of them, a team only if its
    organization is, and its source repository is under one of their
    accounts. It reads the owners from the registry, since a manifest's
    `authors` and `repository` fields hold whatever the publisher typed.
  - `cargo xtask deps` passes any package from outside the workspace
    that `xtask/deps-allowlist.txt` lists at its exact version with an
    ADR number. `cargo xtask layers` checks only the edges between
    workspace crates and leaves registry packages to `deps`.
    `cargo xtask unsafe-audit` reads only this repository's files.
- **Decision** (the user's, on 2026-11-24, with the agent's details
  that the status line names):
  - **First party by owners, source and tree.** A crate from outside
    the workspace is first party while every owner crates.io lists for
    it is the user's account, `jabbott-iii`, with no team; its source
    repository is under <https://github.com/jabbott-iii>; and its own
    dependency tree holds only first-party crates. It may use `unsafe`
    (ADR-0083). If a condition stops holding, the crate counts as third
    party, and this record is revisited before the crate is updated.
  - **Approved and placed.** The user approves each one in the change
    that adds it, which needs no ADR. That change names the crate in the
    row of each workspace crate that uses it, in the dependency matrix
    of `docs/01-architecture.md`, and in the dependency policy's list of
    first-party crates in use. Review checks the matrix, since
    `cargo xtask layers` does not read registry packages.
  - **Taken as Lunite's are:** from crates.io by an exact pin
    (`= x.y.z`), never by a Git or path dependency; listed in
    `xtask/deps-allowlist.txt` with ADR-0084 (Lunite's keep ADR-0079);
    a `rust-version` no newer than Nadir's pinned Rust, or Nadir's
    toolchain moves first, in a commit of its own; its license in each
    game package's `LICENSES.txt`. Each addition and update is a change
    of its own that runs `cargo tree` before and after, rereads the
    manifests of the crates Nadir links, and lists each one that allows
    `unsafe`.
  - **Lunite's stay where they are.** Its crates go in
    `nadir-script`'s manifest alone, and its JIT stays out (ADR-0079,
    ADR-0083).
  - **Counts.** The first change that adds a first-party crate other
    than Lunite's makes `cargo xtask deps`'s report and the demo
    page's count of third-party crates count it as first party, as
    M20.1 does for Lunite's.
- **Consequences:**
  - Good: a crate of the user's that serves Nadir, such as a library
    shared with another project, comes in with a reviewed change and no
    decision record, under the same pins, allowlist line and checks.
  - Good: the dependency rule's own test of first party applies as it
    is written.
  - Bad: trust rests on the user's two accounts. Whoever takes over one
    can publish a release that passes the owner check; the exact pins
    and the review of each update are what keep such a release out.
  - Bad: the code in those crates, `unsafe` included, is outside
    Nadir's audits and Nadir's rules 2 to 4; each crate's own tests and
    rules guard it.
  - Bad: "built from the ground up" now covers code in the user's other
    repositories, which Nadir's own review does not see.
  - Follow-up: ADR-0002's, ADR-0079's and ADR-0083's status lines point
    to this record; the dependency rule, `docs/02-dependency-policy.md`,
    `docs/01-architecture.md`, `AGENTS.md`, `CLAUDE.md`,
    `CONTRIBUTING.md` and the allowlist's header follow.
- **Alternatives considered:**
  - Keep the rule to Lunite's crates, as ADR-0083 has it: every other
    crate of the user's needs a decision record first.
  - Every crate the user owns, with no further conditions: one with a
    co-owner, or one that brings in a third-party crate, would come in
    too.
  - First party by the manifest's `authors` and `repository` fields:
    anyone can type them.
- **Revisit when:** one of the user's accounts is taken over, a crate
  Nadir links gains a co-owner, or a first-party crate brings a
  third-party one into its tree.

## ADR-0085 — M20: Lunite's f-strings, function-wide locals, lists, tuples and sets, and Python's truth in Nadir's scripts; script state keeps the collections in an order the seed does not set; the console keeps its names between lines

- **Status:** Accepted: on 2026-11-24 the user asked for a record after
  the agent compared Nadir's plan with Lunite's, and accepted the
  agent's draft as written the same day. It replaces ADR-0082's
  description of the language (Lunite's ADR-0023 "with the details
  its ADR-0024 settles"), and the rest of ADR-0082 stays.
- **Date:** 2026-11-24
- **Context:**
  - In this record, a bare `ADR-NNNN` is Nadir's, and Lunite's records
    are always called "Lunite's ADR-NNNN": both logs have an ADR-0025.
  - ADR-0082 (scripts in Lunite's own language, with Python's
    operators and 0-based indexes) defines Nadir's scripts as Lunite's
    ADR-0023 defines its language, "with the details its ADR-0024
    settles, as the Lunite release Nadir pins implements it". Its
    context gives ADR-0024's rule for truth: only `nil` and `false` are
    false, as in Lua. It is to be revisited when Lunite "changes its
    language again in a release Nadir would pin".
  - The same day, Lunite's ADR-0025 and ADR-0026, both accepted,
    changed its language again:
    - f-strings (formatted string literals): `f"{name} has {n:>3} items"`
      formats each field in braces, with Python's conversions and format
      specifications.
    - Locals by default, for the whole function: assigning a name
      anywhere in a function makes it a local of that function, unless
      the function declares it `global` or `nonlocal`. `global *`
      restores Lua's rule for a function and the functions nested in
      it. Reading a local before it is assigned raises an error.
    - Lists (`[1, 2]`), tuples (`(1, 2)`) and sets (`set(...)`), each a
      type of its own beside tables. A list or a tuple holds any value,
      `nil` included, and an index outside `-#c` to `#c - 1` raises an
      error. A tuple whose elements can all be keys hashes by value; a
      list or a set used as a key raises an error. A set visits its
      members in an order the hash seed fixes, as a table's keys are. A
      host's `Vec` converts to and from a list, and a `HashSet` to and
      from a set, and `type` returns `"list"`, `"tuple"` and `"set"`.
    - Python's truth: `nil`, `false`, `0`, `0.0`, `-0.0`, `""`, an empty
      collection, and a table with no entries and no metatable are
      false. A table or userdata (a value the host makes, such as an
      entity) whose metatable has a `__bool` that returns `false` is
      false. Every other value, `nan` included, is true. This replaces
      the rule of Lunite's ADR-0024, as that record's status line
      says.
  - No Lunite release comes before these changes: Lunite has no code
    yet, and its first release is its M12. Nadir has no script yet, and
    `nadir-script` does not exist.
  - What Nadir's plan says that the changes touch:
    - M20's language bullet in `docs/roadmap.md` lists Lua 5.5's values
      and Python's operators "as Lunite's ADR-0023 and ADR-0024 define
      them", with no f-strings, collections, scoping or truth.
    - M20.2 gives each module an environment of its own, "so that one
      script's globals do not leak into another's".
    - M20.3 hands scripts the engine's values, and keeps a script's
      lasting state in a reflected component "of plain Lua values
      (numbers, strings, booleans, and tables of them)", whose keys are
      written in an order that does not depend on the hash seed
      (ADR-0080). That task designs the shape and records it in an ADR.
    - M20.4's console command, `lua <code>`, runs a chunk in the game's
      state. Under locals by default, a name that one chunk assigns is a
      local of that chunk, gone when the next line runs. Lunite's own
      prompt (its ADR-0033) compiles each line as if `global *` covered
      it, into a table for the session that falls back to the globals.
      That prompt is in its command, `lunite-cli`, not in its
      embedding API. Lunite keeps Lua 5.5's `load`, for text only,
      which takes an environment (the table that holds a chunk's
      globals, which the chunk reads as `_ENV`).
    - ADR-0025 (the determinism test, one hash file for every system)
      keeps out of the tick path any "state whose bits a zero's sign or
      a NaN could set".
- **Decision** (the agent's proposal, which the user accepted as drafted
  on 2026-11-24):
  - **The language is Lunite's ADR-0023 to ADR-0026.** Nadir's scripts
    are in Lunite's language as its ADR-0023 to ADR-0026 define it,
    with its ADR-0025's truth in place of its ADR-0024's, as the
    Lunite release Nadir pins implements it. What ADR-0075 and
    ADR-0081 leave out stays out, and ADR-0079's requirements stay as
    ADR-0082 reads them.
  - **Sequences as lists.** A sequence the engine hands a script, such as
    a query's results, is a Lunite list with the indexes of its Rust
    slice (ADR-0082), not a table.
  - **`nil` for no value.** The script API gives `nil` where there is no
    value, never `0`, `""` or an empty collection in its place, so
    `if v then` and `v or default` test whether a value is there. A
    field that holds `0` tests false, and `docs/subsystems/script.md`
    says so beside the API. An entity has no `__bool`: it is true
    whether or not it is alive, and `e:alive()` is the test.
  - **Collections in script state.** The plain values of M20.3's script
    state include lists, tuples and sets of plain values. Lists and
    tuples keep their order, `nil` elements included. A set's members
    are written in an order that does not depend on the hash seed, as a
    table's keys are (ADR-0080). M20.3's ADR settles the shape, as
    planned.
  - **The console keeps its names.** `lua <code>` compiles each line as
    Lunite's prompt does: as if `global *` covered its top level, in
    an environment of the console's own that falls back to the state's
    globals, given through `load`'s environment argument. A name one
    line assigns is there on the next, and no script's environment
    changes.
  - **Spec and seeds.** `docs/subsystems/script.md` lists the scoping
    and truth rules first among the ways Lunite's language differs
    from Lua 5.5, as the two that change what ported Lua code does
    without an error. The `lua` fuzz target's seeds (M20.1) include
    f-strings, list, tuple and set literals, and `global` and `nonlocal`
    declarations.
- **Consequences:**
  - Good:
    - A module's top-level assignment is a local of that module unless
      the script declares it `global`, so a typo no longer makes a
      global that another script sees. M20.2's environment per module
      now guards only the names a script declares `global`.
    - A list has an exact length, even with `nil` elements, so `#` of a
      list the engine hands a script is the length of its Rust slice.
    - `0.0` and `-0.0` are both false, so a zero's sign cannot change a
      branch, as ADR-0025's rules for the tick path ask.
    - The console needs no new Lunite API: `load` and `_ENV` already
      give it an environment of its own.
    - ADR-0079's requirements do not change, and Lunite is asked for
      nothing new.
  - Bad:
    - Ported Lua code changes meaning without an error:
      `x = x or default` replaces a `0`, `if count then` skips a count
      of 0, and a counter in a closure needs `nonlocal`. Nadir runs no
      linter on scripts (ADR-0082); Lunite's porting rules (its M7.2)
      report some of these.
    - Script state has three more kinds of value for M20.3's save
      shape, the world hash and the inspector to handle, and every save
      and every hash sorts each set's members.
    - Every truth test of a table reads its metatable and its count of
      entries (Lunite's ADR-0025), a cost that M20.5's bench
      includes.
    - The language may still move: Lunite's ADR-0007 (classes) and
      ADR-0008 (strict mode) are proposed, so M20.1's spec and tests
      still wait for the release Nadir pins.
  - Follow-up, done in the change that accepted this record:
    - ADR-0082's status line names this record.
    - `docs/roadmap.md`: M20's language bullet; M20.1's spec and seeds;
      M20.3's API and script state; M20.4's console.
    - `docs/00-overview.md`'s `script` row and the scripting summary in
      `docs/features.jsonc` need no change: "derived from Lua 5.5, with
      Python's operators and indexes from 0" stays true.
- **Alternatives considered:**
  - Leave ADR-0082 as it is: its "as the Lunite release Nadir pins
    implements it" already takes the changes in, but the roadmap and the
    spec would describe Lua's truth, and M20.3 and M20.4 would not plan
    for collections or for the console's names.
  - Ask Lunite for Lua's truth or Lua's scoping as an option of the
    host: one file would then mean two things in two hosts and in
    Lunite's tools, and Lunite's plan has no such option.
  - Script state of tables only, as M20.3 has it: scripts would turn
    their collections into tables before storing them, and a list that
    holds `nil` cannot make that trip.
  - An entity whose `__bool` returns `e:alive()`: `if target then` would
    cover a despawned target, but every truth test of an entity would
    read the world, and a value's truth would change from one tick to
    the next with no script touching it.
  - Console lines as plain chunks: each line's names would be gone on
    the next, which leaves the console of little use.
  - `global *` alone, with the console's names in the state's globals:
    every script would see them.
- **Revisit when:** Lunite's language changes again (its ADR-0007 or
  ADR-0008 accepted with a change to values or scoping, or a later
  record); a game's script state needs a value beyond these; or a test
  through `nadir-script` finds a `Vec` or a `HashSet` that does not
  convert as Lunite's ADR-0026 says.

## ADR-0086 — M20: Nadir asks Lunite for an early crates.io release of the crates `lunite` links without its JIT, once its M4 and M3.18 are done, so that Nadir's first release does not wait for Lunite's JIT and tools

- **Status:** Accepted: on 2026-11-24 the user asked for a record after
  the agent compared Nadir's plan with Lunite's, and accepted the
  agent's draft as written the same day. Lunite's side, a record and
  a task for the early release, is still to be made in Lunite's
  repository.
- **Date:** 2026-11-24
- **Context:**
  - As in ADR-0085, a bare `ADR-NNNN` or `M<n>` is Nadir's, and
    Lunite's are always called Lunite's.
  - ADR-0079 (Lunite runs Nadir's scripts, taken from crates.io) makes
    M20.1 wait for M9.8 and for a Lunite release on crates.io that
    meets its requirements. Nadir takes no Git or path dependency on
    Lunite: `cargo xtask deps` refuses a path package, and crates.io
    refuses a crate whose dependencies are not on crates.io. M11.1
    (packaging for all three OSes) waits for M20.5, so that the first
    release is scripted (ADR-0075).
  - ADR-0079 named the cost: Lunite plans its first release as its
    last milestone, its M12, "so Nadir waits for all of Lunite's plan
    unless Lunite publishes earlier". It is to be revisited when M9.8
    is ticked and no such release exists.
  - Lunite's roadmap on 2026-11-24 runs its milestones in this order:
    - M0, the workspace; M1, parsing; M2, the interpreter;
    - M3, embedding, the standard library and the sandbox, with CI on
      every target from its M3.18;
    - M4, compound assignment, type annotations, classes and strict
      mode;
    - M5, a just-in-time (JIT) compiler for x86-64;
    - M13, the JIT on AArch64 too, with executable memory on Windows,
      macOS and Android (Lunite's ADR-0027 added it);
    - M6 to M10, a type checker, a linter and a formatter, a security
      scanner, a language server and a debug adapter;
    - M11, an optimizing JIT;
    - and M12, the first release on crates.io, whose first task depends
      on its M11.5 and M13.6.

    No task of Lunite's is ticked, and it has no Cargo workspace yet.
  - Nadir links the `lunite` crate with its `jit` feature off (ADR-0079,
    ADR-0083), and so `lunite-syntax`, `lunite-bytecode`,
    `lunite-math`, `lunite-compiler`, `lunite-vm` and
    `lunite-stdlib`, as Lunite's crate map lists them. What ADR-0079,
    ADR-0080 and ADR-0081 ask of Lunite is planned in its M2 and M3:
    bounded probe steps in M2.4, the fuzz targets for the compiler and
    the interpreter in M2.16, the full embedding API and `Lua::collect`
    in M3.1, the limits in M3.2, the host's hash seed in M3.16, and CI on
    Nadir's six targets in M3.18. Its M4 completes the language as
    Lunite plans it. Nadir uses nothing from its M5 to M11 or its M13.
  - A Lunite release that changes the language is a change of Nadir's
    own, which updates the spec, the sandbox's scripts and the fuzz seeds
    with it (ADR-0082).
  - Lunite's crates would be at 0.x versions, whose API may change in
    any release. Nadir pins exact versions and takes each update as a
    change of its own (ADR-0079).
- **Decision** (the agent's proposal, which the user accepted as drafted
  on 2026-11-24):
  - **An early release.** Nadir asks Lunite to publish on crates.io the
    crates that `lunite` links without its `jit` feature, at a 0.x
    version, once its M4 is done and its M3.18 passes on every target:
    before its JIT and its tools, and without `lunite-jit`. Lunite's
    M12 stays its release of everything.
  - **M20.1 waits for that release.** M20.1 depends on M9.8 and on that
    release, if it meets ADR-0079's requirements, or else on the first
    release that does, as now.
  - **M11.1 is unchanged.** Nadir's first release still waits for M20.5.
    If M9.8 is ticked with no such release on crates.io, ADR-0079's
    trigger brings the question back, with the second alternative below
    as the fallback for the user to weigh.
- **Consequences:**
  - Good:
    - Nadir's M20 waits for Lunite's M0 to M4, not for its JIT on two
      processors, its tools and its optimizing tier, none of which Nadir
      links.
    - Lunite's embedding API meets a real host before its M12.2, the
      review of every public item, so that review can draw on Nadir's
      use.
    - The language is complete as Lunite plans it, so Nadir's spec and
      seeds are not rewritten for M4's additions.
  - Bad:
    - Part of Lunite's M12 moves earlier: the order in which its crates
      publish, and their crates.io metadata (its M12.1 and M12.2), are
      needed for the early release too.
    - At 0.x, any Lunite release may break `nadir-script`. A later one
      may also change the hash function or how tables grow, and so the
      order of a table's keys (ADR-0080). Exact pins, the determinism
      test and an update reviewed as its own change are the defense.
    - Nadir still waits for Lunite's M0 to M4, none of whose tasks is
      ticked. Its M4.4 and M4.6 wait for two of its own proposed records
      (its ADR-0007, classes, and ADR-0008, strict mode).
    - It rests on a choice in another repository. If Lunite turns it
      down, Nadir waits for its M12, or takes the fallback.
  - Follow-up:
    - Lunite, the user's: a record and a roadmap task for the early
      release.
    - Nadir, done in the change that accepted this record: ADR-0079's
      status line; M20's opening and M20.1's `Depends` in
      `docs/roadmap.md`; the Lunite row in the risk table of
      `docs/00-overview.md`.
- **Alternatives considered:**
  - Wait for Lunite's M12, as planned: nothing changes here, but
    Nadir's first release waits for Lunite's JIT on two processors,
    its analysis tools, its language and debug servers, and its
    optimizing tier.
  - M11.1 no longer waits for M20.5: Nadir's first release goes on its
    own schedule and ships without scripting, and M20 comes in a later
    release. It undoes ADR-0075's choice of a scripted first release,
    which is the user's to change.
  - An early release after Lunite's M3 instead of its M4: M20.1 could
    start sooner, but compound assignment, classes and strict mode would
    come in a later release that changes the language, and the spec,
    the scripts and the seeds would change with it (ADR-0082).
  - A Git or path dependency while Lunite is unpublished: `cargo xtask
    deps` refuses a path, and neither could ship in Nadir's crates.io
    release (ADR-0079).
- **Revisit when:** Lunite accepts, changes or turns down the early
  release; Lunite's M4 is done; or M9.8 is ticked with no Lunite
  release on crates.io that meets ADR-0079's requirements.

## ADR-0087 — Cargobay, the user's own IDE, is the IDE integrated with Nadir for a game's scripts and for mods; it stays a program of its own, and the integration's design and mods each wait for a record of their own

- **Status:** Accepted: the user chose Cargobay as the IDE on 2026-11-25,
  asked for a record the same day, and accepted the agent's draft of
  the rest as written: what the integration goes through, and what it
  leaves to later records.
- **Date:** 2026-11-25
- **Context:**
  - As in ADR-0085, a bare `ADR-NNNN` or `M<n>` is Nadir's. Lunite's
    and Cargobay's are always called theirs.
  - On 2026-11-25 the user asked that Nadir's docs say Cargobay will be
    the IDE integrated with the engine, for scripting and for modding
    games. A dated note at the top of M20 in `docs/roadmap.md` records
    it. A mod is a player's own change or addition to a game that has
    shipped: new levels, sprites, sounds, or scripts.
  - Cargobay (<https://github.com/jabbott-iii/Cargobay>) is the user's
    own integrated development environment (IDE) in Rust, with no
    third-party crates, at version 0.1. Its roadmap plans the clients
    an editor needs to work with outside tools:
    - a client for the Language Server Protocol (LSP), by which an
      editor asks a separate program, a language server, for
      completion, errors as you type, and the like (its M6.1, first for
      rust-analyzer);
    - a client for the Debug Adapter Protocol (DAP), the same idea for
      breakpoints, stepping, and variables (its M13.1);
    - and plugins written in Lunite, run inside Cargobay (its M15
      and ADR-0073).

    Its roadmap does not mention Nadir.
  - Lunite's roadmap plans the programs those clients would talk to:
    - `lunite lsp`, a language server with completion, diagnostics as
      you type, hover, navigation, rename, and formatting (its M9);
    - declaration files written from a host's API, so that the type
      checker and the language server know the functions a host such
      as Nadir gives its scripts (its M6.12);
    - and `lunite dap`, a debug adapter for scripts it launches or
      that run inside a host (its M10).

    None is built yet, and all come after the early release of the
    crates Nadir links, which ADR-0086 asks Lunite for. ADR-0082
    (Nadir's scripts are in Lunite's language) already recorded that
    editor support for them waits for Lunite's tools.
  - Nadir keeps "a general-purpose editor" among its non-goals in
    `docs/00-overview.md`. ADR-0012 leaves levels to LDtk and sprites to
    Aseprite, and ADR-0070 plans the studio (M12), Nadir's development
    GUI, which manages assets, edits LDtk projects, and launches the
    game as a demo. The studio reads the demo's records from the child
    process's standard output and sends its settings on standard input,
    in a format of Nadir's own (M12.8).
  - Scripts are to be cooked assets (M20.2), reach the engine through
    the script API (M20.3), and hot reload in `cargo dev`, with a
    console command that runs a line of script (M20.4). None of M20 is
    built.
  - No task builds mods. A release build reads only its pack,
    `game.kpak` (ADR-0041), and hot reload runs only in development
    builds (ADR-0042); each record names mods as a reason to revisit
    it. ADR-0075 (Lua scripting, sandboxed) already treats a mod's
    scripts as untrusted code: they reach no files, OS, or clock, and
    run under memory and time caps.
- **Decision** (the user chose Cargobay on 2026-11-25, and accepted the
  agent's proposal for the rest as drafted the same day):
  - **Cargobay is the IDE.** Nadir's docs name Cargobay as the IDE for
    writing a game's scripts and for making mods, and Nadir plans its
    editor integration for Cargobay. Scripts stay text files that any
    editor opens.
  - **A program of its own.** Cargobay stays outside Nadir's workspace
    and outside a shipped game. No Nadir crate depends on a Cargobay
    crate, and a game ships nothing of Cargobay's, so the dependency
    policy and `cargo xtask deps` do not change. The non-goal of a
    general-purpose editor stands, and the studio gains no script
    editor.
  - **Through Lunite's tools and the standard protocols.** Editing
    goes through Lunite's language server and debugging through its
    debug adapter, each over the protocol Cargobay's clients speak, not
    over a protocol of Nadir's own. Nadir's part is what only the
    engine knows, starting with a declaration file of its script API
    for the language server.
  - **Left to later records.** This record decides neither how the
    integration works nor what a mod is:
    - The integration's record, written when its task is planned: what
      writes the declaration file, and when (the cook, or
      `nadir-script` from the API the engine installs); whether a
      development build lets a debug adapter attach to its scripts, over
      what channel, and who may connect; whether a Cargobay plugin runs
      Nadir's commands, such as the cook, the game, and the console; and
      what Cargobay and the studio each do.
    - The mods' record: whether a release build reads files from
      outside its pack, and which; where mods live and in what order
      they load; what a mod may add or replace; whether a mod's scripts
      get caps of their own; and whether mod support becomes a goal in
      the overview, which is the user's to change.
- **Consequences:**
  - Good:
    - Game authors and modders get one IDE named in the docs, from the
      author of the language and its tools, so the editor, the language
      server, and the debugger can change together.
    - Nadir writes no editor and no editing protocol of its own. It
      keeps its non-goal, and its own work is the declaration file and
      whatever a debug channel needs.
    - The protocols are standard, so another editor with an LSP or DAP
      client can use Lunite's tools on Nadir's scripts too, though
      Nadir tests only Cargobay.
  - Bad:
    - The plan rests on two other repositories, and nothing in it is
      built: Cargobay's clients (its M6.1 and M13.1) and Lunite's
      tools (its M6.12, M9 and M10). Until they exist, Nadir's scripts
      have no editor support beyond plain text.
    - Cargobay's roadmap does not mention Nadir. Its side of the plan is
      still to be written.
    - Debugging a script inside a running game needs a channel into a
      development build. That channel is new input to defend, and it
      may mean linking more of Lunite in `nadir-script`, each crate
      approved and pinned as ADR-0079 requires.
    - The docs name modding as a purpose before Nadir decides to support
      mods. Until the mods' record, the M20 note could read as a promise.
  - Follow-up:
    - Nadir, done in the change that accepted this record: M20's note in
      `docs/roadmap.md` cites it; the editor non-goal in
      `docs/00-overview.md` names Cargobay; and the backlog in
      `docs/roadmap.md` has a row for each of the two later records,
      with its trigger.
    - Cargobay, the user's: a note or a task in Cargobay's roadmap for
      its side, if the user wants one.
- **Alternatives considered:**
  - An editor of Nadir's own, in the studio or on its own: the scope
    trap ADR-0012 names, against the non-goal, and Cargobay already
    plans the editor.
  - No IDE named: any editor with an LSP client, once Lunite's
    language server exists. Nadir would integrate and test nothing, but
    no editor would be checked against Nadir's scripts, and the user
    asked for Cargobay.
  - A protocol of Nadir's own between the game and Cargobay, like the
    studio's channel (M12.8): it could reach engine features sooner, but
    Nadir would keep a second protocol for what LSP and DAP already
    cover, and Lunite's tools would not speak it.
  - Cargobay inside Nadir, its crates shared or its editor in the
    studio: Nadir's crates and releases would follow Cargobay's, and the
    studio would become the general-purpose editor the non-goal rules
    out.
- **Revisit when:** M20.3 (the script API) is ticked, so the declaration
  file can be written; Lunite releases `lunite lsp` or
  `lunite dap`; Cargobay or Lunite drops or postpones a client or
  a tool this plan rests on; or a game needs mods before the mods'
  record exists.

## ADR-0088 — The demo page becomes a site like Doctrina's: a home page of tiles for four sections, Features, Demos and Plans, Instructions, and Architecture, whose diagrams `xtask` draws from `diagrams/` as SVG; every page has its own search metadata, and a sitemap lists them

- **Status:** Accepted: the user asked on 2026-12-01 for the site to be
  remade like Doctrina's, with tiles for Features, Demos and Plans,
  Instructions, and Architecture; every diagram of the engine under
  Architecture; every feature and its description under Features; the
  recordings and the roadmap under Demos and Plans; detailed instructions
  for game developers under Instructions; and every page optimized to be
  found. Asked how to draw the diagrams, the user chose a Mermaid
  renderer written in `xtask` over Mermaid's script from a CDN and over
  hand-drawn SVG. The pages' addresses, titles, and descriptions below
  are this record's choices, for the user's review with the change.
- **Date:** 2026-12-01
- **Context:**
  - The site at `https://jabbott.dev/Nadir/` was one page (ADR-0029),
    with the recordings, the build, the milestones, two C4 views drawn by
    hand in SVG, and the features in a grid, plus the guide at
    `instructions/` (ADR-0072). Both repeated jabbott.dev's header and
    footer.
  - Doctrina's site, `https://jabbott.dev/Doctrina/`, has a header and
    footer of its own, a home page of a welcome and four tiles (its
    `.portal` cards), a page for each section, and per-page search
    metadata, structured data, a sitemap, and an `llms.txt`.
  - `diagrams/` holds 54 Mermaid diagrams: 5 flowcharts (C4 views), 12
    sequence diagrams, and 37 class diagrams. GitHub draws them; a web
    page needs Mermaid's script, which is third party
    (`.claude/rules/dependencies.md`), or SVG made beforehand.
  - Crawlers read robots.txt only at a domain's root, so
    `https://jabbott.dev/robots.txt`, in jabbott.dev's repository, lists
    each project's sitemap from that site's `_data/deployments.yml`.
- **Decision** (the user chose the sections and the renderer on
  2026-12-01):
  - **Seven pages**, each `site/pages/<page>.html` inside
    `site/layout.html`, written by `cargo xtask site`
    (`xtask/src/site/pages.rs` lists them):
    - `/Nadir/`: a welcome, the build's facts, and a tile for each of the
      four sections, with its count.
    - `/Nadir/features/`: every feature of `docs/features.jsonc`, grouped
      by area with a sentence on each area, each a card with its status
      and its tasks, which link to the roadmap; a filter by words and by
      status.
    - `/Nadir/demos-and-plans/`: the scenes, the build, and the download,
      as before; then the roadmap, each milestone with its goal and every
      task, done, to do, or written and waiting for a check on another
      system (its `⏳ needs` lines); and the backlog with each trigger.
    - `/Nadir/instructions/`: the guide (ADR-0072), which gains sections
      on menus, rebinding, button prompts, and saves, and a ninth
      example, `guide_saves`.
    - `/Nadir/architecture/`, `architecture/game-loop/`, and
      `architecture/types/`: one page for each file of `diagrams/`, its
      prose as HTML and each diagram as inline SVG.
  - The large Instructions button below the demo (ADR-0072) goes: the
    header's tiles and the home page's lead to the guide, as to each
    section.
  - **The header and footer are Nadir's own**, in Doctrina's shape: the
    Nadir mark, a tile for each section and GitHub, and links to the
    pages, the diagrams, the source, the releases, and jabbott.dev. The
    backdrop, the stylesheet, and the script are still jabbott.dev's, as
    ADR-0029 chose.
  - **`xtask` draws the diagrams** (`xtask/src/site/diagram.rs`) from the
    Mermaid it reads in `diagrams/`, with no dependency and no script:
    - It reads only the syntax the diagrams use, and fails on anything
      else, naming the line, so a construct it cannot draw fails the
      build instead of vanishing from the page.
    - Flowcharts and class diagrams are laid out in layers, with edges
      routed between them; sequence diagrams in columns wide enough for
      their messages. Text is set in a monospace font, so its width is
      known without font files.
    - Each SVG carries a title and a description of everything drawn, in
      words, for screen readers and crawlers. `site/diagrams.css` styles
      them, on the Architecture pages only.
    - `xtask/src/site/markdown.rs` turns the files' prose into HTML: the
      Markdown those files use, and no more.
  - **Search metadata on every page**: a title of 60 characters at most
    and a description of 160 at most, each its own (a test checks); the
    canonical address; Open Graph and Twitter cards with the field's
    poster, and its video on the two pages with recordings; breadcrumbs;
    and one JSON-LD graph of the site, its author, the engine, and the
    page: a `CollectionPage` of the four sections, of the features, a
    `WebPage` with the `VideoObject`s and the download, and a
    `TechArticle` for the guide and for each Architecture page, with its
    sections. `sitemap.xml` lists the seven pages, each changed when the
    commit was, and `llms.txt` describes each page.
- **Consequences:**
  - Good:
    - Every diagram in `diagrams/` is on the site, drawn from the same
      file GitHub draws, at the site's commit, so the site can no longer
      disagree with the diagrams, as the hand-drawn views could.
    - Search engines get seven pages, each about one thing, with its own
      title, description, and structured data, instead of one page about
      everything; each feature, milestone, task, and diagram has an
      address of its own.
    - Each feature links to its tasks on the roadmap, and the roadmap shows
      every task, which the old page only counted.
  - Bad:
    - The renderer is code to keep: about 4,800 lines in `xtask`, and
      1,300 more of tests. Its layout is its own, not GitHub's, and a
      diagram with many crossing edges, such as C4 view 3's 40
      dependencies, reads less well than a hand-drawn one. The widest
      diagrams, up to 2,400 pixels, scroll sideways.
    - A new Mermaid construct in `diagrams/` fails `cargo xtask test`
      until the renderer learns it.
    - The old address `https://jabbott.dev/Nadir/#scene-field` no longer
      leads to the scenes, which moved to Demos and Plans; GitHub Pages
      has no redirects.
    - The areas' sentences on the Features page are written in
      `xtask/src/site/page.rs`; an area added to `docs/features.jsonc`
      shows with none until one is written there.
  - Follow-up:
    - jabbott.dev, the user's: list `https://jabbott.dev/Nadir/sitemap.xml`
      as `sitemap` and the new pages under Nadir's `pages` in its
      `_data/deployments.yml`, so its `robots.txt` and sitemap point
      crawlers at them, and update its `llms.txt`.
- **Alternatives considered:**
  - Mermaid's script from a CDN on the Architecture pages: quick, but a
    third-party dependency, which `docs/02-dependency-policy.md` would
    need as an exception, and the diagrams would be drawn in the browser,
    so a crawler that runs no script would find only their source.
  - Hand-drawn SVG for a few diagrams, with links to GitHub for the rest:
    no new code, but not every diagram on the site, as the user asked,
    and each drawing must be kept in step with its file by hand.
  - Mermaid's command-line renderer in CI: a Node.js package and a
    headless browser, third party at build time.
  - One page for everything, with sections for the four tiles: one title
    and description for every subject, and a page too heavy with 54
    diagrams.
- **Revisit when:** a diagram in `diagrams/` needs Mermaid syntax that the
  renderer does not read and the change cannot be drawn with what it does;
  the Architecture pages' diagrams prove hard to read for a reader who
  reports it; or jabbott.dev changes the markup or classes of its header,
  tiles, or stylesheet that these pages use.

## ADR-0089 — Two API breaks that remove undefined behavior: `nadir-sys` declares and casts the Objective-C senders as `extern "C-unwind"`, and `nadir-gfx` refuses a vertex buffer offset that is not a multiple of 4

- **Status:** Accepted: on 2026-12-02 the user asked for a review of
  where `unsafe` could be removed or corrected, then for both fixes
  below, and then for this record. How each bug is fixed, and so each
  break, was the agent's choice, which the user accepted as drafted the
  same day.
- **Date:** 2026-12-02
- **Context:**
  - Both crates are published at v0.4.0. `AGENTS.md` (rule 6) asks that
    a break in a public API be recorded here, and `docs/05-release.md`
    lets a minor version break APIs before 1.0, with a record.
  - **Objective-C exceptions.** A method that the platform sends a
    message to may raise an Objective-C exception, as
    `-[NSArray objectAtIndex:]` does for an index past the end. On macOS,
    on arm64 and x86_64 alike, the exception unwinds the stack with the
    system's C++ unwinder: it leaves each function between the throw and
    its handler, running their cleanup on the way. Those functions
    include `objc_msgSend` and the Rust that called it.
    - Until this change, `objc_msgSend` and `objc_msgSend_stret` were
      declared in an `unsafe extern "C"` block, and `msg_send!` cast them
      to `unsafe extern "C" fn` pointers. A function whose ABI (the
      calling convention named in its type) is `"C"` promises the
      compiler that no unwind comes out of it. An unwind through one is
      undefined behavior (RFC 2945, stable since Rust 1.71), and the
      compiler may leave out the destructors of the frames it passes.
    - The `"C-unwind"` ABI is the same calling convention, but lets an
      unwind pass. Rust still cannot catch a foreign exception. It runs
      the destructors it passes; an `extern "C"` function it reaches ends
      the process; and a `catch_unwind` either ends the process or
      returns an error, which the standard library leaves unspecified.
    - Nothing in the workspace raises an exception on purpose, but
      nothing stops one: an AppKit method may raise on a bad argument or
      a broken invariant.
  - **Vertex buffer offsets.** `Pass::set_vertex_buffer(slot, buffer,
    offset_bytes)` accepted any offset. A draw then passed `offset_bytes`
    plus each attribute's offset to `glVertexAttribPointer`.
    - `nadir-sys`'s contract for every GL call (`crates/sys/src/gl.rs`)
      says an offset passed as `pointer` is a multiple of the size of the
      value it points at. OpenGL 3.3 core has the same rule and leaves a
      violation undefined. Every `VertexFormat` is made of `f32`s, so
      that size is 4.
    - Pipeline creation already refused a stride or an attribute offset
      that is not a multiple of 4 (`crates/gfx/src/validate.rs`). The
      buffer offset was the one way safe code could break the contract:
      `set_vertex_buffer(0, buffer, 2)` passed every check and drew.
    - Every caller outside `nadir-gfx`'s tests passes 0.
- **Decision** (the user asked for both fixes on 2026-12-02, and
  accepted the agent's proposal for how they are made the same day):
  - **The senders may unwind.** `nadir-sys` declares `objc_msgSend`, and
    on x86_64 `objc_msgSend_stret`, in an `unsafe extern "C-unwind"`
    block. `MessageArguments::send`, which `msg_send!` calls, casts them
    to `unsafe extern "C-unwind" fn(Id, Sel, …) -> R`. Both the
    declaration and the cast change: with the cast alone, the functions
    would still be declared as ones that never unwind, which the compiler
    may rely on.
    - An exception that a method raises now unwinds through the Rust that
      sent the message, as defined behavior, running its destructors.
    - The functions Nadir gives the runtime, its classes' methods (typed
      `Imp`) and the platform's callbacks, stay `extern "C"`. An
      exception that reaches one ends the process there, instead of
      unwinding out of Rust into AppKit.
    - Nadir does not catch Objective-C exceptions. One is a bug, to fix
      where the message that raised it is sent.
  - **Vertex buffer offsets are multiples of 4.** `Pass::set_vertex_buffer`
    returns `GfxError::InvalidArgument("a vertex buffer offset")` for an
    `offset_bytes` that is not a multiple of 4, after its stale-handle
    check, and leaves the slot unset, as every setter does when it fails
    (`docs/subsystems/gfx.md`). The private `Gl::vertex_attrib_pointer`
    refuses one too (`"a vertex attribute offset"`), so its `SAFETY:`
    comment no longer rests on its callers.
- **Consequences:**
  - Good:
    - Two kinds of undefined behavior are gone: an exception unwinding
      through a `"C"` call, and a misaligned offset that safe code could
      pass on to GL.
    - A misaligned offset fails at the call that set it, with an error
      that names it, instead of drawing whatever the driver reads.
    - Tests:
      - `an_exception_a_method_raises_unwinds_through_its_message` in
        `crates/sys/src/macos.rs` raises `NSRangeException` in a child
        process with a guard on the stack, and checks that the guard's
        destructor ran and that the child failed.
      - `a_vertex_buffer_offset_that_is_not_a_multiple_of_4_is_refused`
        in `crates/gfx/tests/headless/drawing.rs`, and
        `an_attribute_offset_gl_cannot_align_never_reaches_gl` in
        `crates/gfx/src/tests.rs`, each of which fails with its check
        switched off.
  - Bad:
    - Two breaks for crates outside the workspace:
      - A crate that coerces `objc_msgSend` or `objc_msgSend_stret` to
        an `unsafe extern "C" fn()`, such as `Imp`, no longer compiles.
        `nadir-sys` did this itself before (its `STRET_SENDER`), and now
        uses a private `Sender` type.
      - A call to `set_vertex_buffer` with an offset that is not a
        multiple of 4 compiles as before, but now returns an error. Such
        a call broke the GL contract anyway.
    - An exception still ends the process once it reaches a callback or
      a `catch_unwind`, so a game that hits one stops instead of
      recovering.
    - The macOS test has not run. The change was type-checked and linted
      for `aarch64-apple-darwin` and `x86_64-apple-darwin` on Linux, not
      built or run on macOS; the first macOS run of CI checks it.
  - Follow-up:
    - The maintainer: release these breaks as 0.5.0, not 0.4.1. Cargo
      treats 0.4.1 as compatible with 0.4.0, and would give it to a
      crate that asks for `nadir-gfx = "0.4"` without warning.
    - Done in this change: `docs/subsystems/sys-and-platform.md`,
      `docs/subsystems/gfx.md`, `.claude/rules/unsafe-and-ffi.md` and
      `/add-ffi-binding` cite this record.
- **Alternatives considered:**
  - For the senders:
    - Catching the exception in Objective-C, with a wrapper around each
      send written with `@try` and `@catch`, and returning it as an
      error: the only way to recover from one, but it needs Objective-C
      sources and a build script that compiles them with the SDK's
      `clang`, neither of which the workspace has, and an extra call on
      every message.
    - An exception preprocessor (`objc_setExceptionPreprocessor`) that
      ends the process whenever an exception is raised: no unwind would
      reach Rust, but it would also end the process for an exception
      that a framework raises and catches inside itself.
    - Changing only the cast in `msg_send!`: smaller, but the declaration
      would still promise that the senders never unwind.
  - For the offsets:
    - Documenting the rule without checking it: undefined behavior would
      stay reachable from safe code.
    - Rounding the offset to a multiple of 4: the draw would read other
      bytes than the caller asked for, without telling them.
    - Checking at the draw: the error would come later, far from the call
      that set the offset, against the spec's rule that setters fail at
      once.
    - Counting the offset in `f32`s, or taking a type that holds only
      multiples of 4: the rule would move into the type, but every caller
      would change, for a rule that one check covers.
- **Revisit when:** Rust specifies what `catch_unwind` does with a foreign
  exception, or gains a way to catch an Objective-C one, so that it could
  become an error; a game needs to recover from an exception, such as
  one from `objectAtIndex:` with an index read from data; `nadir-gfx`
  gains a vertex format whose elements are not 4 bytes; or the Metal
  backend (M10) needs another alignment for vertex buffer offsets.

## ADR-0090 — `nadir-sys` declares more OS functions safe: `dynlib!` tables take `safe fn` under an `unsafe extern` header, seven Xlib functions take `&Display`, and four Win32 functions that send the window procedure messages are safe, as `RegisterClassExW` now asks the procedure to take being entered again; `GetClientRect` goes

- **Status:** Accepted: on 2026-12-02 the user asked that Nadir use no
  `unsafe` unless it is necessary, then, after a review of where `unsafe`
  could go, asked for the review's second group of changes, those that
  change public types in `nadir-sys` and so need a record. The design
  below was the agent's, which the user accepted as drafted the same
  day.
- **Date:** 2026-12-02
- **Context:**
  - `nadir-sys` declares nearly every OS function as an `unsafe fn`, and
    each call in `nadir-platform` then needs an `unsafe` block with a
    `SAFETY:` comment. Edition 2024 lets an `unsafe extern` block declare
    a function `safe` when every value of its parameters' types is sound
    to call it with. `nadir-sys` did that for a few, such as `dlerror`,
    `GetKeyState` and `ReleaseCapture`, and on 2026-12-02 for four Win32
    readers (`GetWindowLongPtrW` and three others), which broke nothing
    and needed no record.
  - Four gaps kept more functions unsafe than they need to be:
    - **`dynlib!` tables**, the structs of function pointers that
      `nadir-platform` fills from a library it opens with `dlopen` (Xlib,
      EGL, alsa-lib): every field was an `unsafe extern` pointer, with no
      way to mark one safe. `eglGetError` takes nothing, and `eglBindAPI`
      a number.
    - **Xlib's display**: each function takes a `Display *`, a raw
      pointer, so even a call that only reads from an open display was
      `unsafe`. What it needs, a display that is open and used from one
      thread, is something a type can promise.
    - **Win32 calls that send messages**: `SetWindowPos`, `ShowWindow`,
      `SetCapture` and `PeekMessageW` were `unsafe` because the window
      procedure may run again from inside them while it is already
      running, a duty that `user32.rs` put on every caller. Yet
      `ReleaseCapture`, which also sends a message, was already safe, and
      Windows itself enters a window procedure again from calls the
      program does not make, such as the modal loop of
      `DefWindowProcW`, so a procedure that cannot take it is broken
      anyway. `PeekMessageW` also took a `*mut MSG`.
    - **`GetClientRect`** was declared, and nothing called it.
  - Both crates are published at v0.4.0, and ADR-0089 (two earlier
    breaks) asks that the next release be 0.5.0.
- **Decision** (the user asked for these changes on 2026-12-02, and
  accepted the agent's proposal for how they are made the same day):
  - **Safe functions in `dynlib!` tables.** A table is written as an
    `unsafe extern` block is, `pub struct Egl: unsafe extern "C" { … }`,
    and a function in it marked `safe fn` gets a safe `extern` pointer;
    the rest stay `unsafe extern` pointers. The table's `unsafe` is where
    its author vouches for its `safe` functions, as in an extern block,
    and `cargo xtask unsafe-audit` counts it. `load` stays `unsafe`, with
    the same contract. `eglGetError` and `eglBindAPI` are `safe`.
  - **`snd_strerror` stays `unsafe`**, though the review listed it. For an
    error number it does not know, alsa-lib asks the C library's
    `strerror`, which on glibc 2.31, the floor for the game's packages
    (`docs/03-platforms.md`), keeps the text in one buffer for the whole
    process: two threads calling it at once would race on it.
  - **`&Display`.** `Display` gains a safety invariant, written on the
    type: a `&Display` promises that the display is open and that the
    reference is on the thread that makes the display's calls. Only
    `unsafe` code can make one, from a pointer `XOpenDisplay` returned,
    and `Display` is neither `Send` nor `Sync`. Seven functions that take
    only the display and numbers are `safe fn`s over `&Display`:
    `XDefaultScreen`, `XMapWindow`, `XSelectInput`, `XPending`,
    `XResourceManagerString`, `XDefineCursor` and `XUndefineCursor`.
    `Connection::as_display` in `nadir-platform` makes the one
    `&Display` they get, with one `unsafe` block.
  - **Freeing stays `unsafe`.** `XDestroyWindow`, `XFreeColormap`,
    `XFreePixmap` and `XFreeCursor` take only a display and an id too, but
    stay `unsafe`, though the review listed them. Freeing a resource that
    other code still uses can break that code's memory safety, as closing
    another's file descriptor can in Rust's rules for I/O safety: EGL, for
    one, makes drawing to a window that no longer exists undefined
    behavior (EGL 1.5, section 3.1.2).
  - **Win32.** `SetWindowPos`, `ShowWindow` and `SetCapture` are `safe
    fn`s, and so is `PeekMessageW`, which now takes a `&mut MSG`.
    `RegisterClassExW`'s `# Safety` now asks that the window procedure be
    sound to call again while it runs, so the duty moves from every caller
    to the one who registers it. Functions whose arguments carry pointers
    a window procedure reads, such as `DispatchMessageW` and
    `DefWindowProcW`, stay `unsafe`, as do `DestroyWindow` and the others.
  - **`GetClientRect` is removed.**
- **Consequences:**
  - Good:
    - 19 `unsafe` blocks are gone, 17 of them in `nadir-platform`, for 2
      new ones: `as_display`, and a test that the safe pointer coerces to
      an unsafe one. Each precondition that was repeated at every call is
      now in one place: a type (`&Display`), a declaration, or
      `RegisterClassExW`'s contract.
    - Tests: `a_function_marked_safe_is_a_safe_pointer_that_coerces_to_an_unsafe_one`
      in `crates/sys/src/dynlib.rs`, a `safe` entry in that file's test
      table called with no `unsafe`, and the X11 window tests, which run
      the safe Xlib calls against a real display.
  - Bad:
    - Breaks for crates outside the workspace:
      - Passing a `*mut Display` to one of the seven Xlib functions no
        longer compiles: they take a `&Display`.
      - `PeekMessageW(&raw mut message, …)` no longer compiles: it takes a
        `&mut MSG`.
      - `GetClientRect` is gone.
      - A call to a function now safe, inside `unsafe { … }`, still
        compiles, with an `unused_unsafe` warning, and a safe pointer
        coerces to an unsafe one where a type is written out.
      - A crate that registers a window class through `nadir-sys` now
        promises that its window procedure can be entered again. One that
        cannot was already exposed to Windows' own re-entry.
    - The seven Xlib functions rely on an invariant of `Display` that the
      compiler does not check: the `unsafe` code that makes a `&Display`
      must keep its promise.
    - Four of the review's eleven Xlib sites, and `snd_strerror`, keep their
      `unsafe` blocks.
    - The Windows changes were type-checked and linted on Linux, not built
      or run on Windows; the first Windows run of CI checks them.
  - Follow-up:
    - The maintainer: release these breaks in 0.5.0, with ADR-0089's.
    - Done in this change: `docs/subsystems/sys-and-platform.md`,
      `docs/03-platforms.md`, the `nadir-sys` crate docs,
      `.claude/rules/unsafe-and-ffi.md` and `/add-ffi-binding` cite this
      record or describe the change.
- **Alternatives considered:**
  - The review's list as written, with all eleven Xlib functions and
    `snd_strerror` safe: rejected for the freeing functions and
    `snd_strerror`, as above.
  - A `safe` marker in a table with no `unsafe` on its header: shorter,
    but a table could declare a safe function with no `unsafe` written
    anywhere, which neither a reader nor the audit would see.
  - Requiring `safe` or `unsafe` on every function of a table: the macro
    would need no rule for an optional marker, but all 63 entries of the
    three tables would change.
  - A type of `nadir-platform`'s that owns the display, passed by
    reference: `nadir-sys` declares the functions and cannot name a type
    of the crate above it. A reference to `Display` is a non-null pointer
    in the C ABI, so the functions keep their C signatures.
  - Keeping the Win32 functions `unsafe`: every call would keep a duty
    that the window procedure, not its caller, can meet, and that Windows'
    own re-entry already asks of it.
- **Revisit when:** `nadir-sys` gets a table for Windows (XInput, M8.2)
  or macOS, whose functions are then checked for `safe`; the game's glibc
  floor reaches a version whose `strerror` is documented as thread-safe,
  so that `snd_strerror` could be safe; a crate outside the workspace reports
  one of these breaks; or a Wayland backend needs a display type of its
  own.

## ADR-0091 — The OpenGL tests skip, and say why, where the driver has no OpenGL 3.3 core context, as on CI's Windows runners, unless `NADIR_EXPECT_GL_RENDERER` names a renderer

- **Status:** Accepted: the user chose it on 2026-12-04, of the two ways
  that roadmap task M2.6's notes gave.
- **Date:** 2026-12-04
- **Context:**
  - The OpenGL tests of `nadir-platform`, `nadir-gfx`, `nadir-render` and
    the facade draw on an offscreen context. Until M2.6, they skipped only
    where `nadir-platform` could make no such context at all
    (`PlatformError::Unsupported`, which `Device::new_headless` gives as
    `GfxError::NoOffscreenContext`), and only while
    `NADIR_EXPECT_GL_RENDERER` was empty. Any other failure failed them.
  - M2.6 gives Windows an offscreen context, through WGL (ADR-0092). The
    hosted Windows runners have only Microsoft's GDI Generic OpenGL 1.1,
    with no `WGL_ARB_create_context` (`docs/04-quality.md`), so there
    `create_headless_gl` fails with `PlatformError::GlTooOld`, and the
    Windows leg of CI would fail.
  - The roadmap's notes on M2.6 gave two ways out: widen the skip, or put
    Mesa's llvmpipe beside the test binaries on the runner, a third-party
    DLL that `docs/02-dependency-policy.md` does not cover.
  - The tests that decide whether to skip are the helpers in
    `crates/gfx/src/tests.rs`, `crates/gfx/tests/headless/common.rs` and
    `offscreen.rs`, and `crates/render/tests/headless/common.rs`; the
    facade's steady-frame, offscreen-frame, debug UI golden and game-state
    tests; and `nadir-platform`'s own headless tests.
- **Decision** (the user chose to widen the skip on 2026-12-04):
  - Each of those tests also skips where the context fails with
    `PlatformError::GlTooOld` (inside `GfxError::OffscreenContext`, where
    the test makes a device or an `App`) and `NADIR_EXPECT_GL_RENDERER`
    is empty. Where the test's crate logs, it says why it skipped.
  - Any other failure still fails them, and so does `GlTooOld` while the
    variable names a renderer.
  - `nadir-render` cannot name `PlatformError`, as the dependency matrix
    keeps `nadir-platform` out of its dependencies, dev ones included, so
    its helper tells the variant by the start of its `Debug` text.
  - Linux CI keeps `NADIR_EXPECT_GL_RENDERER=llvmpipe`, so there a
    missing or old driver still fails the tests.
- **Consequences:**
  - Good:
    - The Windows leg of CI passes with no third-party binary.
    - On a Windows machine with a GPU driver that has OpenGL 3.3, the
      tests draw.
  - Bad:
    - On CI's Windows runners no OpenGL test draws, so the WGL code is
      checked only on a developer's Windows machine, as the goldens
      already were (`docs/04-quality.md`).
    - A Windows driver without OpenGL 3.3 passes the tests without
      drawing, unless the developer sets the variable.
    - If `GlTooOld` were renamed, render's check by name would stop
      matching, and its tests would then fail on such a driver rather
      than skip, which shows the rename.
- **Alternatives considered:**
  - Mesa's llvmpipe on the runner: the tests would draw in CI, but
    through a third-party binary, and another build of Mesa than the one
    that drew the references.
  - Leaving the skip as it was: the Windows leg of CI would fail on every
    run.
- **Revisit when:** the hosted Windows runners get an OpenGL 3.3 driver;
  the user approves Mesa's llvmpipe on a runner; or M2.7 meets the same
  choice on the macOS runners, whose software renderer refuses an
  accelerated pixel format.

## ADR-0092 — Windows draws through WGL: a 3.3 core context from `WGL_ARB_create_context`, or `GlTooOld` with no legacy fallback; an offscreen context through a hidden window of its own; and `ModalFrame` carries the window's surface

- **Status:** Accepted: the user accepted it as written on 2026-12-04,
  with the break in `nadir-platform`'s API below.
- **Date:** 2026-12-04
- **Context:**
  - `docs/03-platforms.md` ("GPU (OpenGL)") gives the steps: a hidden
    window with a legacy context, to load WGL's extensions, then the real
    window's pixel format and a 3.3 core context. WGL makes a context only
    for a window's device context, and a window's pixel format can be set
    only once, which is why the hidden window is needed.
  - The roadmap's note on M2.6 (from M2.5) asks that the context fail on a
    driver with no `WGL_ARB_create_context`, such as GDI Generic, rather
    than fall back to a legacy context.
  - Every backend follows ADR-0015 (one OpenGL context a thread) and
    ADR-0016 (each context takes the thread's claim, which gives it an
    id). ADR-0013 asks for an sRGB framebuffer.
  - The roadmap's notes from M2.3 and M3.4 ask that `ModalFrame` carry the
    window's `GpuSurface`, so that the facade can draw while Windows drags
    or resizes the window. `docs/subsystems/sys-and-platform.md` foresaw
    it: "a way to present comes with the GPU surface, and with it a
    lifetime".
  - `nadir-platform` is published at 0.4.0, and ADR-0089 already asks
    that the next release be 0.5.0.
- **Decision:**
  - **Extensions, once a process.** The first context makes a hidden
    1 × 1 window with a legacy pixel format and context, reads
    `wglGetExtensionsStringARB`, and keeps `wglCreateContextAttribsARB`,
    `wglChoosePixelFormatARB` and `wglGetPixelFormatAttribivARB`, and
    whether the driver has an sRGB framebuffer
    (`WGL_ARB_framebuffer_sRGB` or `WGL_EXT_framebuffer_sRGB`) and
    `WGL_EXT_swap_control`. It destroys the window and its context, and
    keeps the result, a failure included, for the process. Every later
    context uses those function pointers, as GLFW does.
  - **No fallback.** Without the three `WGL_ARB` extensions, or where the
    driver refuses a 3.3 core context (`ERROR_INVALID_VERSION_ARB` or
    `ERROR_INVALID_PROFILE_ARB`), the context fails with
    `PlatformError::GlTooOld`, which names the legacy context's
    `GL_VERSION` where it has one. The context's own version and profile
    are then checked as on Linux.
  - **Pixel formats.** `wglChoosePixelFormatARB` asks for a fully
    accelerated, double-buffered RGBA format that draws to a window and
    supports OpenGL, and for the window an sRGB-capable one where the
    driver has the extension. Of the formats it returns, 64 at most, the
    first with exactly 8 bits of red, green and blue wins. Where there is
    no sRGB format, or the driver cannot make one, the window takes a
    linear one and logs a warning, as Linux does.
  - **The window's context.** The window class has `CS_OWNDC`, so the
    window keeps one device context for its life. The window's state,
    which the window procedure shares, holds the context and implements
    `GlContext`; it drops the context before it destroys the window.
    `WindowConfig::vsync` sets the swap interval through
    `WGL_EXT_swap_control`, and `set_swap_interval` reads it back with
    `wglGetSwapIntervalEXT`, puts the old interval back if the driver did
    not take the new one exactly, and refuses a negative one.
  - **GL functions** come from `wglGetProcAddress`, and the GL 1.1 ones,
    for which it returns null, 1, 2, 3 or -1, from `opengl32.dll`'s
    exports.
  - **Offscreen.** `create_headless_gl` makes a hidden window of its own,
    with a pixel format and a 3.3 core context, and draws only into
    render targets, as on Linux.
  - **`Platform::new` fails** on Windows where the window's context
    cannot be made, as it does on Linux.
  - **`ModalFrame<'a>`** gains `surface: GpuSurface<'a>`, borrowed for the
    call, and loses `PartialEq` and `Eq`, which `GpuSurface`, a reference
    to a `dyn GlContext`, does not have. `set_modal_frame_callback` takes
    a `Box<dyn FnMut(ModalFrame<'_>)>`. On macOS the surface is the
    stand-in until M2.7. The facade draws each modal frame on it.
- **Consequences:**
  - Good:
    - Windows draws, in a window and offscreen. On the machine that built
      it (AMD Radeon Graphics, driver 25.8.1), the window gets "OpenGL
      3.3.0 Core Profile Context" with an sRGB pixel format.
    - The facade can draw while the window is dragged or resized, which
      M1.5's checks by hand still have to confirm.
    - Tests: the unit tests of `crates/platform/src/windows/wgl.rs`; the
      headless tests in `crates/platform/src/gl_check.rs`, now shared
      with Linux; and three tests in `windows/window.rs` that open
      windows, and so are `#[ignore]`d and run with
      `--ignored --test-threads=1`: a window gets a 3.3 core context each
      time it opens, a window and an offscreen context do not share a
      thread, and a modal frame draws with the window's context.
  - Bad:
    - Breaks for crates outside the workspace: a `ModalFrame` written as
      a literal needs `surface`, two `ModalFrame`s can no longer be
      compared with `==`, and a callback whose type names `ModalFrame`
      must name it `ModalFrame<'_>`.
    - A Windows machine with no OpenGL 3.3 driver, such as GDI Generic in
      many virtual machines, used to open the game's window and run it
      undrawn. Now `Platform::new` fails there, and the game reports the
      error and ends, as on Linux.
    - The extension functions come from the hidden window's context and
      serve every later one. WGL promises that only for contexts of the
      same driver, so a machine whose monitors hang on GPUs of two
      vendors might fail to make a context.
    - The WGL constants were checked against Khronos's `wglext.h`
      (version 20260126) by reading, not by compiling C against it as the
      Windows SDK's types were.
- **Alternatives considered:**
  - Falling back to a legacy context, or to GDI Generic's OpenGL 1.1:
    the roadmap asks for a failure, and `nadir-gfx` needs 3.3 core.
  - Loading the extensions again for each context, through a hidden
    window each time: slower to open, for no driver known to need it.
  - Making the offscreen context on the extensions' hidden window and
    keeping that window: it would tie every offscreen context to one
    window that the first context made, on whatever thread made it.
  - Leaving `ModalFrame` without a surface, and having the facade ask the
    `Platform` for it: the callback runs while `pump_events` holds the
    `Platform` mutably, so it cannot borrow it.
  - Linear windows only: ADR-0013 blends in linear space, which needs an
    sRGB framebuffer.
- **Revisit when:** a player reports that a second context fails on a
  machine with GPUs of two vendors; a player reports that the game no
  longer opens on a Windows machine without OpenGL 3.3; or the user
  rejects the `ModalFrame` break.

## ADR-0093 — Windows plays sound through WASAPI in shared mode, woken by its event: the whole buffer filled before the start, an underrun counted when a write finds the buffer empty, and the default device opened again every second once one is lost

- **Status:** Accepted: the user accepted it as written on 2026-12-04,
  after checking it by ear and with a USB device unplugged (the roadmap's
  M6.4). Following the default device as it changes is in the roadmap's
  backlog.
- **Date:** 2026-12-04
- **Context:**
  - ADR-0047 gives every system one audio contract, which
    `docs/03-platforms.md` lists under "Cross-platform invariants": a
    render of any length, `AudioRender::underrun` before the next render
    when the device ran dry, rendering in time with no device and a try
    every second, a panic that ends the stream, a drop that waits 2 s at
    most, and `latency()`. ALSA, on Linux (M6.3), keeps it.
  - `docs/03-platforms.md` ("Audio (WASAPI, shared mode, event-driven)")
    planned the calls: COM in the multithreaded model, the default
    device's `IAudioClient` in shared mode with
    `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` and
    `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM`, a loop of `WaitForSingleObject`,
    `GetCurrentPadding`, `GetBuffer` and `ReleaseBuffer`, the MMCSS task
    `Games` from `avrt.dll`, and the default device opened again on
    `AUDCLNT_E_DEVICE_INVALIDATED`. It left open what an underrun is, as
    a shared-mode stream reports none, and which failures mean that there
    is no device.
  - The first build counted an underrun when a wake found the buffer
    empty, as the plan's step 5 implied. On this machine's default device
    (Windows 11 Pro 10.0.26200), a test that delays one render past the
    buffer saw no underrun: the event resets itself only when a wait takes
    it, so a signal from the period before the late write was still set,
    and the wake that took it found the frames just written.
- **Decision:**
  - **Shared mode, event-driven.** `Initialize` takes
    `AUDCLNT_SHAREMODE_SHARED` with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`,
    `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` and
    `AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`, a buffer of the config's
    latency, and a `WAVEFORMATEXTENSIBLE` of 32-bit float samples at the
    config's rate and channels, on the speakers Windows gives that many
    channels (`KSAUDIO_SPEAKER_*` for one to eight, none named beyond).
    The system converts to the device's format with its better
    resampler, so the mixer gets the rate it asked for.
  - **MMCSS's `Games` task**, as the plan chose. `avrt.dll` is linked, not
    loaded with `LoadLibraryW` as `docs/subsystems/sys-and-platform.md`
    suggested: every Windows since Vista has it, and Nadir needs
    Windows 10. Where the system refuses the task, the thread plays at its
    normal priority, as on Linux.
  - **The whole buffer before the start.** The thread renders and writes
    the whole buffer, then calls `Start`, so the first period never plays
    silence.
  - **Each wake** waits for the event 20 ms at most, so the stop flag is
    seen within 20 ms; reads the padding, the frames not played yet; and
    renders and writes the room, the buffer less the padding.
  - **An underrun** is a buffer found empty by the padding read just
    before a write, once the stream has started.
  - **A lost device** is any call that fails, or 2 s in which the device
    takes no frames. The thread releases the device, warns with the
    reason, and renders on in time while it opens the default device
    again every second, as ALSA does.
  - **No device, or a refusal.** A failure before `Initialize`, such as
    `E_NOTFOUND` where there is no output device, or one from
    `Initialize` on with `AUDCLNT_E_DEVICE_INVALIDATED`,
    `AUDCLNT_E_DEVICE_IN_USE`, `AUDCLNT_E_ENDPOINT_CREATE_FAILED` or
    `AUDCLNT_E_SERVICE_NOT_RUNNING`, means there is no device: the thread
    tries again quietly. Any other failure, such as
    `AUDCLNT_E_UNSUPPORTED_FORMAT`, is a refusal: it fails `open_audio`
    at the start, and later is logged once until it changes.
  - **Errors in words.** A warning names WASAPI's own errors, with what
    each means and its code in hex, and gives the rest in the system's
    words (`FormatMessageW`, through the standard library), each with its
    code.
  - **The device it opened.** A stream stays on the device that was the
    default when it opened until that device is lost.
    `IMMNotificationClient`, to follow the default as it changes, is left
    for a later task.
- **Consequences:**
  - Good:
    - Windows plays sound. On this machine's default device,
      `cargo run -p nadir-platform --example audio` reports 101 periods,
      0 underruns and 30.0 ms of latency each second, and
      `cargo xtask soak --audio --minutes 1 --silent` gives 6,012
      callbacks, 0 underruns, 0 late callbacks (the longest gap 10.6 ms),
      a mix p99 of 459 µs (4.6% of the 10 ms period), and `soak: ok`.
    - Every channel count from one to eight opens there at 8, 44.1, 48
      and 384 kHz.
    - The thread's loop is tested against a fake device and a fake clock:
      the fill before the start, underruns, stalls, each call's failure,
      the times of the tries while there is no device, and the stop. Two
      `#[ignore]`d tests drive the real default device: every channel
      count at every rate, and a render made late that is counted as one
      underrun, after which the stream plays on.
  - Bad:
    - The underrun count is read, not reported. A buffer found empty may
      still be refilled before the system's next read, so the count can
      include a near miss nobody heard; a buffer that empties between the
      padding read and the write goes uncounted.
    - A player who makes other headphones the default in Windows' settings
      keeps hearing the first device until it is lost.
    - The soak cannot read the memory on Windows, as ADR-0052 foresaw
      (`GetProcessMemoryInfo` would read it).
    - Unchecked by a person yet: the example by ear, and a USB device
      unplugged and plugged in again while it plays, which M6.4's Verify
      asks for.
- **Alternatives considered:**
  - Exclusive mode: a shorter path to the speakers, but it takes the
    device from every other program and needs the device's own format.
  - Waking on a timer instead of the device's event: wakes that do not
    follow the device's own periods, so either more wakes or later ones.
  - An underrun counted at the wake, the first build: the stale signal
    hides a late write, as the context says.
  - The `Pro Audio` task, of a higher priority: meant for audio programs,
    and the plan chose `Games`.
  - Opening the device at its own mix format (`GetMixFormat`) and
    resampling in `nadir-audio`: more code, and the contract gives the
    mixer the rate it asked for.
  - `IMMNotificationClient` now: it needs a COM object of Nadir's own,
    which Windows calls on threads of its own, and losing the device
    already covers an unplugged one.
- **Revisit when:** the user's unplug check finds that the stream does not
  open the new default device within a second; a player reports that the
  sound stays on the old device after they change the default; or the
  soak counts underruns on Windows that nobody hears, or a player hears
  crackles that it does not count.

## ADR-0094 — Windows reads gamepads through XInput, loaded from the system's folder alone: each pad read every poll, an empty slot read again a second after its last read and at most one a poll, any read error taken as an unplug, and no Guide button

- **Status:** Accepted: the user accepted it on 2026-12-04, after
  checking it with a pad (the roadmap's M8.2), with what Microsoft's guide
  recommends for empty slots added to its context and alternatives.
- **Date:** 2026-12-04
- **Context:**
  - `docs/03-platforms.md` ("Gamepads") planned XInput: loaded with
    `LoadLibraryW("xinput1_4.dll")`, or `xinput9_1_0.dll` where that
    fails; `XInputGetState` for each of the four slots each frame; and an
    empty slot read again at most once a second, because reading one is
    slow. Microsoft's guide, "Getting Started With XInput" (read on
    2026-12-04), also advises against reading an empty slot every frame,
    and recommends checking for new controllers every few seconds
    instead. The plan left open where the DLL is looked for, how the
    reads of empty slots are spread, which errors mean an unplug, what a
    pad is named, and how the axes map.
  - A bare name given to `LoadLibraryW` is looked for in the program's own
    folder before the system's, so a file of that name placed beside the
    game would be loaded in place of Windows' own XInput, and would run
    its code in the game.
  - ADR-0065 (gamepads on Linux, M8.1) set the contract that Linux keeps:
    a `GamepadId` is never reused, a pad's events add up to its state, and
    an unplugged pad lets its buttons go and sets its axes to 0 before it
    is disconnected. ADR-0074 (M8.5) makes each backend give a pad's state
    a name and a family; XInput reads only Xbox pads and pads that act as
    one.
  - ADR-0090 (`safe fn` in `dynlib!` tables) asked that the functions of
    the first table for Windows be checked for `safe`: this is that table.
- **Decision:**
  - **Loading.** `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_SYSTEM32`,
    which looks in the system's folder (`System32`) alone: first
    `xinput1_4.dll`, which every Windows since 8 has, then
    `xinput9_1_0.dll`. The DLL stays loaded until the process exits.
    Without either, a warning says why, and no pad is ever reported. The
    table's one function, `XInputGetState`, is `safe`: XInput checks the
    slot's number, and the `&mut XINPUT_STATE` it writes is valid.
  - **Reading.** Each slot that holds a pad is read at every poll, and
    what changed becomes events. The first poll reads all four slots.
    After it, at most one empty slot is read a poll: of those not read
    for a second, the one that has waited longest. With no pad plugged
    in, that is four reads a second, one a frame.
  - **Unplugging.** Any error from reading a pad's slot, not only
    `ERROR_DEVICE_NOT_CONNECTED`, means the pad is gone: events let its
    buttons go and set its axes to 0, then `GamepadDisconnected` follows,
    and the slot waits a second before it is read again. A pad plugged in
    again is a new pad, with a new id, as on Linux.
  - **Ids.** They count from 1 and are never reused. Once none is left, a
    pad that connects is left out, and a warning says so once.
  - **Names and family.** XInput gives no name, so a pad is named
    "XInput controller" and its slot's number, 1 to 4. Every pad is of
    the Xbox family.
  - **Axes.** A stick's negative values are divided by 32,768 and the
    rest by 32,767, so each end reaches -1 or 1 exactly and the center
    stays 0. Its y is negated, as XInput's +Y is up and the engine's is
    down. A trigger's 0 to 255 is divided by 255. Deadzones stay
    `nadir-input`'s (ADR-0073).
  - **Guide.** Never reported: only the undocumented `XInputGetStateEx`
    has its bit, and `nadir-sys` declares only documented functions.
- **Consequences:**
  - Good:
    - Windows reads gamepads behind the same API as Linux: the facade
      and `nadir-input` need no change.
    - A DLL of XInput's name beside the game is never loaded in place of
      the system's.
    - Empty slots cost about four reads a second, one a frame, rather
      than four every frame. A pad plugged in is seen within a second and
      four frames, at most.
    - The reader is tested against a fake XInput and a fake clock, and
      one test reads the system's XInput. Of 16 bugs planted by hand in
      it, all fail the tests.
  - Bad:
    - No Guide button on Windows: a game that binds it gets nothing
      there, and its button prompts should not ask for it.
    - Every pad is of the Xbox family and is named only by its slot, so a
      PlayStation pad that a driver makes act as an Xbox pad is prompted
      as one.
    - Four pads at most, and DualSense and Switch Pro pads without such a
      driver are not read: HID stays in the backlog
      (`docs/03-platforms.md`).
  - Follow-up: the check with a pad (M8.2's `⏳` line), and nadir-sys's
    two XInput tests, which this machine's Application Control policy did
    not let run.
- **Alternatives considered:**
  - `LoadLibraryW` with a bare name, as planned: it looks in the
    program's folder before the system's, as the context says.
  - Linking `xinput.lib`: the game would not start where
    `xinput1_4.dll` is missing, instead of playing on without pads.
  - Windows.Gaming.Input: it reads more kinds of pad, but needs WinRT's
    activation and many more interfaces declared by hand, and calls the
    game back on threads of its own.
  - `XInputGetStateEx`, for the Guide button: undocumented, so Windows
    may change it or take it away.
  - Reading every due empty slot in the same poll: up to four slow reads
    in one frame, each second.
  - Reading each empty slot every few seconds, as Microsoft's guide
    recommends: a pad plugged in could take that long to be seen, and the
    plan's once a second already costs one read a frame at most.
  - Taking only `ERROR_DEVICE_NOT_CONNECTED` as an unplug: a pad whose
    slot gives another error would stay connected, its state frozen.
- **Revisit when:** the check with a pad finds a button, an axis or the
  unplug wrong; a player reports a pad that Windows sees but Nadir does
  not, which would bring HID out of the backlog; a frame's profile shows
  the read of an empty slot as a hitch; or Microsoft documents a way to
  read the Guide button.

## ADR-0095 — The crates go to 0.5.0

- **Status:** Accepted
- **Date:** 2026-12-05
- **Context:**
  - `v0.4.0` tags `af17ec2`, the raise to 0.4.0 (ADR-0066), and all 15
    crates are on crates.io at 0.4.0 (checked 2026-12-05). crates.io
    takes a version only once, and the tag ruleset keeps a pushed tag
    from being moved or deleted (ADR-0036).
  - 53 commits have landed on `main` since: game states, saves and the
    settings file (M9.1, M9.3, M9.4, M9.7), the menu kit (M9.2), paths
    and enemy AI (M9.5), crash reports (M9.6), pad bindings and button
    prompts (M8.4, M8.5), drawing, sound and gamepads on Windows (M2.6,
    M6.4, M8.2), the field's level (M9.8, not ticked yet), fixes to the
    OS bindings, the site's rebuild (ADR-0088), and the toolchain's move
    to Rust 1.100.0.
  - Some of them break code built against 0.4.0, among them:
    - the facade's `Error` becomes `#[non_exhaustive]` and is no longer
      `Eq` (ADR-0067);
    - nadir-input's `Binding`, `BindErrorKind` and `InputError` gain
      variants, and none of them is `#[non_exhaustive]`, so a `match` on
      one stops compiling (ADR-0073);
    - the level file goes to version 2, and version 1 is refused
      (ADR-0078);
    - nadir-sys's Objective-C senders become `extern "C-unwind"`, and
      nadir-gfx refuses a vertex buffer offset that is not a multiple of
      4 (ADR-0089);
    - seven Xlib functions take `&Display`, `PeekMessageW` takes
      `&mut MSG`, and `GetClientRect` is gone (ADR-0090);
    - and nadir-platform's `ModalFrame` gains `surface` and a lifetime,
      and can no longer be compared with `==` (ADR-0092).
  - Cargo takes any 0.4.x as compatible with 0.4.0, and would give it to
    code that asks for `0.4` at its next `cargo update`. ADR-0089 asks
    that its breaks be released as 0.5.0, for this reason, and ADR-0090
    and ADR-0092 add theirs to that release.
  - `make release` refuses a `VERSION` other than `v` and HEAD's
    `[workspace.package]` version, and one that `origin` already has; the
    workflow's gate refuses a tag other than that version. With the
    workspace at 0.4.0, whose tag `origin` has, no tag gets through
    either.
  - The user asked on 2026-12-05 for the update for the 0.5.0 release.
- **Decision:**
  - **Every crate goes to 0.5.0**, `[workspace.package]`'s version and
    each of the 14 in `[workspace.dependencies]`, with the workspace's
    packages in `Cargo.lock`, as `cargo xtask crates` checks. The next
    release is `make release VERSION=v0.5.0`.
  - The 15 crates' READMEs, the repository's README, `AGENTS.md`'s
    status, the facade's crate docs, `docs/05-release.md`, the
    `Makefile`'s examples and the project details of
    `.claude/rules/commits.md` name 0.5 (`nadir_engine = "0.5"`,
    `v0.5.0`), and the cook's cache examples name nadir-cook 0.5.0.
  - As in ADR-0066, these keep the versions they name, as history: the
    roadmap's notes, the earlier records, the diagrams' "as of" lines,
    and `docs/05-release.md`'s "from 0.4.0" and "new in 0.4.0" for
    nadir-audio and nadir-debug. Test data that names 0.4.0, such as the
    save fixture's game version and the site's sample build, keeps it:
    it stands for any version, not the workspace's. The example
    "Version 0.4" in `.claude/rules/rust.md` stays, as Doctrina's rules
    are kept unchanged outside their project details.
  - This supersedes only ADR-0066's version.
- **Consequences:**
  - Good:
    - `v0.5.0` is a tag neither `origin` nor crates.io has, so
      `make release` and the gate take it once CI passes on its commit.
    - Code that asks for `0.4` takes none of the breaks above until it
      asks for `0.5`.
    - The follow-up of ADR-0089, ADR-0090 and ADR-0092, a release at
      0.5.0, can be met.
  - Bad:
    - A game on 0.4 edits its `Cargo.toml` to move, even where nothing it
      uses changed.
    - Crates whose changes since 0.4.0 break nothing go to 0.5.0 too, as
      the workspace keeps one version (ADR-0036).
    - The 0.4 line ends at 0.4.0.
  - Follow-up, for a maintainer:
    - Merge the raise to `main`, wait for CI to pass on that commit, then
      run `make release VERSION=v0.5.0` (`docs/05-release.md`, "Making a
      release"), and work through its release checklist.
    - This release makes no new crate, as all 15 exist on crates.io, so
      the token no longer needs `publish-new`, and crates.io's trusted
      publishing can replace it (`docs/05-release.md`, "Setting it up,
      once", step 4). Whether to switch is the maintainer's choice.
- **Alternatives considered:**
  - 0.4.1: Cargo takes it as compatible with 0.4 and gives it to code
    that asks for `0.4`, breaks and all, which ADR-0089 rules out; and the
    user asked for 0.5.0.
  - Leaving the version at 0.4.0: `make release` and the gate refuse
    every tag until it changes.
  - Only the crates that changed: the workspace's one version (ADR-0036)
    and `cargo xtask crates` require all of them to agree.
- **Revisit when:**
  - the crates reach 1.0, when a break needs a major version;
  - or the crates stop sharing one version.

## ADR-0096 — Crash reports give the program's load address and the backtrace in full; `cargo xtask dist` keeps Linux's symbols in a release archive, read by `cargo xtask symbolicate` with binutils' `addr2line`; M11.4 split, with macOS's part moved to M1.6

- **Status:** Accepted: the user chose its four open points on
  2026-12-06 (listed in the context), and accepted the rest on 2026-12-06
- **Date:** 2026-12-06
- **Context:**
  - M11.4 asks for Windows minidumps, symbols archived per build hash, and
    `xtask symbolicate <report>` "using external tools".
    `docs/05-release.md` named `llvm-symbolizer` for Linux, `atos` for
    macOS and WinDbg or `cdb` for Windows minidumps, and asked that each
    tool's availability be checked when the task is built.
  - A crash report's backtrace was `Backtrace::force_capture()` in std's
    short form (ADR-0071). That form prints a frame whose symbol std
    cannot find as `<unknown>`, with no address, and never prints
    addresses. `cargo build --release`, which `cargo xtask dist` runs,
    keeps no debug information (cargo strips it when `debug` is off), so
    a released program's frames have names but no files or lines, and no
    tool can look them up later.
  - Checked on 2026-12-06 on the agent's machine (Pop!_OS 24.04, x86_64):
    - `llvm-symbolizer` is not installed, and the toolchain's
      `llvm-tools` component (Rust 1.100.0) has none;
    - binutils 2.42's `addr2line` is installed. Given a release build
      with `debug = "line-tables-only"`, it named the function, file and
      line of addresses printed by a copy stripped with
      `objcopy --strip-debug`, once each address was made an offset from
      the program's load address, read from `/proc/self/maps`;
    - with `split-debuginfo = "packed"`, the plan in
      `docs/05-release.md`, the program keeps its line tables, and the
      `.dwp` beside it cannot be read without them.
  - Nothing sets `NADIR_BUILD_HASH` until M11.1 (ADR-0071, the user's
    choice), so no build hash exists to file symbols under.
  - M11.4 touched nadir-sys, nadir-platform, the facade, xtask, the
    sandbox and the release build: more than the three crates that
    `CLAUDE.md` gives a task before it counts as scoped wrong.
- **Decision** (the user chose the split, `addr2line`, the version and
  target as the key, and macOS's part in M1.6, on 2026-12-06):
  - **The split:** a new task, M11.3, does the work Linux can check end
    to end: everything below. M11.4 keeps the Windows minidumps and
    Windows's part of symbolication: `program_load_address` from
    `GetModuleHandleW(NULL)`, the `.pdb`s in the symbols archive, and
    `cdb` in `symbolicate`, for reports and `.dmp` files. M1.6 takes
    macOS's part: `program_load_address` from `_dyld_get_image_header`,
    the `.dSYM`s, and `atos`. M11.12 waits for M11.3 too.
  - **The report:** a `Program:` line after `Thread:` gives the program's
    file name, its target as `<arch>-<os>` (`std::env::consts`), and its
    load address: `Program: sandbox, x86_64-linux, loaded at
    0x5e48d247c000`, or `loaded at an unknown address` where the system
    does not say. The file name stands alone, without its folder, which
    can hold the player's user name. The backtrace is std's full form
    (`{:#}`, what `RUST_BACKTRACE=full` prints): every frame, each with
    its address.
  - **`nadir_platform::program_load_address()`:** the address of the
    first byte of the running program's file in memory. On Linux it reads
    `/proc/self/maps`: the mapping that holds this function's code names
    the program's file; the load address is the start of that file's
    mapping of offset 0, the last such at or below the code. It needs no
    `unsafe`. It returns `None` on Windows until M11.4, and on macOS until
    M1.6. The facade reads it once, when `App::run` sets the panic hook.
  - **The symbols archive:** `cargo xtask dist` on Linux builds with
    `debug = "line-tables-only"` (through `--config`, for its build
    only), lays out copies of the programs stripped with
    `objcopy --strip-debug`, and packs the programs as built into
    `nadir-<version>-<triple>-symbols.tar.gz`, beside the release's
    archive, with a `README.txt`. Its version and target are its key,
    until M11.1's hash. The release workflow uploads every file of
    `target/dist`, so each release publishes it.
  - **`cargo xtask symbolicate REPORT [--symbols DIR]`:**
    - reads the report's engine version, `Program:` line and backtrace;
    - finds `nadir-<version>-<triple>-symbols.tar.gz` in `DIR`
      (`target/dist` if not given), and unpacks it with `tar` into
      `target/symbolicate`;
    - refuses a program that is not position-independent (ELF type
      `ET_DYN`), as its offsets would not be its addresses;
    - runs `addr2line -a -f -i -C` once, over each frame's address less
      the load address, less one (as std does, to name the call rather
      than the instruction after it);
    - and prints the report with the functions, files and lines below
      each frame, inlined calls included. A frame of another library
      resolves to nothing, and stays as it is.
    - It refuses a report of Windows (until M11.4) or macOS (until M1.6),
      or one whose load address is unknown, saying why.
  - **The tools:** binutils' `addr2line` and `objcopy` join the OS tools
    that `xtask` runs (`docs/02-dependency-policy.md`).
- **Consequences:**
  - Good:
    - A released Linux program's report maps to its functions, files and
      lines, inlined calls included, with the symbols its release
      published.
    - The shipped programs carry no debug information, as before.
    - No new `unsafe`.
    - binutils is the package whose linker Rust's Linux targets already
      need, so the tools are there wherever the programs are built.
  - Bad:
    - The full backtrace is longer than the short one: it keeps std's
      frames before and after the game's, and names keep their hashes
      (`std[c60ef17cbf7de79f]::…`).
    - A report from a build that `dist` did not make has no archive to
      read.
    - Local `dist` builds of one version and target overwrite each
      other's symbols. Releases do not, as a version is tagged once.
    - Each Linux release gains an archive of symbols, and `dist` builds
      take longer, as every crate is compiled with line tables. On
      x86_64 Linux at 0.5.0 (2026-12-06), the archive is 8.7 MB, holding
      the sandbox at 20.9 MB and the cook at 12.3 MB unstripped, while
      the shipped copies are 4.2 MB and 2.0 MB, and the game's archive
      3.3 MB.
  - Follow-up: M11.4 (Windows), M1.6 (macOS), and M11.1, whose hash would
    key the archive better than the version.
- **Alternatives considered:**
  - `llvm-symbolizer`, the spec's choice: it reads PDB and dSYM files
    too, so one tool could serve all three systems; but it needs LLVM
    installed apart from Rust and the system.
  - Shipping the line tables in the programs: reports would name files
    and lines with no tool at all, but every program would grow, and
    carry the build machine's paths.
  - `split-debuginfo = "packed"`: the `.dwp` cannot be read without the
    program's own line tables.
  - The short backtrace plus a list of addresses: two copies of every
    frame.
  - The program's end address in the report too: on aarch64, segments
    aligned to 64 KiB can leave gaps between the program's mappings, so
    its memory is not one span, and frames of other libraries resolve to
    nothing anyway.
  - `dist` setting `NADIR_BUILD_HASH` now: reverses the user's choice in
    ADR-0071.
  - A DWARF reader in xtask: far more code than calling a tool that every
    Linux toolchain has.
- **Revisit when:**
  - a released program's report does not symbolicate with its archive;
  - binutils' `addr2line` cannot read the debug information a new Rust
    writes;
  - or M11.1 sets the build hash.

## ADR-0097 — The studio (M12) is built from Nadir's own code, not Cargobay's crates, and takes Cargobay's IDE style: its workbench's layout and its jabbott.dev theme

- **Status:** Accepted: the user chose both points on 2026-12-06
- **Date:** 2026-12-06
- **Context:**
  - ADR-0070 (the studio, M12, a development GUI for assets, LDtk
    levels, the demo and bug tickets) builds the studio from the
    engine's own parts: the facade's window, nadir-debug's immediate-mode
    UI, the codecs, and no third-party crate. Its look is jabbott.dev's
    palette, motifs and type, read from the site's stylesheet on
    2026-11-18: text at 16 px and 1.65 line height, corners cut at
    10 px, and, in M12.1, a shell of a sidebar of pages (Assets, Levels,
    Demo, Tickets, Settings) and a status bar. None of M12 is built.
  - ADR-0084 (every crate that only the user's accounts own and publish
    is first party), accepted after ADR-0070, lets Nadir use such a
    crate from crates.io, by an exact pin, once the user approves it.
  - Cargobay (<https://github.com/jabbott-iii/Cargobay>), called Tidepool
    when ADR-0087 named it the IDE for a game's scripts and for mods, is
    the user's own integrated development environment (IDE) in Rust,
    with no third-party crates, at version 0.1. ADR-0087 keeps it a
    program of its own: no Nadir crate depends on a Cargobay crate, and
    it rejected Cargobay's crates inside Nadir.
  - Cargobay has its own UI toolkit, `cargobay-ui`: a retained widget
    tree (widgets kept from frame to frame, where nadir-debug's
    immediate-mode UI declares its widgets again each frame), drawn by
    `cargobay-gui` on the CPU, with its own TrueType rasterizer. Its
    theme, `cargobay-dark`, follows jabbott.dev, and its contrast is
    checked against WCAG AA. Its shell lays the window out as an IDE: a
    title strip with a teal glow rule; an activity bar (a column of
    icons down the left edge, one for each view); a side panel and a
    bottom panel of tabs beside splitters (dividers dragged to resize
    the panes on each side); an editor area; a status bar; and a command
    palette (a search field that finds a command by name and runs it).
    Read at Cargobay's commit `8de6e96` on 2026-12-06, in its
    `docs/subsystems/ui-and-theme.md` and `docs/subsystems/editor.md`
    ("Shell layout").
  - Cargobay's style has the colors M12 lists, with the same values but
    the panel's, and adds some (an error red `#ff8a80`, a status bar
    fill). It differs from M12 in three places:
    - its type is smaller: the UI's body in Saira at 13 px and 1.5 line
      height, the labels of buttons, chips and tabs at 12 px, eyebrows
      (the small labels over a group) and table headers at 11 px, and
      the status bar in JetBrains Mono at 12 px;
    - its buttons are the site's header tiles (a panel's fill in a
      hairline border), with bracket corners in their accent color and a
      glow in one corner, and no widget cuts its corners;
    - and its panel is translucent, `rgba(16,19,21,0.78)`, with
      `#14181a` the solid fill of menus and tooltips.
  - On 2026-12-06 the user asked that M12 be built with first-party code,
    as the rest of the engine is, without centering it on Cargobay, and
    that Cargobay's IDE style stay the studio's UI style. Asked the same
    day, the user chose Nadir's own code over Cargobay's UI crates, and
    Cargobay's layout and theme over its theme alone.
- **Decision** (the user chose both points on 2026-12-06):
  - **Nadir's own code.** ADR-0070's "built from the engine" stands. The
    studio uses the facade's window, nadir-debug's UI, the codecs and
    Nadir's other crates, and no Cargobay crate. The dependency matrix,
    the dependency policy and `cargo xtask deps` do not change. Where the
    studio needs a widget Cargobay has, such as a tab strip, a splitter,
    a tree view or a command palette, Nadir writes its own, in
    nadir-debug's UI or in the studio.
  - **Cargobay's IDE style.** The studio looks and is laid out like
    Cargobay:
    - **Layout:** a title strip with the teal glow rule; an activity bar
      of the studio's pages (Assets, Levels, Demo, Tickets, Settings),
      each an outline icon with a tooltip; a side panel beside a
      splitter, with the page's list (assets by kind, levels, sessions,
      tickets); the main area, with what is open (an asset's preview,
      the level being edited, a ticket); a bottom panel of tabs, with
      the demo's live log, the cook's output, and problems such as
      broken references; a status bar, with the cook's and the demo's
      state as status dots and the project's path; and a command palette
      of the studio's commands. The side and bottom panels can be hidden.
    - **Theme:** `cargobay-dark`'s values, taken into the studio's theme
      for nadir-debug's UI: its colors, its type scale, and its
      components' sizes and states. Saira and JetBrains Mono stay bitmap
      fonts (ADR-0070), baked at Cargobay's sizes.
    - **Reference:** Cargobay's two specs at commit `8de6e96`. Where they
      and ADR-0070's look differ, Cargobay's wins: its type, its tiled
      buttons and its translucent panels.
- **Consequences:**
  - Good:
    - The studio and Cargobay work alike, so someone who writes a game's
      scripts in Cargobay (ADR-0087) and edits its levels in the studio
      moves between two windows with one layout and one look.
    - M12 waits on nothing outside Nadir: no Cargobay release, no crate
      to approve, and no second repository's versions to follow.
    - Cargobay's spec already settles sizes, states and contrast, so
      M12.1 copies values instead of designing them.
  - Bad:
    - Nadir writes again what Cargobay has built: the shell, tab strips,
      splitters, lists, tree views, tables, dialogs, tooltips, toasts and
      the palette, in an immediate-mode UI where Cargobay's is a retained
      tree. M12.1's shell grows, and the studio's later tasks each build
      the widgets they need.
    - The two copies of the style can drift apart. Nothing checks the
      studio against Cargobay, and a change to Cargobay's theme reaches
      the studio only when someone carries it over.
    - Each type size is a bitmap font of its own, baked ahead of time,
      where Cargobay rasterizes its fonts at any size.
  - Follow-up, in this change: M12's opening and M12.1 in
    `docs/roadmap.md`, and ADR-0070's status line.
- **Alternatives considered:**
  - Cargobay's UI crates in the studio (`cargobay-ui`, `cargobay-gui`,
    `cargobay-font`), first party under ADR-0084: the studio would match
    Cargobay by construction, but Nadir's releases would follow
    Cargobay's versions, the studio would carry a second window, renderer
    and font stack beside the engine's, and ADR-0087 rejected Cargobay's
    crates inside Nadir. The user chose Nadir's own code.
  - Cargobay's theme alone, with M12.1's sidebar of pages: less to build,
    but the studio would not work like Cargobay. The user chose the
    layout too.
  - ADR-0070's look as it stood, from jabbott.dev's stylesheet: the user
    asked for Cargobay's IDE style.
- **Revisit when:**
  - Cargobay changes its theme's values or its shell's layout after
    commit `8de6e96`, and the studio must choose whether to follow;
  - the user wants the studio built on Cargobay's UI crates, taken from
    crates.io as ADR-0084 requires;
  - or the widgets the studio needs make M12.1 touch more than three
    crates.

## ADR-0098 — Windows writes a minidump of each native crash, from a filter of unhandled exceptions whose dump a thread started beforehand writes, with a report's head as its comment, then ends the process without Windows Error Reporting; `cargo xtask dist` keeps Windows's PDBs, and `cargo xtask symbolicate` reads Windows reports and dumps with cdb

- **Status:** Accepted: the user chose its four open points on
  2026-12-07 (marked "the user's choice" below), and accepted the rest
  on 2026-12-07
- **Date:** 2026-12-07
- **Context:**
  - M11.4, as ADR-0096 split it, asks for `SetUnhandledExceptionFilter` →
    `MiniDumpWriteDump`, from `dbghelp.dll` loaded out of the system's
    folder, into `crashes/<ts>.dmp`, named in `unseen.txt`;
    `program_load_address` on Windows from `GetModuleHandleW(NULL)`; the
    `.pdb`s in the symbols archive; and `cdb` in `symbolicate`, for
    reports and `.dmp` files.
  - A native crash, such as an access violation or a stack overflow, is
    no panic, so the panic hook (ADR-0071) never sees it. On Windows it
    ended in Windows Error Reporting (WER), whose report the game can
    neither find nor tell the player of.
  - A thread whose stack overflowed has a few KiB left, the guard page's,
    while `MiniDumpWriteDump` needs far more. Microsoft advises writing a
    dump from another process, or else from another thread.
  - DbgHelp is not thread-safe. Std's backtraces
    (`Backtrace::force_capture`, which the panic hook uses) call DbgHelp's
    symbol functions under a lock of std's own, which the engine cannot
    take.
  - `std::process::abort` ends a process on Windows through
    `__fastfail`, which calls no filter; and Windows does not call the
    filter while a debugger is attached.
  - Cargo builds a release program with `/DEBUG:NONE` when its profile
    keeps no debug information. With `debug = "line-tables-only"`, the
    MSVC linker writes a PDB (a program database) beside the program,
    which the program names by its file's name alone
    (`/PDBALTPATH:%_PDB%`), and cargo lists it among the artifact's files.
  - The session that built this runs Linux: the Windows code is
    type-checked with `cargo clippy --target x86_64-pc-windows-msvc`, but
    not run.
- **Decision** (the user chose the dump's comment, what it holds, how the
  process ends, and `--debug-crash` on 2026-12-07):
  - **The comment** (the user's choice): each dump holds a report's head
    as its comment, the stream `CommentStreamW`, which debuggers show and
    `symbolicate` reads: `Nadir crash dump`, then a report's `Game:`,
    `Engine:`, `Time:`, `System:`, `GPU:` and `Program:` lines.
  - **What a dump holds** (the user's choice): `MiniDumpNormal |
    MiniDumpFilterModulePaths`: every thread's stack and registers, the
    exception and the thread that raised it, and the modules, each by its
    file's name alone, without its folder, which can hold the player's
    user name. No heap.
  - **How the process ends** (the user's choice): once the dump is
    written, the filter returns `EXCEPTION_EXECUTE_HANDLER`. The process
    exits with the exception's code (`0xC00000FD` for a stack overflow),
    with no other handler and no WER.
  - **`--debug-crash`** (the user's choice): the sandbox, with `dev`,
    overflows its stack two seconds in, by recursing in safe code, as
    `--debug-panic` panics. The facade's test forces a stack overflow in
    a child process on Windows, and checks its exit code, its dump and
    `unseen.txt`.
  - **`nadir_platform::set_crash_dump_handler(handler)`**, on every
    system. On Windows it loads DbgHelp from the system's folder
    (`LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_SYSTEM32`), starts a
    thread of its own, `crash-dumps`, and sets the filter. On a crash, the
    thread that crashed only takes a lock, wakes the writer, and waits, up
    to 30 seconds; the writer calls the handler with a `CrashDump`, whose
    `write(file, comment)` calls `MiniDumpWriteDump`. A thread that crashes
    meanwhile waits too; a crash of the writer ends the process at once. A
    second call replaces the handler and sets the filter again. On Linux
    and macOS it does nothing and returns `Ok`: core dumps and macOS's
    crash reports keep those crashes.
  - **The facade:** `App::run` sets the handler with the panic hook, once
    in a process; if that fails, it logs a warning and the game runs
    without dumps. The handler takes the crash context with `try_lock`,
    so that it writes no dump rather than wait on a lock the crashed
    thread holds, and writes `crashes/<stamp>.dmp`, a new file, named in
    `unseen.txt` as a report is. The next launch's notice speaks of a
    crash dump, or of reports and dumps.
  - **`program_load_address` on Windows:** `GetModuleHandleW(NULL)`, the
    address of the program's own module.
  - **`cargo xtask dist` on Windows** builds with line tables, as on
    Linux. It ships the programs as built, since their debug information
    is in the PDBs, not in them, and packs the programs with their PDBs
    (`nadir_cook.pdb` and `sandbox.pdb`, as the programs name them) and a
    `README.txt` into `nadir-<version>-<target>-symbols.zip`.
  - **`cargo xtask symbolicate`** tells a dump from a report by its first
    bytes, `MDMP`, and reads a dump's comment for its version and program.
    For a report or a dump from Windows, it finds the `.zip`, unpacks it,
    and runs cdb, the console debugger of Debugging Tools for Windows,
    from `%ProgramFiles(x86)%\Windows Kits\10\Debuggers\<x64|arm64>`. Its
    symbol path and image path are the unpacked folder alone: no symbol
    server, and none of the `_NT_` variables, so it downloads nothing.
    - A report: cdb opens the program as a dump (`cdb -z`), at the base
      its PE headers ask for. Each frame inside the program, by the size
      the headers give, is asked with `ln` at that base plus its offset,
      its address less the load address, less one; its function, file and
      line are printed below the frame.
    - A dump: its comment is printed, then what cdb gives for
      `.lastevent`, `.ecxr` and `kn 0x100`: the exception, the registers
      of the thread that raised it, and up to 256 frames of its stack,
      with their files and lines.
    - It refuses a report or a dump from Windows on another system, as
      cdb runs on Windows alone.
  - **The tools:** cdb joins the OS and SDK tools that `xtask` runs
    (`docs/02-dependency-policy.md`). DbgHelp is a system DLL, loaded as
    XInput is (ADR-0094).
- **Consequences:**
  - Good:
    - A native crash on Windows leaves a file, which the next launch tells
      the player of, which says which build wrote it, and which the
      release's symbols read.
    - The dump holds no folder of the player's and no heap: what the game
      held in memory beyond its stacks and registers stays out.
    - Windows reports symbolicate as Linux's do.
    - The new `unsafe` is three blocks in `nadir-platform`: loading
      DbgHelp's table, calling `MiniDumpWriteDump`, and calling
      `GetModuleHandleW`.
  - Bad:
    - The filter replaces any filter set before it, and never calls it,
      and WER no longer sees the game's native crashes.
    - A crash at the moment another thread captures a std backtrace, as a
      panic's report on another thread does, can call DbgHelp from two
      threads at once.
    - A crash under a debugger, or through `process::abort`, writes no
      dump.
    - The `crash-dumps` thread waits, idle, for the process's life.
    - Each Windows release gains a symbols archive, whose size is not
      measured yet, and its `dist` builds take longer.
    - cdb must be installed: Debugging Tools for Windows is an optional
      feature of the Windows SDK. Whether CI's Windows runners have it was
      not checked, and xtask's test that runs cdb fails without it.
    - The cdb output that `symbolicate` reads (`ln`'s lines, `kn`'s
      frames) was written from Microsoft's documentation, not from a run.
    - The DbgHelp structs' layouts were worked out from
      `minidumpapiset.h`'s declarations and its packing to 4 bytes, not
      checked against the SDK.
  - Follow-up: the Windows checks in M11.4's `⏳` line; M11.1, whose hash
    would key the archive better than the version.
- **Alternatives considered:**
  - Writing the dump on the thread that crashed: after a stack overflow
    it has a few KiB of stack.
  - Starting the writer's thread at the crash: a new thread in a crashed
    process allocates, and takes the loader's lock.
  - A watchdog process that writes the dump from outside, as Microsoft
    advises: a second program to ship and start, for crashes this filter
    handles.
  - `SetThreadStackGuarantee`, to leave the crashed thread more stack:
    every thread would need it, those std starts included.
  - Returning `EXCEPTION_CONTINUE_SEARCH`, so that WER runs after the
    dump: the user chose to end quietly.
  - `MiniDumpWithDataSegs`, or a full dump: more of the player's data, and
    larger files.
  - The report's head in a text file beside the dump: two files to keep
    together.
  - A minidump and PDB reader in xtask: far more code than cdb.
  - `llvm-symbolizer`, which reads PDBs: ADR-0096 set it aside, as it
    needs LLVM installed.
- **Revisit when:**
  - a dump from a release does not open in cdb or WinDbg with its
    symbols;
  - a crash writes no dump, or waits the 30 seconds;
  - `symbolicate` finds no frame of a Windows report with the build's
    own symbols;
  - or a library the game uses needs its own filter of unhandled
    exceptions called.

## ADR-0099 — A nightly workflow fuzzes each parser for 30 minutes with the smoke fuzzer, under a 4 GiB cap on its address space; coverage-guided fuzzing with `cargo fuzz` (policy item 29) is rejected; the fuzzer stays without the allocation counter

- **Status:** Accepted: the user made the three choices in the decision
  on 2026-12-07
- **Date:** 2026-12-07
- **Context:**
  - M11.7, the security pass, asks for a nightly fuzz smoke of 30 minutes
    for each parser, a review of the limits in every loader, and the
    user's decision on item 29 of the build-or-buy register in
    `docs/02-dependency-policy.md`. M5.2's note on M11.7 (ADR-0028) asked
    for one matrix job per target, a `timeout-minutes` past 30,
    `NADIR_SEED` from the run's id so that each night tries new inputs,
    and `fuzz/crashes/` uploaded when a job fails. `cargo xtask
    fuzz-smoke` has 19 targets: 19 × 30 minutes is 9.5 hours, past the 6
    hours a job may run on GitHub's hosted runners.
  - Item 29 proposed coverage-guided fuzzing (a fuzzer that measures
    which code each input reaches, and keeps the inputs that reach new
    code): `cargo fuzz` with `libfuzzer-sys`, in a `fuzz/` workspace kept
    out of the main one, dev-only, never linked into the game. Both are
    third party: the user's accounts publish neither. `cargo fuzz`'s
    default build passes flags of nightly Rust (`-Z`), where Nadir pins a
    stable toolchain; `libfuzzer-sys` compiles LLVM's libFuzzer from its
    C++ sources; and a workspace of its own has its own `Cargo.lock`,
    which `cargo xtask deps` does not read. The policy's criterion 3
    ("dev-only tooling with no reasonable equivalent") could allow it.
    `.claude/rules/dependencies.md` allows a third-party dependency only
    when it is impossible to avoid, and coverage guidance can be written
    in-house, as a large piece of work.
  - The fuzzer does not count allocations (M3.5's note on M11.7). The
    counter lives in nadir-platform, under its `dev` feature, and the
    dependency matrix (`docs/01-architecture.md`) lets xtask depend on
    nadir-core and nadir-codec only. A normal dependency of xtask's on
    nadir-platform with `dev` would break the rule that `dev` is turned on
    only from a `[features]` table or a dev-dependency (`docs/04-quality.md`,
    "Allocation counter"): Cargo merges the features that the packages of
    one build ask for, so any `--workspace` build that includes xtask
    would carry the counter. Running the targets in a test binary that
    links nadir-platform, as the goldens draw in GL test binaries
    (ADR-0017), means moving the fuzzer, about 4,600 lines with its
    tests, out of xtask.
  - Without the counter, an allocation sized from a length the input
    claims goes unseen unless it fails, and on Linux it seldom fails:
    the kernel overcommits memory, so a `Vec::with_capacity` of several
    gigabytes that is never written to succeeds.
- **Decision** (the user chose to reject item 29, to cap the memory in CI
  rather than wire the counter, and to run each target for 120 s locally
  in this task, on 2026-12-07):
  - **Item 29 is rejected.** The smoke fuzzer of ADR-0028 stays Nadir's
    only fuzzer. Coverage guidance written in-house goes to the
    roadmap's backlog, with a trigger.
  - **The nightly workflow,** `.github/workflows/nightly.yml`:
    - It runs each day at 03:17 UTC, and by hand (`workflow_dispatch`).
      GitHub's docs say scheduled runs at the start of an hour are the
      most likely to be delayed or dropped.
    - Its job `fuzz` has one matrix job per target, on `ubuntu-latest`,
      which do not cancel each other (`fail-fast: false`), each limited
      to 45 minutes.
    - Each job checks out with `persist-credentials: false`, installs
      the pinned toolchain with `rustup`, builds xtask, then runs `cargo
      xtask fuzz-smoke --target <target> --secs 1800` with
      `NADIR_SEED` set to the run's id: a new seed each night, and the
      same one when a run is run again, which then tries the same
      inputs.
    - The fuzz step runs under `ulimit -v 4194304`, a cap of 4 GiB on
      the process's address space. The build runs before it, outside the
      cap, since the compiler needs more.
    - When a job fails, it uploads `fuzz/crashes/` as the artifact
      `fuzz-crashes-<target>`.
    - The token may only read the repository (`contents: read`), and the
      workflow uses `actions/checkout` and `actions/upload-artifact`
      alone, both pinned by commit SHA (ADR-0032). It keeps no cache:
      each job builds xtask afresh, since 19 jobs saving one cache key
      would race.
    - A test in xtask checks that the workflow's list of targets is the
      fuzzer's, so that a new target is fuzzed each night too.
  - **The allocation counter stays out of the fuzzer.** The cap stands in
    for it: an allocation the cap refuses aborts the run with Rust's
    `memory allocation of <n> bytes failed`, and the job fails. The input
    is not saved, but the run's seed, which the fuzzer prints, makes the
    same inputs again.
  - The rest of the nightly list in `docs/04-quality.md` (the benchmarks,
    property tests with random seeds, a full cook) is not part of this
    decision, and has no task yet.
- **Consequences:**
  - Good:
    - Each night fuzzes every parser for 30 minutes, 9.5 hours in all,
      on GitHub's runners, which cost a public repository nothing.
    - No new dependency, no new edge in the dependency matrix, no
      `unsafe`, and a stable toolchain.
    - A finding's input is kept as an artifact, and the seed makes the
      run again.
  - Bad:
    - The fuzzer has no coverage feedback: it reaches deep code only
      through its seeds, the checksums its targets repair, and chance.
    - An allocation below the cap, such as 256 MiB taken from a length a
      few bytes of input claim, still goes unseen; the limits review of
      M11.7 and each parser's tests are what check those.
    - A run the cap aborts saves no input; finding it means running the
      seed again by hand.
    - The targets are listed twice, in `TARGETS` (`xtask/src/fuzz.rs`)
      and in the workflow, which the test ties together.
    - GitHub turns off a public repository's scheduled workflows after 60
      days without activity in it.
    - A stalled runner can hold an input past the 2 s hang limit and
      report a hang that is not one: in M11.7's local runs, on a machine
      that was swapping, one `qoi` input took 1.8 s, and the same inputs
      took 0.4 ms at most when run again alone.
  - Follow-up:
    - M11.7 is ticked once the nightly runs have run clean and their
      logs are recorded (its `⏳` line).
    - What M11.7's review of the limits found is fixed in M11.8, the
      game's loaders, and M11.9, the development tools' inputs, split
      from M11.7 on 2026-12-07 (the user's choice).
- **Alternatives considered:**
  - Approving item 29: refused by `.claude/rules/dependencies.md`, and
    it would bring a nightly toolchain, a C++ build, and a `Cargo.lock`
    that `cargo xtask deps` does not read.
  - Evaluating `cargo fuzz` first (`/evaluate-dependency`): it would leave
    item 29 open, and M11.7 with it.
  - Writing coverage guidance now: on stable Rust, the counters of
    `-C instrument-coverage`, or the callbacks of LLVM's SanitizerCoverage,
    are reached only through linker symbols and `unsafe`, which the user
    avoids where they can; about 2 to 4 weeks of work.
  - The fuzz targets in a test binary with the counter, or a new edge from
    xtask to nadir-platform: see the context.
  - One job that fuzzes every target in turn: 9.5 hours, past the 6-hour
    limit of a job.
- **Revisit when:**
  - a bug in a parser reaches a player, or is found by hand or by review,
    of a kind the nightly runs could have found;
  - a nightly run hits the cap on an input that the parser accepts within
    its limits;
  - or GitHub turns the schedule off for inactivity.

## ADR-0100 — JSON and KBJ count the trees they build against `max_decoded_bytes`

- **Status:** Accepted: the user chose it on 2026-12-08
- **Date:** 2026-12-08
- **Context:**
  - M11.7's review of the limits (ADR-0099) measured, on x86_64 Linux, that
    a `Value` of nadir-codec's JSON is 32 bytes, and that a KBJ list of
    524,289 `null`s, a file of 524,297 bytes, decodes to a list whose
    buffer is 33,554,432 bytes: 64 times the file. `json::parse` and
    `kbj::decode` bounded only the depth, each string's bytes and each
    list's entries, so the tree they build had no bound of its own.
  - A save's payload may be `max_decoded_bytes` (256 MiB by default), so
    a save a player downloads could decode to about 16 GiB, and so could a
    KBJ file in a pack. The overview assumes machines with 4 GB of memory
    (`docs/00-overview.md`).
  - M11.8's "Decide first" asked whether to count the tree against
    `max_decoded_bytes` in both decoders, to lower the payload a save may
    claim, or both.
- **Decision** (the user chose the first on 2026-12-08):
  - `json::parse`, `kbj::decode` and `kbj::encode` count the bytes of the
    tree they build: `size_of::<Value>()` for the top value and for each
    item of an array, `size_of::<(String, Value)>()` for each member of an
    object, and the bytes of each string, keys included. On Nadir's
    targets, which are all 64-bit, those are 32 and 56 bytes. The sum is
    the size of the tree's buffers at their exact lengths.
  - The first value that takes the sum past `max_decoded_bytes` is refused
    with a new error, `TooLarge { limit }`, in `json::ErrorKind`,
    `kbj::ErrorKind` and `kbj::EncodeErrorKind`. KBJ counts an array's
    or an object's entries when it reads their count, before it reads
    them; JSON counts each entry as it starts.
  - `ksav::parse` passes its limits to `kbj::decode`, so a save's payload
    and its tree are each bounded by `max_decoded_bytes`. `ksav::encode`
    checks the payload's size first and then its tree, the order its
    reader checks them in.
  - The payload a save may claim is not lowered.
- **Consequences:**
  - Good:
    - A JSON or KBJ file decodes to at most `max_decoded_bytes` of
      values, 256 MiB by default, whatever it claims; KBJ refuses a count
      that would pass it before reading the entries.
    - No file format changes: no version is bumped, and no fuzz seed is
      rewritten.
  - Bad:
    - A break in nadir-codec's API: three enums that are not
      `#[non_exhaustive]` gain a variant, so a `match` over them outside
      the crate must handle it. The workspace is at 0.5, before 1.0, when
      a break is allowed with its record (`AGENTS.md`, rule 6).
    - Lists grow by doubling while they are read (JSON's from empty,
      KBJ's past the 1,024 entries it reserves ahead), so their buffers
      can hold as much again in spare room: the memory a tree takes can
      reach about twice the budget, plus the allocator's own overhead.
    - A tree always takes more bytes than its KBJ, at least 32 a value
      against at least 1, so the tree is the tighter limit on a save: a
      save whose payload is exactly `max_decoded_bytes` can no longer be
      read whole. The payload's own check stays, as the check made before
      the CRC-32 and before anything is decoded.
  - Follow-up: the rest of M11.8.
- **Alternatives considered:**
  - A lower limit on a save's payload alone: no API break, but a save of
    16 MiB could still decode to 1 GiB, and KBJ files in packs or loose
    files would keep the 64-fold growth.
  - Both, with saves limited to 64 MiB: nobody has measured how large a
    real game's saves get, so the number would be a guess.
  - A new field of `Limits` for the tree: one more number to choose, and
    a break in `Limits`, which games construct.
  - Reserving each list's whole count once it is counted: a hostile file
    could then reserve the whole budget with a few bytes, which the bound
    on what KBJ reserves ahead (`MOST_RESERVED`) and its test exist to
    prevent.
- **Revisit when:**
  - a game's own level, save or cooked file is refused by the budget;
  - the memory measured for a file the budget accepts passes twice the
    budget;
  - or Nadir adds a target that is not 64-bit.

## ADR-0101 — The development tools bound what they read: the cook reads regular files of at most 512 MiB, the resampler rises by 48 times at most, `symbolicate` reads 1 MiB and 1,024 frames and escapes control characters, and the engine indents a panic's message

- **Status:** Proposed; its first decision, the message's indentation, is
  the user's choice of 2026-12-09
- **Date:** 2026-12-09
- **Context:**
  - M11.7's review of the limits found gaps in what the development
    tools read, which M11.9 closes: the cook's own sources and outputs,
    and the crash reports that `cargo xtask symbolicate` reads, which
    players send. The roadmap's M11.9 lists them.
  - The cook read each file whole with `fs::read`. Its scan takes a FIFO
    (a named pipe), a socket or a device for a file, and opening a FIFO
    waits until a program writes to it, so one in the source folder hung
    the cook. A WAV's reader skips chunks it does not know, so a WAV's
    file could be 4 GiB, which made the spec's figure for a sound job's
    memory, about 1.5 GiB, untrue.
  - `pcm::resample` took any rise in rate. Music skips the game's size
    check, so a WAV of 1 Hz below `audio/music/`, cooked to 384 kHz, asked
    for 512 MiB and about 110 s of work (estimated in the review).
  - `ldtk::parse_level` sorted the project's definitions and levels for
    each level file, so a project read whole took time that grew with the
    product of its definitions and its level files.
  - BMFont's lines had no bound on their `key=value` pairs, and its glyph
    limit counted the fallback glyph (`char id=-1`) only when its line came
    after the other glyphs'.
  - `symbolicate` read a report's first 16 MiB, untested; looked up every
    frame; printed the report's control characters as they were; and took
    the frames after the first line that reads `Backtrace:`, which a
    panic's message, written as it was, could hold. On Windows, cdb would
    look for a program's PDB at the path that the program's headers name,
    which a dump's modules copy, so a hostile dump could have it connect
    to a share.
  - On 2026-12-09 the user was asked how a message should be kept from
    faking the `Backtrace:` line.
- **Decision** (the user chose the first on 2026-12-09):
  - The engine writes each line of a panic's message indented by two
    spaces, and its empty lines empty, so that no line of the message
    reads `Backtrace:`. `symbolicate` still takes the first line that
    does.
  - The cook reads only regular files, of at most 512 MiB (as many bytes
    as a WAV's samples may take as `f32`), refusing another as
    `CookError::Config`, naming it: a FIFO, a socket or a device before it
    is opened, a larger file before it is read, and a file that grows as
    it is read once it passes 512 MiB; what was opened is checked again.
    No `CookError` variant is added, as ADR-0049 did, since `CookError` is
    not `#[non_exhaustive]`. The cook reads its own cache and outputs the
    same way, and writes over one that is not a regular file.
  - `pcm::MAX_RISE`, 48 as `MAX_FALL` is, bounds a rise: `pcm::resample`
    refuses more with `ErrorKind::TooFarUp`, a new variant of a
    `#[non_exhaustive]` enum, and the cook refuses a WAV more than 48
    times below the rate it is cooked to as `CookError::Config`, before
    the resample.
  - `ldtk::LevelReader::new(&Project)` sorts a project's definitions and
    the `iid`s of its levels saved apart once, and its `parse` reads each
    level file; the cook reads a project's level files with one.
    `parse_level` stays, as a reader made for one file.
  - BMFont's `max_entries` bounds the pairs of each line, refused at the
    first pair past it, and the fallback glyph counts among the glyphs
    wherever its line is. Both are `TooManyEntries`, as `bmfont::ErrorKind`
    is not `#[non_exhaustive]`.
  - The atlas packer is left as it is: measured on x86_64 Linux, an
    i7-11800H, in release, 1,000,000 frames of 20–60 px pack in about
    1.1–1.4 s, and doubling the frames about doubles the time.
  - `symbolicate` reads a report's first 1 MiB and looks up its first
    1,024 frames, and says after its summary when it left any of either.
    Before anything is printed, each control character but a tab, in a
    report, a dump's comment, what was found of a frame or what cdb says
    of a dump, is written as `\u{…}`, as Rust escapes it. cdb runs with
    `-sicv` (`SYMOPT_IGNORE_CVREC`), so that it looks for PDBs in its
    symbol path alone.
- **Consequences:**
  - Good:
    - No source or output can hang the cook, and neither the cook nor
      `symbolicate` reads more of a file than its cap; a sound job holds
      about 1.5 GiB at most.
    - A report's message can no longer pass for its backtrace, and its
      text cannot move the terminal's cursor or retitle its window.
    - No file format changes, and no public API breaks:
      `pcm::ErrorKind` is `#[non_exhaustive]`, and `LevelReader` and
      `MAX_RISE` are new items.
  - Bad:
    - Reports written before this change, whose messages are not
      indented, can still fake the line.
    - A sound below 1,000 Hz is no longer cooked to 48 kHz. A game that
      calls `pcm::resample` itself, for a rise of more than 48 times, now
      gets an error.
    - A 32-bit float WAV within a header's size of the samples' 512 MiB is
      refused for its file's size, not its samples'.
    - The cook's test of the most frames a sound holds writes a WAV of
      179 MB, and takes about 9 s and 530 MB in a debug build.
  - Follow-up: M11.9's check on Windows, by hand, that `symbolicate`
    on a dump whose module names a share does not connect to it.
- **Alternatives considered:**
  - For the `Backtrace:` line, a reader that takes the last such line, or
    the first after the message: the log's records, after the backtrace,
    can hold that line too, and a message's end cannot be told from its
    blank lines.
  - A new `CookError` variant for a file that is not regular: a break in
    the cook's API for a refusal that `Config`, naming the file, already
    states.
  - Bounding the rise in the cook alone: `pcm::resample` is public, and
    the game's own conversion calls it too.
  - Replacing control characters with U+FFFD, or dropping them: either
    hides which character the report held.
  - Refusing a report over 1 MiB: its backtrace, which comes before the
    log, can still be read from its first 1 MiB.
- **Revisit when:**
  - a real asset is refused by the cook's 512 MiB or its 48 times;
  - a report the engine wrote passes 1 MiB, or its backtrace 1,024
    frames;
  - the check on Windows finds cdb still reaching for a share;
  - or a terminal is found to act on characters that are not control
    characters, such as those that reorder text.

## ADR-0102 — One spawn, level or save makes at most 64 MiB of values through prefabs, a setting of `PrefabLibrary`

- **Status:** Accepted: the user chose it on 2026-12-09
- **Date:** 2026-12-09
- **Context:**
  - A prefab's values are made again for each entity spawned of it: its
    components are reflected anew, with its bases' and the entity's
    overrides applied (ADR-0038). M11.8's review measured, in the test
    profile on x86_64 Linux, 77–88 ms and 4 MB for each entity of a prefab
    of 1,000,000 integers, so a level of 1,000 such entities would take
    about 80 s and 4 GB (derived). The prefab's file is bounded by the
    codecs' limits, but nothing bounded how often it is made.
  - M11.10, split from M11.8 on 2026-12-08, the user's choice, asked to
    count each prefab's values once and refuse a level or save whose
    entities take more than a budget. Its "Decide first" asked for the
    budget's value, and whether it lives in nadir-scene or in
    `nadir_codec::Limits`, whose new field would break code that names
    every field.
  - The sandbox's six prefabs take 966–1,370 bytes of values each,
    counted as below, and its level has 27 entities.
- **Decision** (the user chose the first two options asked on 2026-12-09):
  - The budget is a setting of `PrefabLibrary`: `work_budget()` and
    `set_work_budget(bytes)`, with a named default,
    `DEFAULT_WORK_BUDGET`, of 64 MiB.
  - It counts bytes of values as nadir-codec counts a tree against
    `max_decoded_bytes` (ADR-0100): 56 for each component and each member
    of an object, 32 for each item of an array, and the bytes of each
    name and string, so that a long string is not free. Each prefab's
    count, `Prefab::work`, is taken once, when the library adds it.
  - An entity costs its prefab's count and its bases', plus its own
    overrides', a save's entity's components among them. The entities of
    one `spawn`, `spawn_level` or `restore` share the budget, and the
    entity that would pass it is refused, before any of its values is
    made, with a new variant, `PrefabError::OverBudget { source, at,
    prefab, budget }`; the call then spawns none, as on any error. An
    entity of a save with no prefab does not count: its components are
    the save's own, bounded by the payload (ADR-0100).
- **Consequences:**
  - Good:
    - A level or save makes at most 64 MiB of values through prefabs,
      whatever it holds: measured on an i7-11800H under Linux, 20
      entities of a prefab of 100,000 integers, 64,002,460 bytes, spawned
      in 126–144 ms in the test profile and 32–44 ms in release, and the
      21st is refused.
    - The budget holds about 48,000 entities of the sandbox's largest
      prefab, more than nine times the overview's 5,000 entities.
    - No API breaks: `PrefabError` is `#[non_exhaustive]`, and the new
      items are added beside the old. No file format changes.
  - Bad:
    - A game whose levels make more through prefabs is refused until it
      raises the budget; the error names the budget and the entity.
    - An entity's overrides are walked once more, to count them, before
      they are reflected: one allocation for an entity with overrides,
      none without.
  - Follow-up: none.
- **Alternatives considered:**
  - A fixed constant of nadir-scene, as `MAX_EXTENDS` is: no game or
    tool could raise it.
  - A field of `nadir_codec::Limits`: a break in a type games construct,
    and a third crate changed.
  - 256 MiB, as `max_decoded_bytes`: about 650–740 ms at worst in the
    test profile, estimated from M11.8's measurement, and up to 256 MiB
    of component data made. 16 MiB: about 11,000 entities of 1.4 KB, tight
    for a large level of heavier prefabs.
  - Counting values rather than bytes: a prefab of one string of 1 MiB
    would count as one value, and copy 1 MiB for each entity.
  - Making each prefab's components once and copying them for each
    entity: components need not be `Clone`, and the copies would take
    the same memory.
- **Revisit when:**
  - a game's own level or save is refused by the default budget;
  - spawning within the budget is measured above 100 ms in release on the
    min-spec machine M11.6 records;
  - or reflection gains a cost that the bytes do not follow, such as a
    type whose value is much larger than the data it is read from.

## ADR-0103 — The asset server's workers hold at most twice their count of files ahead of the main thread, unless set, and read past it while the main thread waits for them

- **Status:** Proposed
- **Date:** 2026-12-09
- **Context:**
  - The asset server's job channel and its result channels are
    unbounded, and its 1–4 workers (ADR-0030) decoded every job queued
    whether or not the main thread made the results. M11.8's review noted
    that a QOI of one color, 8,192 pixels a side, is about 1.08 MB on disk
    and 256 MiB decoded, so 64 such pages make 16 GiB if the main thread
    stalls (derived).
  - M11.10 asked for a bound on the decoded assets waiting for the main
    thread, "such as twice the workers' count (about 2 GiB at 256 MiB
    each), without changing the `Asset` trait". The trait's decoded type is
    opaque, so the bound counts files, not bytes.
  - The main thread blocks on the workers in two places:
    `finish_all_loads`, and `load_now` of a path a worker is still
    decoding. A file waited for there can be queued behind files that
    hold every place, which only the main thread can make: a plain bound
    would wait for good.
- **Decision:**
  - The workers share a gate of `read_ahead()` places: twice the workers
    that started, unless `AssetServer::set_read_ahead(files)` changes it,
    and 1 at least. A worker takes a place once it has a job, before it
    reads the file. The result keeps the place, as a permit stored beside
    the decoded value, until the main thread makes the asset or drops the
    result: a later read's, an unloaded asset's, or a failure. Reloads
    take places as loads do.
  - While the main thread waits for a worker, in `finish_all_loads` or
    `load_now`, the workers take places past the limit.
  - A file read on the main thread (`load_now` of a new path, or no
    worker started) takes no place. Dropping the server closes the gate,
    so a worker that waits for a place goes, and drops its job.
- **Consequences:**
  - Good:
    - A main thread that stops finishing holds at most `read_ahead()`
      decoded assets: 2 GiB with four workers at 256 MiB each. A test
      counts the decoded values alive and finds three at most, with a
      read-ahead of 3, of ten loads and of ten reloads.
    - No break: the `Asset` trait is unchanged, and `read_ahead` and
      `set_read_ahead` are new methods. Each finish's own time falls,
      since it makes fewer assets.
  - Bad:
    - A finish makes at most `read_ahead()` of the files the workers
      read, so many small files load over more frames. On an i7-11800H
      under Linux, in release, the load storm's 1,000 images of 64 × 64
      pixels took 125 frames and 138–144 ms with a read-ahead of 8,
      against 5–8 frames and 7.5–11.3 ms with none; at 60 frames a
      second, 125 frames are about 2 s. The slowest finish fell from
      0.77–1.56 ms to 0.09–0.21 ms. A game can raise the read-ahead
      behind a loading screen.
    - While the main thread waits, the workers read every file queued
      before the one waited for, as they did before.
    - A worker holds a job while it waits for a place.
  - Follow-up: whether the facade's `Loading` state (M9.1) raises the
    read-ahead while a level loads, measured on a level of the real game.
- **Alternatives considered:**
  - Bounding the bytes decoded: needs each decoded value's size, which
    the `Asset` trait does not give.
  - Giving the place back when the main thread takes the result, not
    when it makes it: a finish takes every result each frame, so a slow
    main thread would again hold every decoded file waiting for the
    budget.
  - Dispatching jobs from the main thread only while places are free:
    no worker waits, but a job starts only at the next frame, and the
    same waits need the limit lifted.
  - A larger default, such as 32: up to 8 GiB at 256 MiB a file, past
    the overview's 4 GB machine.
- **Revisit when:**
  - a game's level takes noticeably longer to load with the bound than
    without, measured;
  - the `Asset` trait gains a way to say how large a decoded value is;
  - or a test or a game finds a wait of the main thread's that the gate
    holds for good.

## ADR-0104 — A second game, `games/fleet`, pulls in the space fleet study's engine gaps, planned as M13 to M15 and M17 to M19 after the studio; stats and rules become engine crates

- **Status:** Accepted: the user made the choices below on 2026-12-10,
  and approved the plan on 2026-12-11.
- **Date:** 2026-12-11
- **Context:**
  - `docs/space-fleet-games.md` (2026-12-10) studies two space fleet
    games on Nadir, and lists 22 engine gaps (G1 to G22) and two shared
    gameplay libraries: L1, stats and modifiers, and L2, rules, dialog
    and scoped memory. It scheduled none of them.
  - On 2026-12-10 the user asked for roadmap tasks from it, after the
    studio's (M12), with scripting and mods near the back while
    Lunite finishes.
  - The overview's rule is that the game pulls features in, and a
    subsystem isn't done until the sandbox uses it. The sandbox is a
    top-down adventure that rotation, polygon hulls, steering, campaign
    modes and zooming out don't fit.
  - Asked that day, the user chose a small fleet game to pull the
    features in; G17's data tables kept for the game's own data; the
    optional gaps G13 (post-processing), G14 (2D lighting) and G22
    (larger worlds) planned; and L1 and L2 as engine crates, where the
    study had recommended writing them in a game first.
- **Decision** (the user chose these on 2026-12-10):
  - A second game, `games/fleet` (a working name): a small
    single-player space fleet game in layer 6, not published, which
    pulls in M13 to M15 and M17 to M19 as the sandbox pulls in the rest.
    It takes the studies' mechanics, not their content.
  - Six milestones after the studio in the roadmap, each ending with a
    task in the fleet game: M13 (rotation, polygon hit shapes, blend
    modes, culling, debug drawing for games), M14 (saved timers,
    particles, strips, steering), M15 (the game UI toolkit and world
    views), M17 (data tables, authored shapes, stats), M18 (game speed,
    modes and groups, graph routes, the zooming camera, rules), and M19
    (post-processing, lighting, saves that survive content changes,
    larger worlds).
  - Their tasks depend only on what they use, not on the studio's last
    task, so they can be worked while the release and the studio wait
    for macOS and a playtester (M9.8).
  - L1 becomes `nadir-stats` (M17.5) and L2 `nadir-rules` (M18.8),
    engine crates whose place each task settles in a record of its own.
  - Data tables (G17) are for the game's own data; mods change data
    through Lunite files (ADR-0105).
- **Consequences:**
  - Good: each gap has a game that uses it and checks it, as the
    overview's rule asks; the specs and the features list plan them;
    there is work to do while the release waits for macOS.
  - Bad:
    - 43 more tasks before scripting.
    - Goal 3's estimate (35,000 to 45,000 lines of Rust at M11) no
      longer describes the engine after M19.
    - A second game to cook and test in CI.
    - Every new shader program needs an MSL twin, from M10.3 or from
      its own task (`.claude/rules/shaders.md`).
  - Follow-up: M13.8 creates the game; each task's `Decide first`
    lines; `/draw-diagrams` as the parts are built.
- **Alternatives considered:**
  - The sandbox pulls the features in: most of the gaps don't fit a
    top-down adventure.
  - Examples and tests only: relaxes the overview's rule that a game
    pulls features in.
  - L1 and L2 written in the fleet game first, as the study recommended:
    the user chose engine crates.
- **Revisit when:** the fleet game is dropped or moved to a repository of
  its own; or a milestone's game task finds that the milestone built a
  gap the game doesn't use.

## ADR-0105 — The first release no longer waits for scripting; scripting (M20) and mods (M21), with all customization in Lunite files, come after the space fleet milestones, and M22 releases them

- **Status:** Accepted: the user made the choices below on 2026-12-10,
  and approved the plan on 2026-12-11.
- **Date:** 2026-12-11
- **Context:**
  - ADR-0075 placed scripting (M20) before the first release: M11.1
    (packaging) waited for M20.5. M20.1 waits for a Lunite release on
    crates.io (ADR-0079, ADR-0086), whose date is still open, and the
    studio (M12) waits for the release (ADR-0070).
  - ADR-0087 made Cargobay the place to write a game's scripts and mods,
    and left mods' design to a record of their own; the backlog's "Mods"
    row waited for M20.5.
  - On 2026-12-10 the user said that modding, like scripting, will use
    Lunite entirely, and that all customization will go through
    Lunite files, so both can stay near the back while Lunite
    finishes; the user also invited changes to the release tasks. Asked
    that day, the user chose to release first.
- **Decision** (the user chose this on 2026-12-10):
  - M11.1 waits for M9.8 alone: the first release ships without
    scripting. This replaces ADR-0075's place before the first release;
    the rest of ADR-0075 stands.
  - The order of work: M11 (the first release), M12 (the studio), M13 to
    M15 and M17 to M19 (ADR-0104), M20 (scripting), M21 (mods), M22 (the
    full release). In the roadmap, M20 follows M19.
  - Mods use Lunite entirely: a mod's manifest, its data changes and
    its hooks are Lunite files, run under the scripts' caps; a mod may
    bring art and sound, which the cook builds. M21 plans mods; its first
    task writes the record ADR-0087 calls for, and settles whether mods
    become a goal in the overview.
  - M22 releases everything since the first release: a performance pass,
    with the scripting budget that M20.5 had asked M11.6 to measure; a
    security pass over mods and the new formats; a modder's guide; and a
    dry run.
- **Consequences:**
  - Good: the first release and the studio don't wait for Lunite;
    scripting and mods arrive together, on data formats that the space
    fleet milestones have settled.
  - Bad: the first release has no scripting, which ADR-0075 wanted; a
    second round of release work (M22).
  - Follow-up: dated notes on M11.1, M11.6, M20, M20.3 and M20.5;
    ADR-0075's status line; the backlog's "Mods" row becomes M21.
- **Alternatives considered:**
  - The studio, then the space fleet milestones, then the release:
    changes ADR-0070's order, with the studio after the release.
  - One release at the very end: nothing ships until Lunite is ready
    and every milestone is done.
  - Keep the release waiting for scripting (ADR-0075): blocks the
    release and the studio on Lunite.
- **Revisit when:** Lunite's crates.io release (ADR-0086) comes before
  M11.12 is done, or a game must ship with scripts in its first release.

## ADR-0106 — Entities turn: `Transform` and `Parent` gain a rotation, `Sprite::rotation` is an offset from its entity's, and the tick turns by a `sin_cos` of nadir-core's own, the same bits on every system; saves stay at version 1

- **Status:** Accepted: the user made the three choices below on
  2026-12-11; the rest is the plan of M13.1, which the user approved that
  day (ADR-0104).
- **Date:** 2026-12-11
- **Context:**
  - M13.1 builds the space fleet study's G1 (`docs/space-fleet-games.md`):
    `Transform { position, rotation }`, a `PrevTransform` that keeps the
    angle, a `Parent` whose offset turns with its parent, and sprites drawn
    turned. Its "Decide first" asked whether `Sprite::rotation` stays
    absolute or becomes an offset from the entity's, and whether
    `Transform` gets a scale.
  - `nadir::parent_offsets` runs in the tick, and turning a child's offset
    needs a sine and a cosine. ADR-0025 keeps one `hashes.txt` for Linux,
    Windows and macOS by keeping the platform's `sin`, `cos` and `atan2`
    out of tick systems: they call each system's math library, whose
    results may differ in the last bit. The roadmap's plan did not say how
    to turn offsets within that rule, so the user was asked on
    2026-12-11.
  - `Transform` and `Parent` are public in `nadir_engine`, which crates.io
    gets, and both are saved. Reflection gives a member that a value
    leaves out its default, and warns of a member its type does not have.
- **Decision** (the user chose the first three on 2026-12-11):
  - `Sprite::rotation` is an offset: a sprite is drawn turned by its
    entity's rotation plus its own.
  - `Transform` has no scale.
  - nadir-core gains `math::sin_cos(angle: f32) -> (f32, f32)`, built in
    `f64` from `+`, `-`, `*`, `/` and `floor` alone, which round alike on
    every system, then rounded to `f32`: it takes away the nearest multiple
    of π/2, by a π/2 split into a high part of 31 significant bits and the
    rest (up to two more steps for angles past 2^22 × π/2), and sums the
    Taylor series to the 13th and 14th powers. It is within one unit in the
    last place for angles up to 2^22 × π/2 in size. `Vec2::rotate` turns by
    it, and tick systems may use both; the platform's functions stay out
    of them (ADR-0025).
  - As M13.1 planned: `Transform { position, rotation }`, in radians,
    clockwise on screen, never wrapped; `PrevTransform` keeps the angle,
    and frames interpolate it the short way round, `prev +
    angle_delta(prev, current) × alpha`. `Parent { entity, offset,
    rotation }`: the offset is in the parent's frame, and the child's
    rotation is its parent's plus its own, along chains of up to 8 steps,
    as before. Frames draw a child where its root is drawn between ticks.
  - Colliders do not turn: a box stays aligned with the axes, and a
    collider's offset is not turned. M13.4 gives polygon colliders their
    entity's rotation.
  - Saves stay at version 1 of the format (`ksav::VERSION`). `Transform`
    is saved as `{"position": [x, y], "rotation": r}` and `Parent` as
    `{"entity": id, "offset": [x, y], "rotation": r}`; a value without a
    `rotation`, as every save written before M13.1 has, gives 0. The file
    and its payload keep their shape, and nothing needs migrating, so a
    new version would change nothing that a reader does. An engine of
    version 0.5.0 that reads a save written now warns of the unknown
    member and loads it without its rotations. The engine's version 1
    fixture, `crates/engine/tests/saves/v1.ksav`, which `Saves::save`
    wrote at commit 8556768 before this change, loads with every rotation
    0.
  - The world hash covers the rotation, as it covers every reflected
    member. The stored fixtures this changes, both in
    `crates/engine/tests/determinism/`:
    - `hashes.txt`, blessed twice. First with the test's game as it was:
      the whole hash and the `Transform` column changed in all 601 rows,
      as every `Transform` gained a member, and every other column stayed
      the same, so the simulation's results had not changed. Then with
      the game's walkers spinning and every tenth carrying a flag that
      turns with it (21 entities with a `Parent`, a chain of two among
      them), so that the stored hashes cover turning: `Transform` and
      `Parent` changed, and `Collider` and `Pickup` from the first pickup
      on, as the flags hold entity slots the pickups had; `Velocity`,
      `Player`, `SaveId`, `Facing`, `Sprite`, `Animator`, `Score`,
      `Dashing` and `Walker` did not.
    - `replay.nrpl` is unchanged both times: the game's input is the same.
  - The break in `nadir_engine`'s public API, which the 0.5 series allows
    with this record: `Transform` and `Parent` each gain a public field,
    so a struct literal of either stops compiling (`Transform::at` gives
    rotation 0), and `Sprite::rotation` means an offset where it meant the
    angle drawn. `Vec2::rotate` in nadir-core may give other last bits
    than before on some systems; `math::sin_cos` is an addition.
- **Consequences:**
  - Good: a game keeps no heading of its own: children such as turrets
    turn with their parent, and a turning entity is drawn turning smoothly
    between ticks. A replay of turning entities hashes alike on every
    system, which CI's runs of the determinism test on Linux, Windows and
    macOS check, with `sin_cos`'s test of the bits of 16 angles. Old saves
    load.
  - Bad:
    - Struct literals of `Transform` and `Parent` in games break.
    - `sin_cos` took about 23 ns a call against 10 ns for the standard
      library's, in a release build on an i7-11800H (a million calls, x86_64
      Linux); an angle of 0 returns at once. Its `f64` inside is explicit,
      as `core.md` asks of `f64` in hot paths.
    - `Vec2::from_angle`, `Vec2::angle` and `Affine2`'s angles still call
      the platform, so tick systems still may not use them; there is no
      `atan2` of nadir-core's own.
    - A sprite that must not turn with its entity, such as a shadow, needs
      an entity of its own.
    - Colliders don't turn until M13.4, and only polygons will.
  - Follow-up: M13.2 to M13.4 turn polygons in the tick with `Vec2::rotate`;
    M14.6's steering needs angles in the tick, so it turns by `sin_cos` and
    finds headings without `atan2`, or adds one of nadir-core's own (notes
    on those tasks). The inspector's outline of a sprite stays unturned.
- **Alternatives considered:**
  - `Sprite::rotation` absolute: each game copies the entity's angle into
    its sprites, and loses the interpolation between ticks that G1 is for.
  - A scale in `Transform`: neither study's games need one; it would reach
    saves, the hash, the chains of parents (where a scale and a rotation
    together can shear) and colliders.
  - The platform's `sin` and `cos` in `nadir::parent_offsets`, narrowing
    ADR-0025: a game whose parents turn would replay alike on one system
    only, and the determinism test could not turn children against one
    `hashes.txt`.
  - A `sin_cos` in `f32` alone: within one unit in the last place takes
    tuned polynomials and a three-part π/2; `f64` leaves a margin of about
    10^6 over `f32`'s rounding with the plain Taylor series.
  - Version 2 of the save format, with a migration that adds a rotation
    of 0: the same result as reading a member left out, with a fixture and
    a migration to keep.
  - Turning colliders now: boxes would need to stay unturned for
    move-and-slide anyway, and turned shapes are M13.2 to M13.4's polygons.
- **Revisit when:** CI on Windows or macOS fails `sin_cos`'s test of bits
  or the determinism test's hashes; a game needs a scale; or a profile
  shows `nadir::parent_offsets` or `sin_cos` among a tick's costly
  systems.

## ADR-0107 — The studio's first task, M12.1, no longer waits for the release-candidate dry run (M11.12); the studio's release, M12.12, still waits for M11.2

- **Status:** Accepted: the user chose it on 2026-12-11
- **Date:** 2026-12-11
- **Context:**
  - ADR-0070 (the studio, a development GUI) placed its milestone, M12,
    after the first release, M11, so that the game ships first: M12.1
    depends on M11.12, the release-candidate dry run, and every later
    studio task depends on M12.1 but M12.8, which depends on M9.6 alone.
    ADR-0105 (the first release no longer waits for scripting) kept that
    order: M11, then M12.
  - On 2026-12-11, M11.12 waits on seven unticked tasks, and none can be
    finished on Linux alone: M11.1, M11.2, M11.5, M11.6 and M11.11 wait
    for M9.8's playtester on each OS; M11.4 and M11.9 for checks on
    Windows; and M11.7 for the nightly workflow's runs on GitHub.
  - M12.1 builds the studio's crate, its window, its theme and fonts and
    its shell. It uses what is built: the facade's window, nadir-debug's
    UI, the font pipeline (M7.1) and `cargo xtask golden`. Nothing in M11
    is among what it uses.
  - The user asked for M12.1 that day, and, shown that M11.12 blocks it,
    chose to lift the dependency.
- **Decision** (the user chose this on 2026-12-11):
  - M12.1 depends on nothing in M11. Its `Depends` line names the tasks
    that built what it uses, all done: M7.1 (the cooked font file), M7.6
    (the debug UI in the game) and M9.3 (the settings file, which keeps
    what lasts across runs).
  - M12.12, which makes the studio the core binary of a release, still
    depends on M11.2 (signing and notarization), as before.
  - The rest of ADR-0070 and ADR-0105 stands: the first release does not
    wait for the studio, and the order of work they set holds where a
    task waits on another.
- **Consequences:**
  - Good: M12.1, M12.4, M12.6, M12.8, M12.9 and M12.11 can be done while
    M11 waits for a playtester, Windows, macOS and GitHub, and the
    studio's later tasks follow M12.1 by their own `Depends` lines.
  - Bad: the studio's work comes before the first release in time, which
    ADR-0070 chose against; anything M11's passes change (M11.6's
    measurements, M11.7's security review) may reach code the studio
    already uses, so those passes read the studio's code too once it
    exists.
  - Follow-up, in this change: M12.1's `Depends` line and a dated note
    on it; ADR-0070's status line; the M13 opening's sentence on what
    waits.
- **Alternatives considered:**
  - Keep M12.1 waiting for M11.12: nothing of the studio can be built
    until a playtester, Windows, macOS and GitHub have done their checks.
  - Start with M12.8 (the `diagnostics` feature), which waits for M9.6
    alone: possible without a change, but leaves the studio's shell,
    which every page needs, behind M11.
  - Lift the dependency of the whole of M12, M12.12 included: the studio
    would ship before the game's packages are signed, which M11.2
    builds.
- **Revisit when:** a task of M11 changes the facade's window, nadir-debug,
  or the font pipeline in a way the studio must follow, or the user wants
  the studio's work to stop until the first release.

## ADR-0108 — The studio draws nadir-debug's UI itself, in every build: nadir-debug gains a theme of tokens and the shell's widgets, the facade gives every build the frame's window events and the scale factor, and the shipped game's tree still has no nadir-debug

- **Status:** Accepted: the user chose on 2026-12-11 that the studio
  drives nadir-debug itself, that the facade gains the `UiEvents`
  resource and a `user_dirs` re-export, that the studio keeps the
  window's size but not its position, and that the TrueType files are
  committed in Nadir; on the same day, after reviewing M12.1, the user
  accepted the `ScaleFactor` resource and the `GfxError` re-export,
  added while building it
- **Date:** 2026-12-11
- **Context:**
  - ADR-0070 (the studio, a development GUI) and ADR-0097 (built from
    Nadir's own code, in Cargobay's IDE style) left two designs to M12.1:
    a theme for nadir-debug's UI whose default is the present look, and a
    way to draw that UI outside `dev`.
  - Before M12.1, only the facade drives nadir-debug: `App` holds a
    `DebugUi` behind its `dev` feature, feeds it the window's events and
    draws it over the game. `pub use nadir_debug as debug` exists only
    under `dev`. `cargo xtask release-no-dev` checks that the sandbox's
    tree has no nadir-debug without `dev`.
  - nadir-debug itself has no `dev` feature: any crate may depend on it.
    Its `DebugUi::frame` takes a `DebugInput` and an output size, and
    `Frame::finish` writes into any `UiList`.
  - A frame system sees the world, not the window's events. nadir-input
    already has `UiEvents` (M7.5), a list of the events a UI reads, which
    nothing in the facade filled.
  - The window's size is a resource (`WindowSize`, physical pixels), but
    its scale factor reached only the debug UI, under `dev`. On Linux,
    X11 reads the scale once, from `Xft.dpi`, sizes the window by it, and
    sends no event for it; Windows and macOS send one first.
    `Config::window_size` is in logical pixels.
- **Decision** (the user chose the first point, the facade's
  `UiEvents` and `user_dirs`, and the window's size alone on
  2026-12-11):
  - **The studio drives nadir-debug itself.** It depends on nadir-debug
    directly, without the facade's `dev`, and keeps its own `DebugUi` and
    `DebugInput` in a resource. A frame system feeds the UI the frame's
    `UiEvents`, draws the shell into `RenderFrame::ui`, and acts on what
    was clicked. Its matrix row: the facade, nadir-debug, nadir-codec and
    nadir-core. The sandbox's row and `release-no-dev` are unchanged, so
    the shipped game's tree still has no nadir-debug.
  - **The facade, in every build:** `App` inserts `UiEvents`, cleared and
    filled with the window's events at the start of each frame, before
    the systems run; and `ScaleFactor`, the window's scale factor, set
    when the window opens and from each `ScaleFactorChanged` holding a
    finite factor above 0. It re-exports `user_dirs` and `UserDirs`, for
    a tool's own settings file, and `GfxError`, so that a tool's golden
    test can skip where there is no offscreen context, as the facade's
    does.
  - **A theme of tokens:** `Style` gains Cargobay's roles: secondary,
    muted and lit text; lines and strong lines; a row under the pointer
    and a row picked; the popup, the shade, three states (`ok`, `busy`,
    `error`); the bracket corners' arm, the accent rule's width, the focus
    ring's width, the labels' case, and how far a button's, a tab's or a
    tooltip's text is in from its sides. Text has four styles (body,
    label, eyebrow, mono), each with its own font if one is set. Every
    default leaves the debug UI as it was: no line, bracket or ring is
    drawn at the defaults, a button keeps its width, and the facade's
    golden image is unchanged.
  - **The shell's widgets in nadir-debug:** areas (panes of the screen
    without a title bar), splitters, tabs, tooltips, headings, eyebrows,
    painting by hand, shortcuts of a key and its modifiers (chords), and
    a command palette with ranked search. A debug window still draws over
    every area.
  - **The studio keeps the window's size**, in logical pixels, the panels
    shown and the last project, in `studio.json` in its settings folder,
    written whole through a file renamed over it. A file of a newer
    version is read as the defaults and never written over. The window's
    position is not kept: the backlog holds it.
  - **The fonts:** Saira 1.101 and JetBrains Mono 2.304, TrueType, are
    committed in `tools/studio/fonts/` with their SIL OFL 1.1 texts.
    `tools/studio/make_fonts.py`, run by hand, bakes them with the
    system's FreeType into the BMFont files in `tools/studio/assets/`,
    which are committed too, with the licenses beside them; the cook
    cooks them into `target/cooked-studio`. FreeType is a tool a person
    runs, as LDtk and Aseprite are, not a dependency of the build.
- **Consequences:**
  - Good: the studio is a release build with the full UI, and a game
    built without `dev` has no nadir-debug, as before. The theme leaves
    every existing golden image unchanged. Any tool or game can read the
    frame's events and the scale factor without `dev`.
  - Good: the studio's state across runs is one small JSON file that a
    person can read and edit.
  - Bad: nadir-debug's public API grows (`Style`'s fields, `TextStyle`,
    `LabelCase`, `Axis`, `Chord`, `SplitterResponse`, `Palette` and new
    `Ui` and `Frame` methods), which a later change must keep or break
    with a record. `Style` and the new enums are `#[non_exhaustive]`.
  - Bad: every build of every game fills `UiEvents` each frame, a copy
    of the frame's input events (at most 4,096, in memory reused from
    frame to frame).
  - Bad: the cook warns that the license texts beside the baked fonts
    are not cooked; M12.12 puts the licenses in the release's notices.
  - Follow-up: M12.12 ships the OFL texts in the release's notices; the
    backlog holds the window's position; a game's menus may take the
    theme's tokens later, which no task plans yet.
- **Alternatives considered:**
  - A `studio` feature of the facade that draws the debug UI in a
    release build: the facade would own the studio's UI, and the shipped
    game's check would have a second feature to keep out.
  - A `dev` build of the studio: slower, and with the debug tools'
    console and inspector, which the studio does not need.
  - Reading the window's events through a system the facade gives the
    studio alone: one more API where `UiEvents` already exists.
  - The window's position kept too: X11 places a window as its window
    manager decides, Wayland gives a client no position, and a monitor
    unplugged may leave the window off every screen; the user chose the
    size alone.
- **Revisit when:** a game asks for the theme in its own menus; the
  facade's debug UI and the studio's need the same state (a window's
  place, the palette's commands) twice; or a build of the sandbox
  without `dev` lists nadir-debug in its tree.

## ADR-0109 — M12.4 split in three; the cook reports its jobs as lines of a JSON format of our own, checks without writing and watches by itself; the studio lists assets from that report and checks the engine's own fields for broken references

- **Status:** Accepted: the user chose the split, the report, the asset
  list from the report, and the engine's fields on 2026-12-13, and the
  same day moved the studio's Cook tab from M12.2 to M12.3; the report's
  records, members and names below were written in M12.2, for the user
  to review
- **Date:** 2026-12-13
- **Context:**
  - Roadmap task M12.4 asked the studio for a game's project opened
    through a folder browser of its own; its assets by kind, with
    previews; each cook job's state (up to date, stale, or failed with
    its file and message), "from running `nadir-cook` and its `--watch`
    as processes"; importing a file; and the list of broken references.
  - ADR-0070 (the studio, a development GUI) has the studio run the cook
    as a process, linking neither the game nor the cook.
  - Before M12.2, `nadir-cook` printed lines for people (`cook: <job>: up
    to date`), stopped at its first error, and had no `--watch`:
    `cargo xtask cook --watch` built it once and ran it for each change
    (ADR-0042, M5.14). Its library's `JobReport` said only whether a job
    was cooked.
  - Scoping M12.4 found it would change the studio, nadir-cook,
    nadir-codec (a format the studio reads, and whose fuzz target xtask
    runs, while xtask links only nadir-core and nadir-codec), xtask,
    nadir-debug (an image in the UI, for previews) and the facade (the
    studio's assets server reading a project's cooked files). `CLAUDE.md`
    asks to stop when a task spreads past three crates.
- **Decision** (the user chose each point on 2026-12-13):
  - **The split.** M12.2 (nadir-codec, nadir-cook, xtask): the cook's
    report, `--check` and `--watch`. M12.3 (the studio): a project opened
    through a folder browser, the cook run as a process with each job's
    state in the Cook tab and the status bar, assets listed by kind,
    importing a file, and broken references. M12.4 keeps the previews (a
    texture, a clip playing, a sound through the mixer, a prefab's
    fields) and waits for both.
  - **The report.** `nadir-cook --report` writes, in place of its lines
    for people, one JSON object a line, of a format of our own,
    `nadir_codec::cook_report`, version 1, which the cook writes and the
    studio reads: the report's first line (its version and the cook's);
    then, for each run, its start (a cook or a check), each job (its
    name, kind, state, and its source files, each with its role), the
    files not cooked with why, the warnings, a failure's file and
    message, and its end. nadir-codec checks each line as untrusted
    input, its paths included, and xtask fuzzes the reader.
  - **`--check`:** a run that writes nothing and says which jobs are up
    to date and which are stale, by the cache, as a cook would decide.
  - **A failed cook in a report** is followed by a check, whose jobs it
    reports, the job that reads the failure's file marked failed: the
    cook still stops at its first error, and a check gives the other
    jobs' states without cooking.
  - **`--watch`** moves from xtask into nadir-cook, which cooks in its
    own process on each change, as ADR-0042 describes the watch; with
    `--report`, each cook is a run of the report. `cargo xtask cook
    --watch` runs `nadir-cook --watch`.
  - **The asset list** (M12.3) comes from the report's jobs, their
    inputs' roles, and the files not cooked, so the cook's rules stay in
    one place.
  - **Broken references** (M12.3) are the engine's own fields: a
    prefab's `Sprite` atlas and sprite, its `Animator` clip, and the
    prefab an LDtk entity names, each checked against the cooked output.
  - **nadir-cook's API:** `JobReport::cooked` becomes `state`, a
    `JobState` (fresh, cooked or stale), and `JobReport` gains its
    `kind` and its `inputs`; `check` joins `cook`. Before 1.0 a break is
    allowed with its record (`AGENTS.md`, rule 6): this is that record.
- **Consequences:**
  - Good: each of the three tasks touches at most three crates; M12.2
    is checked from the command line alone, before the studio reads it.
  - Good: the studio reads a contract with a version, not lines meant
    for people, and a newer report is refused, not misread.
  - Good: the watch no longer starts a process for each cook.
  - Bad: nadir-cook's `JobReport` breaks code that builds one or reads
    `cooked`; nadir-codec's API grows by a module.
  - Bad: a failed cook in a report reads every file twice; a failure in
    the checks that come before the jobs (a sidecar, a sprite's name
    taken twice) leaves no job states, since the check fails the same
    way.
  - Bad: a game's own components that name assets are not checked for
    broken references.
  - Follow-up: M12.3 reads the report and runs the watch; M12.4 the
    previews.
- **Alternatives considered:**
  - M12.4 as one task across the studio, nadir-cook, nadir-codec,
    nadir-debug and the facade, as M12.1 spread over four: one long
    change to review.
  - The studio parsing the cook's lines for people and watching by
    itself: no contract, no stale state, and no `--watch` of the cook's.
  - The report's reader in the studio: xtask could not fuzz it, as it
    may not link the studio.
  - The studio sorting assets by its own rules, or linking the cook's
    library: the rules in two places, or against ADR-0070.
  - Any string that looks like an asset path counted as a reference:
    false positives in a game's data.
  - A cook that goes on past a failed job: each job's state from one
    run, but a larger change to the cook, whose checks across jobs (a
    sprite's name, an output's path) assume every job is known.
- **Revisit when:** the studio needs a job's state that the report does
  not give (a job cooking now, its counts, its time); the cook goes on
  past a failed job; or a game's component that names assets needs the
  broken references checked.

## ADR-0110 — The studio previews a project's assets through an asset server of its own, which reads the project's cooked files below a hidden `.project/` folder; nadir-debug draws images; an LDtk project's preview is a summary

- **Status:** Accepted: the user chose the asset server and the summary
  on 2026-12-13
- **Date:** 2026-12-13
- **Context:**
  - Roadmap task M12.4 asks the studio for previews of the assets that
    M12.3 lists: a texture, a clip playing, a sound through the mixer, a
    prefab's fields through reflection; every asset of the sandbox's
    project previewed.
  - A texture is drawn from the GPU, and only the facade's asset server
    can make one: it finishes each load with the facade's GPU device,
    and the renderer finds a texture, and a font's atlas, through that
    server. A sound plays through `Audio` from a handle of that server.
  - That server reads one folder, the studio's own cooked files
    (`target/cooked-studio`, or `assets` beside the program), as the
    facade's `Config::assets` gives it. The project's cooked files are in
    another folder, `<project>/target/cooked/`, and the two share paths:
    each has an `atlas/fonts.kbj`, the studio's of its UI and the
    sandbox's of its menu.
  - nadir-debug's UI drew boxes, lines and texts, and no image.
  - Reflection makes an engine component from a prefab's value with what
    the game sets up: the asset server for a `Sprite`'s atlas, the clips
    for an `Animator`, the collision layers' names for a `Collider`. The
    studio does not link the game, so it has none of the game's set-up.
    Those three are reflected by hand as whole values (ADR-0038), so
    reflection lists no fields for them, and none can be made from an
    empty object.
- **Decision** (the user chose the first two on 2026-12-13; the rest
  follow from them):
  - **An asset server of the studio's own.** After `App::new`, the
    studio puts in place of the facade's server one that reads through a
    source of its own: a path below `.project/` is the project's loose
    cooked file of the rest of the path, and any other path is the
    studio's own file, read from its pack, `game.kpak`, when its folder
    has one, as the facade reads it, or else loose. No cooked file starts
    with `.`, as the cook leaves such names out, so the two never meet.
    The facade does not change.
  - **The studio follows the references in a project's files.** An
    atlas's pages, and a font's atlas, are paths without `.project/`, so
    the studio loads each with the prefix itself. A project's font is
    drawn glyph by glyph as images, not by the renderer, which would
    find its atlas among the studio's files.
  - **nadir-debug draws images:** `Ui::paint_image`, a texture's region
    in a box, cut to the widget's bounds, in its place among the UI's
    shapes. It adds to nadir-debug's API and breaks nothing.
  - **A prefab's fields through reflection:** for each component of a
    prefab, the type the facade registered under its name gives its
    fields, each with its type and doc, from its default (a reflected
    struct made from an empty object is its `Default`); the file's value
    of each field is shown beside it, or the default's where the file
    has none, and a member the type lacks is marked. A type with no
    fields to list, such as the engine's `Sprite`, `Animator` and
    `Collider`, shows the file's members. Each value is then made
    through reflection with no game set-up, as a check: one that does
    not fit says why, and one that needs the game's set-up says how far
    it was checked and what the game reads the rest with. A component
    the studio does not know, one of the game's own, is shown as the
    file gives it. Nothing is loaded.
  - **An LDtk project's preview is a summary** of its levels, read from
    the project's file as the cook reads it: each level's size, its
    layers and their kinds, and its entities by prefab. Drawing a level
    is left to M12.6, which edits levels.
  - The preview loads in the asset server's transient scope, which the
    studio unloads when the preview changes, when a cook's run ends, and
    when another project opens, so a preview always shows the last
    cook's files.
- **Consequences:**
  - Good: M12.4 touches the studio and nadir-debug only; the previews
    load, decode and play a project's assets as a game does, with the
    engine's own loaders and mixer.
  - Good: the studio's files and the project's never share a path, so a
    project may hold any path the cook makes.
  - Bad: the studio repeats the facade's choice between a pack and loose
    files for its own assets, a few lines that must follow the facade's
    if that changes.
  - Bad: a project's text is not drawn by the engine's text renderer.
    The font's preview places its glyphs with the engine's own layout
    (`Font::layout`, markup off) and draws each as an image in the text
    color, at a whole zoom, so it shows the font's glyphs, advances and
    kerning, not text as a game draws it.
  - Bad: the engine's `Sprite`, `Animator` and `Collider` show the
    file's members without types or docs, and their checks stop where
    the game's set-up begins: a `Sprite` is not checked at all, an
    `Animator` up to its clip, a `Collider` up to its first layer's
    name. The Problems tab still lists a missing atlas, sprite or clip
    (M12.3).
  - nadir-debug also gains `Frame::scroll_area_to_top`, so that each
    preview opens at the top of the studio's main area rather than where
    the one before was scrolled to.
  - Follow-up: M12.6 draws and edits levels; M12.9's demo runs the game
    with its own set-up.
- **Alternatives considered:**
  - A facade API that gives the asset server another source or folder:
    the facade's public API changes, and it overlaps M21.1's mounts in
    load order, which a mod's files need.
  - The studio's own files below a hidden folder, and the project's at
    the root: the renderer finds the studio's fonts' atlas by the path in
    the font file, which would then name the project's file.
  - A second asset server for the project: the renderer and the mixer
    take handles of the facade's server alone, and only the facade can
    finish a texture's load.
  - Making each prefab component through reflection, as the game does:
    a `Collider`'s layer names and an `Animator`'s clips come from the
    game's set-up, which the studio does not have.
  - An LDtk project's levels drawn now: more work in M12.4 for a view
    that M12.6 builds anyway.
- **Revisit when:** the asset server gains mounts (M21.1), which could
  read the project's files in place of the studio's source; the facade
  changes how it chooses between a pack and loose files; or the studio
  runs the game's set-up (M12.9's demo), which could make a prefab's
  components as the game does.

## ADR-0111 — M12.6 split: the LDtk writer is M12.5, and writes back only the text of what was edited; the studio edits the values of fields that LDtk's definitions declare, and leaves layers with auto-layer rules to LDtk; reloading a level into the demo moves to M12.9

- **Status:** Accepted: the user chose the split, the round trip byte for
  byte, field values only, and refusing layers with auto-layer rules on
  2026-12-13; ADR-0114 moves the reload into the demo on to M12.10
- **Date:** 2026-12-13
- **Context:**
  - Roadmap task M12.6 asked for an LDtk writer beside nadir-codec's
    reader, which writes back as read what the studio does not edit; the
    editing itself (tiles, the IntGrid, entities and their fields through
    the prefab registry, a level's size, undo and redo); and saving that
    recooks the level and reloads it into a running demo. Its acceptance
    had a project read and written with no edit "unchanged", and the
    reader and writer agreeing on every fuzz input that reads.
  - Scoping it found that it would change nadir-codec (the writer), xtask
    (the `ldtk` fuzz target, which xtask runs), the studio, and most
    likely nadir-debug (drawing on a canvas and dragging over it).
    `CLAUDE.md` asks to stop when a task spreads past three crates, as
    ADR-0109 did for M12.4.
  - The studio launches no demo before M12.9, which needs M12.8's
    `diagnostics` feature. A development build of a game (`cargo dev`)
    already reloads a level whose cooked file changes (M5.17), and the
    studio runs the project's cook with `--watch` (M12.3).
  - The sandbox's `assets/levels/field.ldtk` is 3,360 lines in LDtk's
    own layout: tabs, one tile a line, the IntGrid's cells on one line.
    nadir-codec's JSON parser keeps values, not text: written back, the
    whole file takes another layout, and a number keeps its value but not
    its digits (`0.50` comes back as `0.5`).
  - LDtk 1.5.3's source, read at its tag `v1.5.3` on 2026-12-13
    (`src/electron.renderer/data/`): on load, LDtk reads an entity's
    `iid`, `defUid`, `px`, `width`, `height` and `fieldInstances`, and a
    field's value only from `realEditorValues` (`{"id": "V_Int",
    "params": [3]}`, and `V_Float`, `V_Bool`, `V_String`); it reads no
    member whose name starts with `__`, and computes them all again when
    it saves. A layer has `ceil((pxWid − pxOffsetX) / gridSize)` cells
    across, and a hand-placed tile's `d` is `[cx + cy × cells across]`.
    LDtk trusts a project's saved `autoLayerTiles` when it opens it, and
    makes them again only when their IntGrid or a rule is edited in LDtk.
- **Decision** (the user chose each point on 2026-12-13; the last two
  points follow from them):
  - **The split.** M12.5 (nadir-codec, xtask): the LDtk writer, its
    round trip, and the fuzz check that the reader and writer agree.
    M12.6 (the studio, with what nadir-debug needs) keeps the editor and
    saving, and waits for M12.5. Reloading a saved level into a demo
    that the studio launched moves to M12.9; until then, the cook that
    the studio runs cooks the saved level again, and a `cargo dev` game
    reloads it.
  - **Byte for byte.** The writer replaces, in the file's text as read,
    only the text of what an edit changed: a project or level file read
    and written with no edit is the same bytes, and a saved file's
    difference shows the edit alone. The JSON parser records where each
    value is in its text, for the writer, inside nadir-codec.
  - **Field values only.** The studio edits the values of the fields
    that an entity's LDtk definition declares (`Component__field`, the
    overrides the cook reads), and places only entities of the
    project's definitions. Adding a definition, of a field or of an
    entity, stays in LDtk.
  - **Auto-layers stay LDtk's.** The writer refuses an edit to the cells
    of an IntGrid layer whose definition has auto-layer rules, or that an
    auto-layer with rules reads, and to the tiles of an auto-layer, since
    it cannot apply LDtk's rules and LDtk would trust the stale tiles.
  - **What the writer writes:** for each edit, the members LDtk reads,
    and the `__` members that nadir-codec's reader reads, as LDtk 1.5.3
    computes them; a field's value in both its `__value` and its
    `realEditorValues`.
- **Consequences:**
  - Good: M12.5 touches two crates and M12.6 two or three; the writer
    is checked by tests and fuzzing on Linux before the studio uses it.
  - Good: unknown members, LDtk's layout and the digits of each number
    are kept, so a level saved by the studio differs from the one read by
    the edit alone.
  - Bad: the writer keeps LDtk's derived `__` members right by hand, from
    LDtk's source, and must follow them if LDtk changes; LDtk's own
    members that neither LDtk nor the cook reads (a level's
    `__neighbours` and `__bgPos`, the project's `toc`) are left as read
    until LDtk saves the project again.
  - Bad: LDtk escapes a string in `realEditorValues` twice, a quirk not
    yet checked against LDtk itself, so the writer refuses a string value
    with a backslash, a quote or a control character, a line break
    among them.
  - Bad: a project whose definitions need a new field or entity, or an
    IntGrid with rules, is edited in LDtk for that part.
  - Follow-up: M12.6 builds the editor on the writer, and its manual
    check opens a saved file in LDtk; M12.9 reloads a saved level into
    the demo it launched.
- **Alternatives considered:**
  - M12.6 as one task across four crates: one long change, and a
    criterion (the demo's reload) that only M12.9 can meet.
  - A file that keeps the same JSON value, written whole in a layout like
    LDtk's: simpler, but the first save rewrites the layout of the whole
    file, and numbers lose their digits.
  - Adding field and entity definitions in the studio: new definitions
    with uids from the project's `nextUid`, and LDtk's defaults for each
    of their members, for overrides that LDtk already makes.
  - Editing an IntGrid that has rules, with LDtk's tiles left stale and
    a warning; or LDtk's rules written again in the studio, a rule engine
    of its own.
- **Revisit when:** LDtk ships a version whose files the writer cannot
  round-trip (ADR-0070); a field's string value needs a backslash, a
  quote or a line break (check LDtk's escaping against LDtk); a game
  needs field or entity definitions made in the studio; or a project
  needs an IntGrid with auto-layer rules edited in the studio.

## ADR-0112 — A save's payload reads only with its members in the order the writer writes them; the `ksav` fuzz target compares the save written back as bytes

- **Status:** Accepted: the user chose both on 2026-12-13
- **Date:** 2026-12-13
- **Context:**
  - The nightly fuzz workflow (ADR-0099: each parser fuzzed for 30
    minutes a night) failed in the `ksav` target on December 9, 10 and
    11, 2026 (runs 48221307117, 48464881288 and 48706183721, at commits
    `4733ccc`, `37f5bfb` and `843af90`), each time with "a payload is not
    written back as it was read". Each input, of 61 or 72 bytes, is a save
    whose payload has its members as `entities`, `next_id`, `globals`.
    `ksav::read` took an object's members in any order, and
    `SaveData::to_value` writes them in one, so two files could hold one
    save. The runs of December 12 and 13 found nothing, with other seeds,
    on code that still had the bug.
  - The same check also fails on a save that holds a NaN, found by hand
    on 2026-12-13, not by the runs. KBJ writes every NaN as one quiet NaN,
    `0x7ff8_0000_0000_0000`, so such a save is written back byte for
    byte, but the target compared `Value`s, and a NaN never equals itself.
  - Only nadir-scene writes saves, through `SaveData::to_value`, so every
    save written so far has its members in that order. A migration
    (`Migration`, `fn(&mut Value)`) edits the payload in place before
    `ksav::read` checks it; there are none yet.
- **Decision** (the user chose the first option of each on 2026-12-13):
  - `ksav::read` refuses a payload, or an entity, whose members are not
    in the order `SaveData::to_value` writes them: `next_id`, `globals`,
    `entities`, and `id`, `prefab`, `components`. The error is a new
    `DataErrorKind::OutOfOrder { name, after }`, at the object's path. It
    is the last of each object's checks, after its entities' for the
    payload, so that a file refused before is refused with the same error.
  - The `ksav` fuzz target compares the file written again from the data
    read with the input, as bytes, not `SaveData::to_value()` with the
    payload, as values.
  - The format stays at version 1: no save that the engine wrote is
    refused, and none changes what it holds.
- **Consequences:**
  - Good: every save has one payload, as it has one encoding. The
    target's check holds for a NaN, and for every other value it is as
    strict as before or stricter: it also tells -0.0 from 0.0, which the
    comparison of values takes as equal.
  - Good: the three inputs are seeds in `fuzz/corpus/ksav/`, and four
    vectors in `crates/codec/tests/ksav/` check the order.
  - Bad: a migration must leave each object's members in the writer's
    order (`docs/subsystems/scene.md`, "Saves"), or the save it migrates is
    refused. A save written by another tool, with its members in another
    order, is refused too.
  - `DataErrorKind` is `#[non_exhaustive]`, so the new variant breaks no
    caller.
  - Follow-up: roadmap task M11.7 (the security pass) needs a nightly run
    with no finding on a commit that has this change.
- **Alternatives considered:**
  - The target checks that the data read, written back, reads as the same
    data, whatever the order: rejected by the user, as it loosens the
    check and two files would still hold one save.
  - The reader refuses a NaN: rejected by the user, as a component whose
    float is NaN could then not be saved, and KBJ keeps one NaN on purpose.
  - A version 2 of the format: not needed, as no file the engine wrote
    changes.
- **Revisit when:** a migration needs to add, drop or move a member of
  the payload or of an entity (then decide whether `migrate` puts the
  members back in order before `ksav::read` checks them), or a game needs
  to read saves written by another tool.

## ADR-0113 — M12.8 split: the diagnostics channel's format is M12.7, lines of JSON in nadir-codec both ways; a diagnostics build counts allocations and shows placeholders; each check reports at most once a second

- **Status:** Accepted: the user chose the split, counting allocations,
  one record a second for each check, and placeholders on 2026-12-14
- **Date:** 2026-12-14
- **Context:**
  - Roadmap task M12.8 asks for the facade's `diagnostics` feature: the
    checks the engine runs, the metrics it samples each second, and a
    channel that writes them, with the log's records, to the game's
    standard output, and reads the studio's settings from its standard
    input, bounded so that the game never waits. Its acceptance asks for
    the channel's format to have a fixture, a documented subset and a
    fuzz target, and for the checks' cost to be benchmarked.
  - Read on 2026-12-14, it touches six crates: nadir-codec, for the
    format, which the game writes and the studio reads, as the cook's
    report is (ADR-0109, the cook's report is lines of JSON in
    nadir-codec); the facade; nadir-audio, which counts no stolen voices,
    since the mixer steals a voice on the audio thread; xtask, for the
    fuzz target and for `release-no-dev` to look for `diagnostics`;
    bench; and the sandbox, whose demo build needs a `diagnostics`
    feature of its own. `CLAUDE.md` asks to stop when a task spreads past
    three crates, as ADR-0109 and ADR-0111 did.
  - Allocations a frame, one of the metrics M12.8 lists, are counted only
    by nadir-platform's `dev`, which makes the counting allocator the
    global allocator: each allocation adds to a thread-local count and a
    relaxed atomic one (`crates/platform/src/alloc_counter.rs`). The
    feature does nothing else.
  - A check that finds a fault finds it again each tick for as long as it
    lasts: a `Transform` that is not a number stays so.
  - A failed asset shows its placeholder in a `dev` build and nothing in
    a release build (`OnFailure`).
- **Decision** (the user chose the first option of each on 2026-12-14):
  - **The split.** A new task, M12.7 (codec and xtask: the diagnostics
    channel's format), done first, takes the format, its test vectors,
    its documented subset in `docs/subsystems/assets-and-codecs.md` and
    its fuzz target, `diagnostics`. M12.8 keeps the rest, and depends on
    M12.7.
  - **Allocations are counted.** The facade's `diagnostics` turns on
    nadir-platform's `dev`, the counting allocator alone. A shipped game
    still has neither feature.
  - **One record a second for each check.** A check sends at most one
    record a second: the first fault it found that second, with its
    entity and message, and how many it found in the second. It keeps no
    state for each entity, and allocates nothing while it finds nothing.
  - **Placeholders.** In a diagnostics build, a failed asset shows its
    placeholder, as in a `dev` build, and the assets check reports each
    placeholder shown.
  - Stated to the user with the questions above as the defaults this
    work would follow, and not opposed:
    - The format is lines of JSON, `nadir_codec::diagnostics`, a version
      line first in each direction, read by nadir-codec's JSON reader, as
      the cook's report is.
    - `App::add_diagnostic` exists only with `diagnostics`, as
      `App::add_debug_window` exists only with `dev`; a game gives its
      checks behind a `diagnostics` feature of its own.
    - The log's records reach the channel through
      `nadir_core::log::since`, which reads the log's ring buffer and
      allocates nothing, so nadir-core does not change.
  - **The format, version 1** (M12.7; the spec's "The diagnostics
    channel" has it all): the game writes a `diagnostics` line, then
    `log`, `finding`, `metrics` and `dropped` records; the studio writes
    a `studio` line, then `category`, `check` and `log` records, which
    turn a category or a check on or off, set the least severe level a
    category sends, and set the log's levels. Choices made in writing it,
    not asked of the user:
    - A finding's entity is its index and generation, which name it in
      the running game, and its `SaveId` when it has one, which names it
      from one run to the next and, for a level's entity, in its LDtk
      project.
    - Each text has a limit of its own: 8 KiB for a message, 256 bytes
      for a title or a log target, 64 bytes for a check's name. Escaped,
      no text grows more than six times, so every record within them
      fits a line of 64 KiB, and the writer never refuses a record for
      its length alone.
    - Log levels and targets are named as the settings file names them
      (`settings::level_name`, `settings::is_module_path`), so a level
      the studio sets reads as the settings file's would.
- **Consequences:**
  - Good: M12.7 touches nadir-codec and xtask, and can be checked
    whole on Linux. M12.8 builds the engine's side over a format already
    fuzzed, as M12.3 built the studio's cook over M12.2's report.
  - Good: the demo shows a fault where it is, and a ticket's screenshot
    (M12.11) shows it too; the studio can graph allocations.
  - Bad: the demo build differs a little more from what players run: the
    counting allocator, and placeholders.
  - Bad: a check that finds 100 faults in a second sends the first alone,
    and the count; the studio shows one entity of the 100.
  - Bad: M12.8 still touches the facade, nadir-audio, xtask, bench and
    the sandbox. Its nadir-audio and xtask parts are a counter and a
    check's second crate name.
  - Follow-up: M12.7 builds the format now; M12.8 builds the feature,
    its checks, metrics and threads over it; M12.9 reads the records in
    the studio and writes its settings.
- **Alternatives considered:**
  - M12.8 as one task across six crates: one long change.
  - Leaving allocations out of the metrics: the demo would allocate as a
    release build does, but M12.8's list of metrics would shrink.
  - A record when an entity starts failing a check and one when it
    stops: exact, but the state for each entity grows with the world.
  - Every finding, every tick, with the bounded channel dropping the
    excess: the drops would hide the other checks' records.
  - A failed asset showing nothing, as in a release build: the fault is
    harder to see, and to catch in a screenshot.
  - A binary format, such as KBJ records with a length before each: less
    to write and parse, but a person cannot read a saved session, and
    nadir-codec's JSON reader and its fuzzing already serve the cook's
    report.
- **Revisit when:** M12.8's benchmark shows the channel's writing costing
  more than a tick can spare; the studio needs a record or a setting that
  version 1 lacks (a new version, read by both); or a game needs every
  fault of a second, not the first and a count.

## ADR-0114 — M12.9 split: a saved level's reload into the demo is M12.10, through the asset hot reload in demo builds; the studio builds the package its manifest marks as the demo, and `NADIR_ASSETS` points a demo build at the project's cooked files

- **Status:** Accepted: the user chose the split, the hot reload in demo
  builds, the package marked in its manifest, and the environment
  variable on 2026-12-14
- **Date:** 2026-12-14
- **Context:**
  - Roadmap task M12.9 asks the studio to build a project's demo (a
    release build with the facade's `diagnostics` feature, ADR-0113) or
    run the demo build shipped beside it; to launch it on the project's
    assets, stop it and restart it; to show its records live, filtered by
    level, category, entity and text, with settings sent back to it; to
    graph its metrics; to report a demo that exits or crashes, with its
    code and its crash report (M9.6); to save each run's records as a
    session in the project; and, since ADR-0111 (the LDtk writer is
    M12.5, and reloading a level into the demo moves to M12.9), to
    reload a level saved in the studio into the running demo.
  - Only a `dev` build reloads what changes (M5.17, ADR-0043): it reads
    the loose cooked files and watches them. A demo build, like a shipped
    game, reads the cook's pack, `game.kpak`, and reloads nothing
    (M12.8's note). Reloading needs the facade to change.
  - Read on 2026-12-14 with `cargo metadata --no-deps`: two packages of
    the workspace are programs with a `diagnostics` feature, `sandbox`
    and `nadir-bench`. A build of the whole workspace with
    `--features diagnostics` would turn the facade's feature on in every
    member that depends on it, the studio included, since Cargo unifies
    features.
  - The sandbox finds its cooked assets beside its program, or else in
    the workspace's `target/cooked`, a path fixed when it is built. That
    is the project's cooked folder for a demo built from its own
    project, but not for a demo build shipped beside the studio and run
    on another project.
  - `CLAUDE.md` asks to stop when a task spreads past three crates, and
    the M12 tasks before this one were each split when they grew
    (ADR-0109, ADR-0111, ADR-0113).
- **Decision** (the user chose the first option of each on 2026-12-14):
  - **The split.** M12.9 keeps building or finding the demo, launching,
    stopping and restarting it, the live log and its filters, the
    settings sent to the demo, the metrics' graphs, exits and crashes,
    and saved sessions. A new task, M12.10 (facade and studio: a saved
    level reloads into the running demo), after M12.9, takes the reload;
    M12.12, the studio in the release, waits for it too.
  - **Demo builds reload their assets** (M12.10). The facade's
    `diagnostics` turns on M5.17's hot reload of the assets, without its
    watcher of nadir-render's shader files, and a demo build reads the
    loose cooked files instead of the pack, as a `dev` build does. The
    cook the studio runs with `--watch` cooks a saved level again, and
    the demo reloads it.
  - **The demo is the package marked in its manifest.** A game's
    `Cargo.toml` says `[package.metadata.nadir] demo = true`. The studio
    runs `cargo metadata --format-version 1 --no-deps` in the project's
    folder, reads its JSON with nadir-codec's reader, takes the one
    package so marked, and builds it with
    `cargo build -p <package> --release --features diagnostics`. The
    sandbox's manifest gains the line.
  - **`NADIR_ASSETS` in demo builds.** With `diagnostics`, the facade
    takes the folder in the environment variable `NADIR_ASSETS`, when it
    is set and not empty, over `Config::assets`. The studio sets it to
    the project's `target/cooked`, so any game, built from the project
    or shipped beside the studio, reads the project's cooked files with
    no code of its own. `App::new` reads it, as it is `App::new` that
    opens the asset server, and a game loads assets in its setup, before
    `App::run`.
  - Choices made in writing it, not asked of the user:
    - The demo build shipped beside the studio is the program
      `nadir-demo`, which M12.12 lays out; the studio runs it when the
      project has no `Cargo.toml`.
    - The studio builds the demo in the project's own target folder, so
      that Cargo reuses what it built before, and takes the program's
      path from Cargo's JSON messages (`--message-format
      json-render-diagnostics`).
    - A session is the demo's lines as the studio read them, one record
      a line in the format of `nadir_codec::diagnostics`, in
      `<project>/target/sessions/<time>.jsonl`, the time it was launched
      in UTC. It lies under `target/`, which is never committed; M12.11's
      tickets copy what they need of it.
    - The studio finds a demo's crash report by the line the engine logs
      to the standard error when it writes one, which names the file
      (`the game panicked; its crash report is <path>`).
- **Consequences:**
  - Good: M12.9 touches the studio, the facade (the variable) and the
    sandbox (one line of its manifest); M12.10 touches the facade and
    the studio, and reuses the hot reload M5.17 built and tested.
  - Good: any game marked as a demo runs from the studio on its
    project's files, with no command-line option of its own.
  - Bad: from M12.10, a demo build reads loose files where a shipped
    game reads the pack, and runs a watcher thread: it differs a little
    more from what players run.
  - Bad: a project must mark its demo; one with no marked package says
    how to mark one, rather than guessing.
  - Bad: the crash report is found from a line of the log's text, so a
    change to that line's words must change the studio too; M12.9's
    tests pin it.
  - Follow-up: M12.9 builds the rest of the Demo page now; M12.10 the
    reload; M12.12 lays out `nadir-demo` beside the studio.
- **Alternatives considered:**
  - M12.9 as one task, the reload included: one long change over the
    studio, the facade and the sandbox.
  - A `reload` record in the diagnostics channel, after which the demo
    opens the pack again and makes its level again: the demo keeps the
    pack, but the format changes (nadir-codec, its fuzz seeds), and the
    asset server must swap its source while it runs.
  - Restarting the demo once the cook cooks the saved level again: no
    engine change, but the run's state is lost, so M12.9's acceptance
    would change.
  - Picking the demo package on the Demo page, from every program with a
    `diagnostics` feature, kept for each project in `studio.json`: no
    manifest change, but one more thing to pick, and a list of
    programs that are not games, such as `nadir-bench`.
  - Each game taking an `--assets PATH` option, which the studio passes:
    every game would parse it.
  - The demo's own lookup of its assets until M12.12: a demo shipped
    beside the studio would read its own files, not the project's.
- **Revisit when:** M12.12 lays out the release and `nadir-demo` needs
  another name or place; a game needs its demo built with more features
  than `diagnostics`; a crash report needs finding without the log's
  text (a record of the channel, in a new version of its format); or a
  project needs more than one demo.

## ADR-0115 — Convex polygon parts hold at most 16 points, stored in the shape; `rebuild_turned` gives each collider its rotation; prefabs and saves read and write polygons from M13.2; casts and moves take a polygon for a box until M13.3

- **Status:** Accepted: the user made the four choices below on
  2026-12-14; the rest is M13.2's plan, which the user approved with the
  roadmap's M13 (ADR-0104).
- **Date:** 2026-12-14
- **Context:**
  - M13.2 builds the first part of the space fleet study's G2
    (`docs/space-fleet-games.md`): `Shape::Polygon(ConvexPolygon)`, a
    shape of a fixed size in local space; overlap queries against it by
    the separating axis test; and a collider's rotation, given at each
    rebuild. Its "Decide first" asked for the most points a part may
    have, 16 proposed.
  - The plan stores the points in the shape itself, so every `Collider`
    grows with the limit, boxes and circles included: from 32 bytes
    before M13.2 to about 92 at 8 points, 156 at 16 and 284 at 32.
  - `Shape` is an exhaustive public enum of nadir-collision, which
    crates.io gets, so a new variant breaks every exhaustive `match` on
    it. Two are in the facade, and M13.4 was to rewrite both: the
    reflection that reads and writes colliders in prefabs and saves
    (`crates/engine/src/reflected.rs`), and F4's collider overlay
    (`crates/engine/src/debug_ui/draw.rs`).
  - `CollisionWorld::rebuild` takes `(id, position, collider)`; the
    roadmap said only that the rotation comes at each rebuild.
  - `segment`, the sweeps and `move_and_slide` meet polygons exactly
    from M13.3. Until then they must still do something with one, and
    their results must not depend on the spatial hash's layout.
- **Decision** (the user chose the first four on 2026-12-14):
  - A part holds at most 16 points, `ConvexPolygon::MAX_POINTS`.
  - In the facade, M13.2 reads and writes polygons: reflection writes
    `{"Polygon": {"points": [[x, y], ...]}}` and reads it back, refusing
    an array of more than 16 points before reading its elements, and a
    polygon that `ConvexPolygon::new` refuses with
    `ReflectErrorKind::Expected`. F4 draws a polygon's outline, not
    turned. M13.4 keeps the parts, the glue's rotation and the turned
    drawing.
  - `CollisionWorld::rebuild_turned` takes `(id, position, rotation,
    collider)`, the rotation in radians, clockwise on screen.
    `rebuild` stays as it was and gives every collider rotation 0, so
    none of its callers changes; the facade's glue moves to
    `rebuild_turned` in M13.4.
  - Until M13.3, casts and `move_and_slide` take a polygon for a box. A
    polygon in their way is the box round it as turned at the rebuild,
    which is the box the spatial hash stores. A polygon that moves is
    the square that holds it at every rotation, `Shape::half_extents`.
  - Choices made in writing it, not asked of the user:
    - `ConvexPolygon::new` checks in this order and refuses, each with
      its own `ShapeError`: fewer than 3 points (`TooFewPoints`), more
      than 16 (`TooManyPoints`), a point that is not finite
      (`NotFinite`), points with no area between them, all on one line
      (`NoArea`), and points that are not convex (`NotConvex`): a corner
      turns the other way from the rest, or does not turn at all, as at
      a repeated point or a point in the middle of a straight edge, or
      the outline goes round more than once. `NotFinite` is a fifth
      refusal beside the four the roadmap names. Points given
      counterclockwise on screen are kept in the reverse order, so
      `points()` always runs clockwise on screen.
    - A rotation turns a polygon about the collider's center, its
      entity's position plus its offset, with `nadir_core::math::sin_cos`
      (ADR-0106). The offset does not turn, as for a box (ADR-0106). A
      box and a circle ignore the rotation.
    - At each rebuild the world turns each polygon once into a buffer it
      keeps, as points relative to the collider's center, so
      `set_position` moves a polygon without turning it again.
    - A polygon overlaps a polygon or a box when no axis separates them:
      the box's two axes and the normals of the polygons' edges. It
      overlaps a circle when the circle's center is inside it or nearer
      its outline than the radius. There is no tolerance, as for boxes
      and circles: shapes that only touch do not overlap, and a point on
      an edge is outside. `nearest` measures to the outline, 0 inside.
    - `Shape::half_extents` of a polygon is half the square that holds
      it at every rotation: its farthest point from its center, grown
      by 2^-20 of itself, so that its points stay inside when rounding
      turns them.
  - The break in nadir-collision's public API, which the 0.5 series
    allows with this record: `Shape` gains `Polygon`, so an exhaustive
    `match` on it stops compiling, and `Shape` and `Collider` grow.
    `ConvexPolygon`, `ShapeError` and `CollisionWorld::rebuild_turned`
    are additions. `Shape` and `Collider` stay `Copy`.
  - Saves stay at version 1 of the format (`ksav::VERSION`): a world
    without polygons is written as before, and an engine of version
    0.5.0 refuses a save holding a polygon, as `Polygon` is not a
    `Shape` it knows (`UnknownVariant`).
- **Consequences:**
  - Good: a part of up to 16 points, such as a rounded hull's end or an
    asteroid, is one collider. Colliders stay plain values in one
    array, so a steady rebuild allocates nothing.
  - Good: games can put polygons in prefabs and saves from M13.2, and
    no caller of `rebuild` changes.
  - Bad: every collider is larger, boxes and circles too (the sizes
    and timings are in M13.2's roadmap note).
  - Bad: until M13.4 the facade's glue gives every collider rotation
    0, so a polygon on a turned entity does not turn with it; until
    M13.3 a cast or a move stops at the box round a polygon, in the
    empty space beside a long, turned one.
  - Bad: `rebuild` and `rebuild_turned` are two ways to do one thing.
  - Follow-up: M13.3 makes casts, sweeps and moves exact against
    polygons; M13.4 gives the glue's colliders their entity's rotation,
    splits outlines into parts and turns F4's drawing.
- **Alternatives considered:**
  - 8 points, Box2D's limit: colliders of about 92 bytes, but round
    outlines need more parts, so more colliders and more entries in
    the hash.
  - 32 points: colliders of about 284 bytes, for parts that few outlines
    need.
  - Polygons stored outside the shape, in a store of the world's: small
    colliders whatever the limit, but a collider would no longer be a
    plain value, and the roadmap planned a shape of a fixed size.
  - Writing polygons in M13.2 but reading them only from M13.4: a save
    holding one would not load in between.
  - A rotation in each item of `rebuild`: one method, but every caller
    changes to pass 0.
  - Casts and moves passing over polygons until M13.3: nothing stops at
    a hull in between.
- **Revisit when:** a convex part needs more than 16 points, as a
  traced outline might (M17.4); or `collision_hash_5k`,
  `collision_slide_5k` or `facade_tick_5k` runs more than 10% slower
  than its baseline because colliders grew.
- **Revisited (2026-12-14, the user's choice):** M13.2 met the second
  condition. `collision_hash_5k` ran about 12% slower once a `Collider`
  grew from 32 to 156 bytes (M13.2's notes have the measurements), and
  the user kept the points in the shape rather than store them apart.
  That condition now counts from M13.2's numbers: revisit if one of the
  three runs more than 10% slower again because colliders grow further.

## ADR-0116 — Polygons stop what `move_and_slide` moves, axis by axis, but are never moved exactly by it; `SweepHit` gains the contact point and the polygon's edge, and becomes `#[non_exhaustive]`

- **Status:** Accepted: the user made the three choices below on
  2026-12-14; the rest is M13.3's plan, which the user approved with the
  roadmap's M13 (ADR-0104).
- **Date:** 2026-12-14
- **Context:**
  - M13.3 builds the second part of the space fleet study's G2
    (`docs/space-fleet-games.md`): `segment` and the sweeps hit a polygon
    by its edges, and polygons stop the boxes and circles that
    `move_and_slide` moves. Until M13.3 both took a polygon for the box
    round it (ADR-0115).
  - Its "Decide first" asked whether polygons may move under
    `move_and_slide` later. A polygon that turns while it moves would
    need sweeps that turn, which G2 leaves out.
  - `move_and_slide` moves along X, then along Y (ADR-0021). Tiles and
    boxes have edges along the axes only, so a wall stops only the
    motion into it. A polygon's slanted edge faces both axes at once.
  - The roadmap has a hit report "`t`, the point, the normal and the
    edge", so that the inverse of a hull's transform (ADR-0106) turns
    the point into the hull's own coordinates, as an armor grid needs.
    `SweepHit` is a public struct of nadir-collision, which crates.io
    gets, with four public fields and no `#[non_exhaustive]`: a new
    field breaks code that builds one, or that names all its fields in
    a pattern.
- **Decision** (the user chose all three on 2026-12-14):
  - Polygons are never moved exactly by `move_and_slide`. A polygon
    that it moves still moves as the square that holds it at every
    rotation, its `Shape::half_extents`, as since M13.2 (ADR-0115).
    Games move a ship as a box or a circle, and keep polygons for hits.
  - Moves stay axis by axis (ADR-0021). A polygon stops an axis where
    the mover would start to overlap it. A push straight into a slanted
    edge stops there, and a diagonal push along one goes in steps, as a
    circle does today at a box's corner.
  - `SweepHit` gains `point: Vec2`, where the shapes touch, and
    `edge: Option<usize>`, the polygon's edge that the cast meets,
    numbered as `ConvexPolygon::points` gives its first point; `None`
    for tiles, boxes and circles. It becomes `#[non_exhaustive]`.
  - Choices made in writing it, not asked of the user:
    - One clipping serves casts and moves: the line is cut by each edge
      moved out by the moving shape (the Cyrus–Beck algorithm). A box
      moves an edge out by its reach along the edge's normal and adds
      its own four sides, at the polygon's farthest points; a circle
      moves each edge out by its radius, and a line past an edge's end
      is moved onto the round corner there.
    - Casts keep `EPSILON` (ADR-0021): a line along an edge, or along a
      box's side, misses unless it is more than `EPSILON` inside it, and
      one through one round corner alone misses unless it passes more
      than `EPSILON` inside the corner's circle. Moves clip with no
      tolerance, as `move_and_slide` already checks `EPSILON` across the
      motion, against the box round the polygon.
    - A cast or a move that starts inside a polygon takes the middle of
      its line's path through the polygon, grown by the moving shape,
      for the polygon's center. It stops at once if that middle is ahead
      and leaves otherwise: toward the nearer side along its motion.
      For tiles, boxes and circles the rule is as before.
    - The point: for a circle, its center less the normal times its
      radius. For a box, where the polygon's points farthest along the
      normal meet the box's corners farthest the other way, any within
      `EPSILON` of the farthest counting as farthest too: the one point
      or corner if either side has one, or else the middle of where an
      edge and a side meet along each other. For a cast that starts
      inside and stops at once, its position. For tiles and boxes hit
      side to side, the middle of the stretch where the sides touch;
      for a circle hit, the circle's point facing the mover.
    - The edge: the one the cast enters by; at a point, a round corner
      or where a box's side meets the polygon's farthest point, the one
      of the two edges there whose outward normal is nearer the hit's
      normal, the one that starts there if they are as near.
- **Consequences:**
  - Good: casts meet a polygon by its outline, so a shot passes beside a
    long, turned hull and hits where it meets it, with a point and edge
    an armor grid can read.
  - Good: `move_and_slide` keeps one model, and its movers stay boxes
    and circles, so its inner loop gains no third mover shape.
  - Good: later fields of `SweepHit` break no one.
  - Bad: a polygon that moves stops early, in the corners of its
    square.
  - Bad: a box or circle pushed straight into a slanted edge stops
    rather than sliding along it.
  - Bad: games can no longer build a `SweepHit` themselves, for example
    in their tests; and code that names all of its fields stops
    compiling. The 0.5 series allows the break with this record.
- **Alternatives considered:**
  - Polygons swept by their outline in `move_and_slide`, as turned at
    the rebuild: about a third more work and tests in M13.3, and a third
    mover shape in the loop that `collision_slide_5k` measures.
  - Sliding along a slanted edge, the rest of the stopped motion spent
    along it: a second move model beside ADR-0021's, which reworks the
    gather and the contacts.
  - The two fields with `SweepHit` left exhaustive: games could still
    build one, but the next field would break them again.
- **Revisit when:** a game needs a ship to move by its outline, and
  works round its square with a box for each part; or a playtest finds
  a mover's steps along a slanted edge visible, or finds it stuck on
  one.

## ADR-0117 — A hit names its entity and a part number; a `Hull` component holds an entity's parts beside its `Collider`; colliders that share an id are one body

- **Status:** Accepted: the user made the three choices below on
  2026-12-14; the rest is M13.4's plan, which the user approved with the
  roadmap's M13 (ADR-0104).
- **Date:** 2026-12-14
- **Context:**
  - M13.4 builds the third part of the space fleet study's G2
    (`docs/space-fleet-games.md`): a concave outline is several convex
    parts on one entity, each a collider with the entity's id and a part
    number; the facade's glue gives each collider its entity's rotation;
    prefabs give polygon colliders; and F4's overlay draws polygons
    turned. Its "Decide first" asked how a hit names its part.
  - The entity component system (ECS) holds at most one component of a
    type on an entity. The facade's `Collider` is
    `pub struct Collider(pub nadir_collision::Collider)`, one shape,
    `Copy`, which games build and read through its field.
  - nadir-collision already lets a caller give several colliders one id,
    but treats each as a body of its own: `move_and_slide` skips only
    the mover's own index, the `ignore` of `segment`, the sweeps and
    `nearest` skips one index, and `Triggers` pairs a trigger with every
    other index. An entity's own parts would stop its moves, set off its
    own triggers, and stop its own projectiles' casts.
  - Movers stay boxes and circles, and polygons are for hits (ADR-0116).
- **Decision** (the user chose all three on 2026-12-14):
  - A hit names its entity and a part number. `Collisions::entity(index)`
    stays as it is, and `Collisions::part(index)` gives 0 for the
    entity's `Collider` and `n` for the `n`th part of its `Hull`, which is
    `Hull::parts()[n - 1]`.
  - A new reflected component, `Hull`, holds an entity's parts, at most
    32 (`Hull::MAX_PARTS`), each a whole `Collider`: shape, offset, layer,
    mask and kind. `Collider` does not change, and
    stays the only collider that moves its entity. The parts follow the
    entity and never move it. An entity with a `Hull` and no `Collider`
    moves freely, as one without colliders does.
  - nadir-collision treats colliders that share an id as one body.
    `move_and_slide` skips every collider with the mover's id; the
    `ignore` of `segment`, the sweeps and `nearest` skips every collider
    with the ignored collider's id; and `Triggers` never pairs two
    colliders of one id. The overlap queries (`point`, `aabb`, `circle`)
    give every collider that overlaps, each part included. No signature
    changes.
  - Choices made in writing it, not asked of the user:
    - The glue builds the world with `rebuild_turned`, giving the
      entity's `Transform::rotation` to its `Collider` and to each part.
      A collider's offset still does not turn (ADR-0106, ADR-0115), so
      a hull's parts give their points from the entity's position, with
      no offset, to turn together about it.
    - The colliders come in the `Collider` storage's order, each
      entity's `Collider` followed by its `Hull`'s parts, then the
      entities that have a `Hull` and no `Collider`, in the `Hull`
      storage's order. An entity's colliders have neighboring indices,
      so results in index order give its parts in part order.
    - `Collisions::index(entity)` gives the index of the entity's first
      collider: its `Collider`'s, or its `Hull`'s first part's.
    - When the glue moves an entity, it moves the entity's parts to the
      same position at once, so the movers after it in the tick meet
      the hull where it went.
    - Trigger events still name entities only. Pairs are by id, so two
      parts in one trigger are one pair, as before.
    - Prefabs and levels give a `Hull` as `{"parts": [<collider>, ...]}`,
      each part as a `Collider`'s value; reading refuses an array of more
      than 32 parts before reading them. A save leaves a `Hull` out, as
      it does a `Collider`.
    - F4's overlay draws the `Collider` and the parts, each polygon
      turned by its entity's rotation as the frame draws it.
    - `Hull::new` panics when given more than 32 parts: a game builds a
      hull in code from parts it knows.
  - The change in nadir-collision's behavior, which the 0.5 series
    allows with this record: colliders that a caller gives one id are no
    longer in each other's way. The facade's public API only grows:
    `Hull` and `Collisions::part`.
- **Consequences:**
  - Good: `Collider` and the code that uses it do not change. A hull is
    up to 32 convex parts of up to 16 points, and a shot names the part
    it met, with the point and edge (ADR-0116) an armor grid needs.
  - Good: an entity's parts never stop its own moves, never set off its
    own triggers, and are skipped by every cast that ignores the entity.
  - Bad: one entity's collision is two components, and the game keeps
    them in step, such as the `Collider`'s circle round the hull.
  - Bad: moves, casts and triggers read each candidate's id once more;
    M13.4's roadmap note has the timings.
  - Bad: a part's offset does not turn, so the parts of a hull given
    with offsets come apart as it turns.
  - Bad: a `Hull` allocates its list of parts once, when it is made.
  - Follow-up: M17.3 makes colliders from a sprite's named shapes, and
    will make a `Hull` from a shape of several parts.
- **Alternatives considered:**
  - A child entity for each part: M13.1 already turns children with
    their parent, but a hit would name the child, each part would be an
    entity, and the roadmap has one entity.
  - A name for each part: strings to keep and compare, and parts have no
    names until a sprite's shapes do (M17.3).
  - A `Collider` that holds a list of parts: one component, but
    `Collider(pub ...)` and every use of its field would break, and it
    would no longer be `Copy`.
  - nadir-collision left as it is: games would put the parts on a layer
    their own `Collider`'s mask leaves out, and skip their shooter's
    parts in each cast by hand.
- **Revisit when:** a hull needs more than 32 parts, as an outline
  traced from a sprite might (M17.4); a game needs a part's offset to
  turn with its entity; a game needs trigger events by part; or the id
  checks make `collision_slide_5k` or `collision_hash_5k` more than 10%
  slower than the code before them (M13.3's), the two built apart and run
  in alternating rounds on one machine.

## ADR-0118 — Sprites, texts and UI quads blend in one of three modes; multiply mixes a texel toward white by its alpha, through a `NADIR_MULTIPLY` branch in the sprite and text shaders

- **Status:** Accepted: the user chose how multiply treats a texel's
  alpha on 2026-12-15; the rest is M13.5's plan, which the user approved
  with the roadmap's M13 (ADR-0104).
- **Date:** 2026-12-15
- **Context:**
  - M13.5 builds the space fleet study's G8
    (`docs/space-fleet-games.md`): additive blending for lasers, glows
    and explosions, which add light, and multiply blending for shadows,
    which darken. Until now every sprite, glyph and UI quad was drawn
    with nadir-gfx's `Alpha`.
  - nadir-gfx's modes blend in linear light (sRGB targets). `Additive`
    is `src × a + dst`, and `Multiply` is `src × dst`; both keep the
    target's alpha. The sprite and text shaders write straight alpha:
    their color is not multiplied by their alpha.
  - The study planned one pipeline per mode "from the same shaders", with
    no new shader source. But `Multiply` does not look at alpha, so a
    clear texel would multiply what is under it by its color: the clear
    texels of a cooked atlas, its padding and the trimmed edges, are
    `(0, 0, 0, 0)`, and would draw black.
- **Decision** (the user chose mixing toward white on 2026-12-15):
  - nadir-render gains `SpriteBlend { Alpha, Additive, Multiply }`,
    `Alpha` by default, and a `blend` field on `SpriteDraw` and
    `TextDraw`, which the UI's sprites and texts use too. The facade's
    `Sprite` gains `blend`, which `Sprite::draw` passes on, and which
    prefabs and the inspector read and write as `"Alpha"`, `"Additive"`
    or `"Multiply"` (saves do not hold sprites). A text's glyphs take its text's mode, in either glyph
    program.
  - The sprite and text programs have three pipelines each, made from one
    pair of files, blending with nadir-gfx's `Alpha`, `Additive` and
    `Multiply`. The multiply pipelines are made from the files with
    `#define NADIR_MULTIPLY` added after their first line, the `#version`
    line, and both fragment shaders mix their color toward white by its
    alpha in an `#ifdef NADIR_MULTIPLY` branch:
    `color.rgb = mix(vec3(1.0), color.rgb, color.a)`. The result is
    `dst × (1 − a + src × a)`: a clear texel leaves what is under it, and
    an opaque one multiplies it.
  - A batch is one texture, one program and one mode. The sort does not
    look at the mode, so a batch breaks wherever the mode changes, as it
    does where the texture changes.
  - `Renderer::reload_program` rebuilds a program's three pipelines from
    the new sources, and if any of them fails, it destroys those it made
    and keeps the three it had.
  - The change to nadir-render's and the facade's public API, which the
    0.5 series allows with this record: `SpriteDraw` and the facade's
    `Sprite` are exhaustive structs with public fields, so a struct
    literal that names every field and no `..` stops compiling.
    `TextDraw` is `#[non_exhaustive]`, so its new field breaks nothing.
- **Consequences:**
  - Good: one pair of files for each program, which the interface check
    reads once. Alpha draws exactly as it did: the 18 golden scenes
    before this task are unchanged.
  - Good: multiply honors every texel's alpha, partly clear ones
    included, so a shadow sprite cut from an atlas darkens only where its
    texels are.
  - Bad: the struct literals above break.
  - Bad: eight OpenGL programs instead of four (the sprite's three, the
    text's three, `tile_chunk` and `blit`), so the renderer compiles four
    more at startup, and a reload of the sprite or text program compiles
    three. `.claude/rules/shaders.md` keeps the count under 20.
  - Bad: a driver's log for a multiply pipeline numbers the lines after
    the first one more than the file does.
  - Bad: sprites that alternate modes at one layer and depth cost a draw
    each, so effects belong in a layer of their own.
  - Bad: `nadir::world_hash` reads the new member, so a world with sprites
    hashes differently from what the code before this gave.
  - Follow-up: M10.3 writes the Metal sources, which need the same
    variant, as a function constant or a second entry point. Particles
    (M14.2, M14.3) and strips (M14.4) take the same field, as the study
    says.
- **Alternatives considered:**
  - nadir-gfx's `Multiply` weighted by alpha, `dst × src_color +
    dst × (1 − a)`: this is right only when the shader multiplies its
    color by its alpha first, so it needs a shader variant all the same,
    and it changes what nadir-gfx's public mode means.
  - `Multiply` as nadir-gfx has it, with art asked to be white where it is
    clear: the cook's clear padding and trimmed edges would still draw
    black.
  - A uniform that turns the mix on at run time: the three pipelines are
    needed anyway, since a pipeline holds its blend state, and each
    multiply batch would set the uniform too.
- **Revisit when:** a game needs a fourth mode, such as screen or
  premultiplied alpha; a profile of a real scene shows breaks between
  modes taking the draws past the 30-call budget of
  `docs/00-overview.md`; or M10.3 finds that Metal's two variants cannot
  share one source.

## ADR-0119 — Extraction culls sprites, and the renderer the world's glyphs, by the view grown by half a pixel; `FrameStats` gains `culled_glyphs`

- **Status:** Accepted: the user chose on 2026-12-15 to cull the world's
  texts glyph by glyph in nadir-render's text pass; the rest is M13.6's
  plan, which the user approved with the roadmap's M13 (ADR-0104). Two
  details are the task's own, which the user accepted on 2026-12-15:
  the margin of half a virtual pixel, and a view moved by its shake
  rather than grown by it.
- **Date:** 2026-12-15
- **Context:**
  - M13.6 builds the space fleet study's G12
    (`docs/space-fleet-games.md`): skip what the camera's view misses
    before it is sorted and drawn. Until now, `nadir::extract_sprites`
    pushed every entity's sprite into the `RenderFrame` each frame, and
    the renderer sorted and packed them all; only tile chunks were
    culled to the view (M4.5). Sorting and batching 10,000 sprites takes
    744 µs in `sprite_sort_batch`'s baseline.
  - The facade extracts no world texts: a game pushes each `TextDraw`
    into `RenderFrame::texts`, and nadir-render lays it out in its font.
    So the roadmap's "texts get the same test" could not happen in
    extraction, which knows neither the texts nor their fonts.
  - Rendering is pixel-perfect: the view's top-left corner lies on a
    whole virtual pixel, and the renderer moves an unturned sprite's
    corner to the nearest whole virtual pixel, halves up (M3.3). A quad
    draws a pixel only where it covers the pixel's center.
  - `FrameStats` is an exhaustive struct with public fields.
- **Decision** (the user chose culling glyphs in the text pass on
  2026-12-15):
  - nadir-render gains `Camera2D::cull_rect(virtual_size)`, the view the
    renderer draws (the position moved by the shake, the zoom rounded to
    a whole number, the corner on a whole virtual pixel) grown by half a
    virtual pixel on every side, and `SpriteDraw::bounds`, the box round
    a sprite's quad as drawn: its size placed by its pivot, mirrored by
    its flip, and turned by its rotation. A sprite or glyph is culled
    when its box does not overlap the cull rect with a nonzero area
    (`Rect::intersects`).
  - The facade's `nadir::extract_sprites` skips each sprite whose box
    misses the cull rect of the frame's camera, as the game's `Camera`
    stage left it, for `Config::virtual_resolution`, the size the
    renderer is made with. It counts them in a resource of its own,
    which the stats overlay (F1) shows.
  - The renderer leaves out each glyph of the world's texts whose quad
    misses the cull rect, before it looks up the glyph's page, and counts
    them in a new field, `FrameStats::culled_glyphs`. A text wholly out
    of view is still laid out, and counted in `texts`. The UI's texts are
    not culled by the world's view: their views' clips cut them, as
    before. The renderer still draws every sprite it is given, so a game
    that pushes sprites of its own can cull them with the same two
    functions.
  - nadir-debug's `Stats`, which is `#[non_exhaustive]`, gains
    `culled_sprites` and `culled_glyphs`, shown as one line,
    `culled 9880 sprites, 31 glyphs`.
  - The change to nadir-render's public API, which the 0.5 series allows
    with this record: a struct literal of `FrameStats` that names every
    field and no `..` stops compiling. The rest only adds.
- **Consequences:**
  - Good: a sprite out of view costs its box and an overlap test, not a
    push, a sort and a pack. `facade_cull_50k` (50,000 sprites, half of
    them turned, about 1% in view) took 729 to 845 µs a frame in
    `cargo xtask bench` on December 15, 2026, on this x86_64 Linux
    machine under a load average of 7 to 15.
  - Good: the golden scenes do not change: they draw through the
    renderer, which culls no sprite, and none of their glyphs lies out of
    view. A headless test draws 1,200 sprites, turned or not and mirrored
    or not, each touching the cull rect from outside at zooms 1 to 3, on
    llvmpipe, and none lights a pixel.
  - Bad: testing a sprite costs about 3 ns when all are in view: in
    alternating runs on the machine above, `facade_frame_10k` took 395
    to 450 µs with the test and 389 to 403 µs without it.
  - Bad: the struct literals of `FrameStats` break. Tests that drew
    sprites outside the default 480 × 270 view now look where their
    sprites are, or draw on a larger virtual image.
  - Bad: laying out a text out of view still costs what it did; only its
    glyphs' sort, packing and page lookups are saved.
  - Bad: a turned sprite thousands of pixels long, at a large angle,
    could have the GPU's sine and cosine round its corners by more than
    the half pixel, and lose a pixel at the view's edge. No test has a
    sprite that long.
  - Follow-up: particles (M14.3) and strips (M14.5) take the same test,
    as the study says. A spatial index for sprites that never move waits
    for the backlog's ECS change detection.
- **Alternatives considered:**
  - Culling the world's texts in the facade: it has no text component,
    and measuring a text needs its font, which only the renderer reads.
  - Culling whole texts by their laid-out block: a glyph's offset can
    reach past its block, so the box would need a margin that guesses at
    the font.
  - Sprites only, with texts later (M14): a smaller change, but it
    rescoped the task; the user chose the text pass.
  - Culling sprites in the renderer as well: the facade would still push
    every sprite, which the study puts extraction's test in place of; a
    game's own sprites can use the same functions.
  - A margin of 0: exact for unturned sprites, since the corner's move
    takes a quad that only touches the view at most half a pixel into
    it, short of the centers of its edge pixels; but it leaves no room
    for the GPU's rounding of turned quads. A margin of a pixel or more
    keeps a sprite one pixel outside the view, which the task's
    acceptance criteria cull.
  - The view grown by the shake, as the study words it: the frame's
    camera already holds the shake when extraction runs, so the exact
    view is known, and growing it would only cull less while the camera
    shakes.
- **Revisit when:** a profile shows extraction's test taking more than
  10% of a frame of `facade_frame_10k`; the free-zoom camera mode (M18.6)
  changes what the view is; a game reports a missing edge pixel of a long
  turned sprite; or particles and strips (M14.3, M14.5) take the test.

## ADR-0120 — The fleet game keeps its working title; its assets cook from `games/fleet/assets/` into `target/cooked-fleet/`; `cargo xtask ci` cooks and tests it, and `release-no-dev` checks its release tree too

- **Status:** Accepted: the user made the choices below on 2026-12-15.
- **Date:** 2026-12-15
- **Context:**
  - M13.8 creates `games/fleet`, the second game that ADR-0104 (a small
    space fleet game pulls in the engine gaps of M13 to M15 and M17 to
    M19) planned. Its `Decide first` line asked three questions: the
    game's name and setting; where its assets live and how
    `cargo xtask cook` cooks them, recommending `games/fleet/assets/` and
    `cargo xtask cook --game fleet` into `target/cooked/fleet/`; and
    whether `cargo xtask ci` cooks and tests it and
    `cargo xtask release-no-dev` checks it, recommending yes to both.
  - The study asks each game to take the original games' mechanics, not
    their content: a setting, names, art and maps of its own
    (`docs/space-fleet-games.md`). In M13.8 the art is shapes that
    scripts draw, so the setting shows only in names and colors.
  - `cargo xtask cook` cooks `assets/` into `target/cooked/`, then
    `tools/studio/assets/` into `target/cooked-studio/` (M12.1). The
    cook never deletes a file it did not write, and the sandbox's
    development build (`cargo dev`) reads every loose file below
    `target/cooked/` (ADR-0041: development builds read loose files,
    release builds the pack).
  - `cargo xtask release-no-dev` checks the sandbox's release tree alone
    for nadir-debug and the facade's `dev` and `diagnostics` features
    (ADR-0113).
- **Decision** (the user chose each recommended option on 2026-12-15,
  the second with the cooked folder beside `target/cooked-studio/`
  rather than inside `target/cooked/`):
  - The game keeps its working title, "Fleet": its window, its data
    folders and its docs say "Fleet", and its setting stays plain, the
    player's ship against raiders. A name and a setting of its own wait
    until its content matters, at M15.6 (the refit screen) or later.
  - Its sources live in `games/fleet/assets/`, and cook into
    `target/cooked-fleet/`, with a pack `game.kpak` of its own there.
    `cargo xtask cook` cooks the sandbox's assets, then fleet's, then the
    studio's; `--game sandbox` or `--game fleet` cooks that game's
    alone, and `--watch` watches the sandbox's, or the one `--game`
    names.
  - `cargo xtask ci`'s `cook` step cooks fleet's assets with the rest,
    before `test`, which runs fleet's tests with the workspace's; they
    need no window. `cargo xtask release-no-dev` checks the release
    trees of both games.
- **Consequences:**
  - Good: every CI run cooks, builds and tests the second game, so a
    change to the engine that breaks it fails the build, as one that
    breaks the sandbox does; and the shipped trees of both games are
    checked for development tools.
  - Good: the sandbox's cooked folder holds only its own files, so its
    development build and the pack it ships never see fleet's.
  - Bad: CI cooks a third folder and builds and tests a second game on
    every run, on all three OSes.
  - Bad: a working title until M15.6 or later. Renaming the game then
    moves its settings, saves and logs, whose folders are named after
    `Config::game`.
  - Follow-up: M13.8 builds the cook's step, the checks and the game;
    the release (`cargo xtask dist`, the demo page) stays the sandbox's
    alone, as `games/fleet` is not published (ADR-0104).
- **Alternatives considered:**
  - A name and a setting now: salvage pilots in a ring of wrecks round a
    red star, or convoy escorts in a dark nebula. Script-drawn shapes
    would show little of either before the content tasks.
  - `target/cooked/fleet/`, as the roadmap first suggested: the
    sandbox's development build would read fleet's files as loose files
    of its own, and its folder would mix two games' outputs.
  - CI cooks and tests fleet, but `release-no-dev` checks the sandbox
    alone: fleet's release tree would go unchecked.
  - Neither: fleet's tests would run only by hand, against M13.8's
    acceptance criterion that `cargo xtask ci` passes with the game in
    it.
- **Revisit when:** the fleet game's content needs a name of its own
  (M15.6 or later); a third game joins the workspace; or the fleet game
  is dropped or moved to a repository of its own (ADR-0104's trigger).

## ADR-0121 — Saved timers: keys of the game's that name their entity through `TimerKey`, one `Timers` resource for every key type, a clock that counts the ticks that move the world, and a save that keeps the timers of saved entities

- **Status:** Accepted: the user chose on 2026-12-15 that a key names its
  entity as an `Entity`, through a trait, and accepted the rest, M14.1's
  own, on 2026-12-15.
- **Date:** 2026-12-15
- **Context:**
  - M14.1 builds the space fleet study's G5
    (`docs/space-fleet-games.md`): a `Timers` resource of `(due_tick,
    sequence, key)`, keyed by a reflected value of the game's, with
    `schedule_in`, `schedule_every` and `cancel`; an engine system first
    in `Gameplay` that sends `TimerFired` events; timers saved, naming
    entities by `SaveId`; and a timer for a despawned entity dropped.
    Stats (M17.5) and rules (M18.8) will expire their entries through it,
    each with keys of its own.
  - The study's example key holds "a kind and a `SaveId`", but the engine
    keeps no index from save ids to entities: checking that a timer's
    entity is alive would cost a pass over every saved entity each tick,
    or bookkeeping of its own. A reflected `Entity` is already written in
    a save as its entity's `SaveId` and read back as the new entity of
    that id, as `Parent` does (ADR-0068).
  - Saves keep resources through nadir-scene's `TypeRegistry`, by a
    `TYPE_NAME` that is a `&'static str` constant, and make each saved
    resource anew from its value (`FromValue`), with only what the
    reflect context carries.
  - The tick index of `nadir_core::time::Tick` counts every tick, paused
    ones too; a paused game runs ticks whose engine systems that move the
    world do not run (ADR-0067). The tick index is not saved.
  - Game systems in the tick's `Input` stage run before `Gameplay`.
- **Decision** (the user chose the first point on 2026-12-15):
  - A key type implements `TimerKey: FromValue + Clone + PartialEq`, whose
    `entity()` gives the `Entity` the timer is for, `None` by default. A
    due timer whose entity is despawned is dropped without firing, a check
    of the entity's generation. A save writes the key through reflection,
    its entity as the entity's `SaveId`, and leaves out a timer whose
    entity has no save id or is despawned, as it leaves out the entity.
  - One `Timers` resource in every `App` holds a binary heap of timers for
    each key type, which `App::add_timers::<K>()` adds, with the event
    `TimerFired<K> { key, tick }`. Two key types of one reflected name
    panic. A save writes the resource as `Timers`, registered as saved
    when the game adds its first key type: the clock, the next sequence,
    and each type's timers by the type's name. The facade's reflect
    contexts carry the key types, which reading a save's timers needs.
  - The timers count ticks of their own: `App::update` moves their clock
    on as each tick starts, before its `Input` stage, unless the game is
    paused, and `nadir::timers`, first in `Gameplay`, does not run while
    paused. `schedule_in(n, key)` from any system of a tick is due in the
    tick `n` later; a wait or period of 0 counts as 1. A repeating timer
    is next due at its due tick plus its period; one that fired late
    comes due again on that grid, and one past the clock's last tick is
    dropped. A load sets the clock to the save's.
  - The timers of each key type fire by due tick, then by a sequence that
    all key types share, the types in the order the game added them.
    `cancel(&key)` drops every timer of an equal key, and says how many.
  - The save format stays at version 1: the timers are one more value
    among a save's resources.
- **Consequences:**
  - Good: a game schedules work by tick that pauses with it and survives a
    save, with no counters of its own. A key names its entity the way the
    rest of the engine does, and a handler gets the `Entity` to use.
  - Good: in `cargo xtask bench` on December 15, 2026, on this x86_64
    Linux machine under a load average of 12 to 20, a tick of the facade
    with 100,000 timers waiting, about 77 of them firing in a tick, took a
    median of 15.8 µs (`timers_tick_100k`). A frame of 15 ticks of 2,000
    timers, half scheduled again as they fire, allocates nothing.
  - Bad: `cancel` compares every timer of its key type: 332 µs among
    100,000 (`timers_cancel_100k`), so a game that cancels often among that
    many would spend milliseconds a tick on it.
  - Bad: a key type implements `TimerKey` by hand, one line for a key of
    no entity, and a struct with an `Entity` needs it in an `Option`, as
    the reflection macros start a struct from its `Default`.
  - Bad: a timer of a despawned entity stays in its heap, and in
    `Timers::len`, until it comes due.
  - Bad: a load replaces the timers with the save's, so those that the
    enter systems of the save's level scheduled are gone, as are the
    entities they spawned that have save ids. A save without timers leaves
    the world's as they are.
  - Follow-up: game speed (M18.1) runs more or fewer ticks, which the
    timers follow; stats (M17.5) and rules (M18.8) add key types of their
    own.
- **Alternatives considered:**
  - A `SaveId` in the key, as the study's example: liveness needs an index
    from save ids to entities, which the engine does not keep.
  - The entity beside the key, `schedule_in_for(entity, ticks, key)` and
    `cancel_for(entity, key)`: no trait, but twice the methods.
  - A `Timers<K>` resource for each key type: each would need a saved
    name of its own, which a `&'static str` constant of a generic type
    cannot build from its key's, without a change to nadir-scene or a name
    leaked at run time.
  - The clock moved on by `nadir::timers` itself: then a system of the
    tick's `Input` stage, before it, would read the tick before, and its
    waits would end a tick sooner than the same wait from `Gameplay`.
  - The tick index of `Tick` as the clock: it counts paused ticks, so a
    pause would not hold the timers, and it is not saved.
  - Cancels marked and skipped as their timers come due, or found through
    a map of keys: faster for many timers, but each needs keys that hash,
    and bookkeeping that a save would have to keep apart from the heaps.
  - Firing an overdue repeating timer once for each period it missed: a
    save with its clock far past a timer's due tick could then hold the
    first tick for as many periods.
- **Revisit when:** a game cancels timers often among thousands, or a
  profile shows `cancel` taking more than 1% of a tick; a game needs the
  timers of a despawned entity gone at once; game speed (M18.1), stats
  (M17.5) or rules (M18.8) need what the timers do not give; or a save's
  timers are found to fire at another tick than the run that wrote them.

## ADR-0122 — Particles: at most 20,000 alive at once, with a budget of their own; emitter files read by nadir-codec; the renderer draws the pools' runs from M14.3

- **Status:** Accepted: the user chose the cap, the budget and where the
  drawing goes on 2026-12-15, and approved the change across five crates
  the same day.
- **Date:** 2026-12-15
- **Context:**
  - M14.2 builds the first part of the space fleet study's G9
    (`docs/space-fleet-games.md`, ADR-0104: a small space fleet game
    pulls in the engine gaps of M13 to M15 and M17 to M19): a `particles`
    module in nadir-render that knows nothing of entities, with a pool of
    a fixed size for each emitter, and an `EmitterDef` cooked from
    `data/particles/*.jsonc` and checked by the cook. Its `Decide first`
    line asked for the cap on live particles, 20,000 recommended, and
    whether particles count in the 10,000-sprite budget of
    `docs/00-overview.md` or get one of their own.
  - The study proposed that the cap count against the sprite budget, but
    a cap of 20,000 would then let particles alone break a budget of
    10,000.
  - On this x86_64 Linux machine, the `sprite_sort_batch` benchmark sorts
    and batches 10,000 sprites in 0.74 ms (`bench/baseline.json`); no
    min-spec machine is named yet (roadmap M11.6).
  - The dependency matrix (`docs/01-architecture.md`) lets the cook use
    nadir-codec but not nadir-render, so a format both read lives in
    nadir-codec, as the prefab file's reader does (ADR-0038).
  - The renderer's plan counts one entry for each quad it draws, and
    places tile layers among the sprites by those counts. Drawing a run
    of particles at one sort key means reworking it, adding a list to
    `RenderFrame`, and adding a count to `FrameStats`, which is a change
    to the public API.
- **Decision** (the user chose the recommended option of each question on
  2026-12-15):
  - At most 20,000 particles are alive at once, in every pool together:
    `nadir_codec::emitter::MAX_PARTICLES`, which `nadir_render` gives as
    `MAX_PARTICLES`. No emitter's capacity is larger; the facade keeps
    the total to it from M14.3.
  - Particles get a budget of their own in `docs/00-overview.md`, beside
    the sprites': 20,000 alive at once at 60 fps on min-spec, on top of
    the 10,000 sprites, moved and packed in 2 ms or less a frame, with
    one draw call per emitter and atlas page.
  - The emitter file is a data file, `data/particles/<name>.jsonc` cooked
    to KBJ as any data file is, read by `nadir_codec::emitter`: the cook
    checks every `.jsonc` below `data/particles/` with `emitter::read`,
    and the game reads the cooked file with `emitter::parse`. It has a
    fuzz target, `emitter`. Its rate is kept as an `f64`, so that a
    pool's count of particles is exact, and its bursts' times to the
    millisecond.
  - M14.2 builds the pools: `ParticlePool`, which moves its particles,
    makes them at its rate and in its bursts, and packs them as sprite
    instances in `ParticleRun`s, each with its emitter's one sort key
    (its layer, a depth, and its blend mode). Drawing those runs, with
    `RenderFrame`, the plan and `FrameStats`, moves to M14.3, which has
    the golden scene of a burst that checks it.
- **Consequences:**
  - Good: a game can fill the sprite budget and still have its effects;
    the two budgets are measured apart, and together in M11.6 and M22.1.
  - Good: a malformed emitter fails the cook, naming its file and field,
    before the game reads it; the game's reader is the cook's.
  - Good: the renderer's plan, which every sprite goes through, changes
    once, in the task whose golden scene checks it.
  - Bad: 30,000 quads at once is twice the sprites the min-spec budget
    was set for, and large additive particles cost fill rate on an
    integrated GPU; nothing measures that until M11.6 names a machine.
  - Bad: until M14.3, the pools draw nothing; their packing is tested on
    the processor alone.
  - Follow-up: M14.3 draws the runs, keeps the total to the cap, counts a
    pool's refusals in F1's stats, culls particles, and loads emitter
    files as assets, checking that each one's clip is in an atlas.
- **Alternatives considered:**
  - A cap of 10,000: half the load at worst, but a busy battle drops
    effects sooner.
  - A cap of 50,000: room for weather and debris, but unmeasured on the
    min-spec GPU.
  - Particles inside the 10,000-sprite budget, sharing its 30 draw calls:
    no new budget, but the cap could not be above 10,000, and busy effects
    leave the game fewer sprites.
  - Drawing the runs in M14.2: checked only by tests of the batcher on the
    processor until M14.3's golden scene, and a larger change to code
    every sprite goes through.
  - Splitting M14.2 into a task for the emitter file and one for the
    pools: two tasks for one feature that neither finishes alone.
  - The emitter file's type in nadir-render: the cook could not check it
    without depending on nadir-render, which the dependency matrix
    forbids.
- **Revisit when:** M11.6 or M22.1 measures 20,000 particles over the 2 ms
  budget, or 30,000 quads below 60 fps, on the min-spec machine; a game
  refuses particles in normal play, as F1's count shows from M14.3; or a
  game needs an emitter of more than 20,000 particles.

## ADR-0123 — Particles in the facade: each pool reserves its capacity under the 20,000 cap; `Clips::add_atlas` gives an untagged sprite a clip of its own; `ParticleEmitter` is added in code; `FrameStats` gains `particles`

- **Status:** Accepted: the user chose the first three decisions on
  2026-12-16; the fourth is the change to `FrameStats` that ADR-0122
  foresaw.
- **Date:** 2026-12-16
- **Context:**
  - M14.3 builds the facade's half of the space fleet study's G9
    (`docs/space-fleet-games.md`, ADR-0104): a `ParticleEmitter`
    component, `Particles::burst`, the renderer drawing the pools'
    `ParticleRun`s, refusals counted in F1's stats, and emitter files
    loaded as assets whose clip is checked. ADR-0122 caps the particles
    alive in every pool together at 20,000 (`MAX_PARTICLES`), and leaves
    keeping the total to the facade.
  - A `ParticlePool` (M14.2) allocates its arrays for its whole capacity,
    up to 20,000 particles, when it is made, and never again; its update
    takes no limit from outside. A particle takes 48 bytes in its arrays.
  - An emitter file names the clip its particles show (`"clip"`).
    `Clips::add_atlas` names clips `<sprite>/<tag>`, from Aseprite's tags
    alone, so an atlas sprite with no tags, such as the fleet's
    `sprites/glow`, has no clip to name.
  - The engine's reflected components can be written in prefabs and
    levels (ADR-0038). Reflecting `ParticleEmitter` needs a written form
    for its emitter file, its offset and its angle.
  - `FrameStats` is a published struct (v0.5.0) whose fields are all
    public and which is not `#[non_exhaustive]`: a new field breaks code
    that builds one with a struct literal. ADR-0122 accepted that M14.3
    adds a count to it.
- **Decision** (the user chose the recommended option of each of the first
  three questions on 2026-12-16):
  - **Each pool reserves its capacity.** The facade's `Particles` makes a
    pool only while the capacities of the pools it keeps sum to
    `MAX_PARTICLES` or less. Empty pools kept for reuse count too, and the
    ones emptied longest ago are dropped first to make room. A burst that
    does not fit is dropped, and the particles of its emitter's bursts
    are counted as refused. An emitter on an entity that does not fit
    waits, emitting nothing, and F1's stats count it as waiting until
    there is room.
  - **An untagged sprite gets a clip.** `Clips::add_atlas` also adds each
    sprite that has no tags as a clip of its first frame, played once,
    named by the sprite: `sprites/glow`. An emitter's clip is looked up in
    `Clips` by name. One that is not there, or that has a frame with no
    placement, draws nothing, with a warning logged once.
  - **`ParticleEmitter` is added in code.** It is not reflected, so prefabs
    and levels cannot give it yet, and it is never saved or hashed.
  - **`FrameStats` gains `particles`**, the particles the frame drew. This
    breaks code that builds a `FrameStats` with a struct literal.
- **Consequences:**
  - Good: the particles' arrays take at most 960,000 bytes (20,000 × 48),
    however many effects play. `ParticlePool::update` stays as it is. A
    burst reuses an empty pool of its emitter, so steady play allocates
    nothing.
  - Good: any sprite of an atlas can be an emitter's clip, and an
    animator can play it too.
  - Bad: a pool holds its whole capacity while it lives, however few of
    its particles are alive, so oversized capacities reach the cap with
    fewer particles alive. F1 shows it, as refused particles and emitters
    waiting.
  - Bad: `Clips::add_atlas` returns more handles than before, and an
    untagged sprite named as another sprite's clip (a sprite `a/b`, and a
    sprite `a` with a tag `b`) makes the atlas refused with
    `ClipError::NameTaken`.
  - Bad: games that build a `FrameStats` themselves must add the field.
  - Follow-up: the fleet sizes its emitters in M14.7; reflecting
    `ParticleEmitter` waits for the backlog's item.
- **Alternatives considered:**
  - Sharing the room as the pools run: each pool told before its update
    how much room is left under the cap. It uses the cap fully, but needs
    a limit on `ParticlePool::update`, and the memory grows with the
    number of pools alive at once.
  - Clips only as they are: an untagged sprite would need a clip added in
    the game's code, with `Clips::add_named`, before an emitter could show
    it.
  - Reflecting `ParticleEmitter` now: prefabs could give ships their
    engines' trails, at the cost of a written form and its tests in this
    task, before any game needs it.
- **Revisit when:** F1 shows refused particles or emitters waiting in
  normal play while far fewer than 20,000 particles are alive; a game
  needs emitters in prefabs or levels; or an atlas is refused because an
  untagged sprite's name is another sprite's clip.

## ADR-0124 — Strips snap as a whole by their first point, in the world and the UI; fills snap to whole pixels; a strip stands at its first point

- **Status:** Accepted: the user chose the snapping of strips on
  2026-12-16, and accepted the rest, M14.4's own design, as it stands on
  2026-12-16, when M14.5 was started.
- **Date:** 2026-12-16
- **Context:**
  - M14.4 builds the space fleet study's G10 (`docs/space-fleet-games.md`;
    ADR-0104, the space fleet milestones): strips, a run of points, each
    with a width, a color and a `u` coordinate along a texture, drawn as
    two vertices a point, and shapes built on them. Its roadmap entry
    asked first whether pixel-perfect mode snaps a strip's points to whole
    virtual pixels.
  - ADR-0018 (pixel-perfect mode snaps sprite corners and rounds the zoom)
    moves an unturned sprite's corner to a whole virtual pixel, so its
    edges lie between pixels, the same on every GPU, and a moving sprite
    does not shimmer. A strip has no corner. A line 1 pixel wide whose
    edges lie on the centers of pixels, as one centered on a whole
    coordinate does, is drawn differently by each GPU, since OpenGL leaves
    the pixels on an edge to the implementation. A diagonal line or a
    circle that moves by fractions of a pixel changes its pattern of
    pixels each frame unless it moves in whole pixels.
  - The user was asked on 2026-12-16 between snapping each strip as a
    whole by its first point, snapping each point, and not snapping; and
    whether the rule holds in the UI too. Snapping each point would keep a
    line's edges on the grid wherever its corners are, but a circle moving
    by fractions of a pixel would change shape from frame to frame.
- **Decision** (the user chose the first option of each question on
  2026-12-16):
  - **A strip moves as a whole.** In pixel-perfect mode, every vertex of a
    strip moves by the one offset that puts its first point on the center
    of a virtual pixel. Its shape never changes as it moves, and a line
    of an odd whole width through whole coordinates covers whole pixels.
  - **In the world and the UI.** The UI's strips move the same way: to
    the center of a UI unit at a pixel scale, and of an output pixel at a
    free scale.
  - Proposed, M14.4's own:
    - **Fills snap to whole pixels.** The shapes that fill an area, not
      a line along a path, move their first point to the nearest whole
      pixel (halves up), as a sprite's corner moves: the outline of a
      rectangle, drawn inside its edges, a convex polygon, a ring and a
      sector. Their edges then lie between pixels when their corners are
      whole numbers.
    - **A strip stands at its first point.** It is the point that snaps,
      and a y-sorted strip sorts by its y, as a sprite sorts by its feet.
      Each shape names its first point: a line's start, a circle's point
      at angle 0, an arc's start, a rectangle's top-left corner, a
      polygon's first point, and the center of a ring or a sector.
    - **Joins and ends.** Joins are mitered up to a limit of 4, the ratio
      of the miter's length to the width (SVG's default): a sharper turn
      is beveled, with two pairs of vertices at its point. Ends are cut
      square at their point.
- **Consequences:**
  - Good: a range circle round a moving ship jumps a whole pixel at a
    time and keeps its shape; 1-pixel lines through whole coordinates and
    outlines of rectangles with whole corners draw the same on every GPU,
    so their goldens can be compared with Metal's at M10.4.
  - Good: one offset a strip costs a few operations, on the CPU, where the
    unit tests check it, as ADR-0018 chose for sprites.
  - Bad: a line of an even width through whole coordinates has its edges
    on pixel centers, which the GPU decides. A strip's points other than
    its first keep their fractions, so a long trail whose newest point
    moves shifts its older points by up to half a pixel.
  - Bad: a y-sorted arc sorts by its start, which may not be where it
    looks to stand; such a strip takes a `Fixed` depth.
  - Follow-up: M14.5 draws trails and the facade's debug drawing with
    strips; the native-resolution mode (M18.6) leaves strips unsnapped, as
    it leaves sprites.
- **Alternatives considered:**
  - Snapping each point to the center of its pixel: axis-aligned lines
    and rectangles would be clean wherever their corners are, but curves
    moving by fractions of a pixel would change shape.
  - Not snapping: the least code, but edges on pixel centers would be the
    GPU's choice, and moving lines would shimmer, which pixel-perfect mode
    exists to prevent.
  - One rule for every shape: centers would put the edges of filled shapes
    with whole corners on pixel centers; whole pixels would do the same to
    lines 1 pixel wide.
  - A `y` of its own for each strip to sort by: one more field for every
    strip, where the first point serves trails, lines and circles.
- **Revisit when:** a game needs strips whose points stay on the pixel grid
  each on its own; lines of even widths show uneven edges on a GPU the
  game ships on; or the native-resolution mode (M18.6) is built.

## ADR-0125 — Debug drawing goes in the UI as strips a window pixel wide; trails keep a ring of their ticks' places, in code only

- **Status:** Accepted: the user chose where the debug lines go and that
  trails are not saved on 2026-12-16, and accepted the rest, M14.5's own
  design, on 2026-12-17, when M14.7 was started.
- **Date:** 2026-12-16
- **Context:**
  - M14.5 builds the rest of the space fleet study's G10
    (`docs/space-fleet-games.md`; ADR-0104, the space fleet milestones) on
    M14.4's strips (ADR-0124, strips snap as a whole by their first
    point): a `Trail` component, an entity's last positions drawn as a
    strip that narrows and fades; and F4's overlays and the game's marks
    of `DebugDraw` (M13.7) drawn with strips, a screen pixel wide at any
    zoom (`debug-tools.md`, "Debug drawing for games").
  - Until M14.5, both drew sprites of the debug UI's white texel into the
    world's sprites, in layer 255 at a fixed depth, a virtual pixel wide:
    `1 / zoom` world units. The world is drawn into the virtual image,
    which is then scaled up into the window, so a line in it can be no
    thinner than a virtual pixel: 4 window pixels at an upscale of 4. A
    circle was 24 lines.
  - The user was asked on 2026-12-16 whether the lines go in the world's
    strips, a virtual pixel wide, or in the UI at the window's pixels;
    and whether a trail is saved and reflected, or added in code only, as
    a particle emitter is (ADR-0123, particle emitters are added in code
    and not saved).
- **Decision** (the user chose the first option of each question on
  2026-12-16):
  - **Debug lines in the UI, a window pixel wide.** F4's overlays and the
    game's marks push their lines, outlines, fills and dots into the
    frame's UI as strips of the white texel, 1 output pixel wide, in a
    view at a free scale of 1 cut to where the virtual image lands in the
    window. They go after the game's UI and before the debug windows: over
    the game's HUD, under the windows. Their texts stay where they were:
    in the world's texts, and in the UI's default view for marks on the
    screen. The inspector's outline stays four world sprites.
  - **Trails in code only.** A `Trail` is added in code, never read from
    a prefab, written to a save or counted in the world's hash; a loaded
    entity's trail starts empty.
  - Proposed, M14.5's own:
    - **A ring of ticks' places.** `Trail::new(draw, ticks, width, color)`
      keeps `ticks + 1` places, `ticks` held to 1 through
      `MAX_TRAIL_TICKS` (3,600, a minute at 60 Hz). The system
      `nadir::trails`, in each tick's `Input` stage after the snapshot,
      records where the last tick left each entity with a trail, and
      skips a place that is not finite. While the world is paused, it
      records nothing.
    - **Drawn from where the entity is drawn.** `nadir::extract_trails`
      draws each trail as one strip: from where its entity is drawn
      between its last two ticks (a child's, from its root's), at age 0;
      then each place, `k` ticks back, at age `k + alpha`; and, once the
      ring is full, its end at age `ticks`, between its two oldest places.
      A point's width and the alpha of its color fall by `age / ticks`,
      which is also its `u`, so the strip narrows and fades to nothing and
      goes on smoothly as each place is kept. Paused, it is drawn as at
      the end of a tick. A trail whose points' box, grown by half its
      width, misses the view is not drawn.
    - **A world-to-window map without a renderer.** Render's
      `WorldToScreen` maps a world point through the view the camera
      gives, snapped as the renderer snaps it, and the upscale, with no
      renderer; `Renderer::world_to_screen` uses it.
    - **Shapes on the window's pixels.** A rectangle's outline keeps its
      corners on whole virtual pixels, as a sprite's corners are, and is
      at least an output pixel each way; a fill or a dot is an outline as
      wide as it is; a polygon's outline starts half way along its last
      edge, so every corner is joined.
- **Consequences:**
  - Good: debug lines stay 1 window pixel wide at any zoom and upscale;
    circles and arcs are smooth strips; the windows cover the overlays.
  - Good: a trail costs one ring a trail and one strip a frame; a steady
    frame of trails allocates nothing.
  - Bad: the world's overlays now cover the game's HUD, and no longer
    sort among the world's sprites; their lines are on the window's
    pixels, not the virtual image's, so at an upscale of 2 or more they
    are thinner than the game's pixels.
  - Bad: a trail whose entity is moved far in one tick draws a long
    segment; `Trail::clear` empties it.
  - Bad: a trail's older points move by up to half a pixel as its head
    moves (ADR-0124).
  - Follow-up: none planned.
- **Alternatives considered:**
  - Lines in the world's strips, a virtual pixel wide: they would sort
    with the world and stay under the HUD, but could be no thinner than a
    virtual pixel.
  - Trails saved and reflected: a save would hold derived state, a ring
    of up to 3,601 places an entity, and prefabs would gain a field few
    games set.
  - A trail's end on its oldest place: it would jump back a tick's length
    each tick.
  - Places recorded each frame: a trail's length would depend on the
    frame rate.
- **Revisit when:** a game needs a trail kept in a save; a debug overlay
  needs to sort among the world's sprites; or a game needs a trail's
  width or color to vary other than by age.

## ADR-0126 — Steering: the game's AI writes a desired velocity, which `nadir::steering` turns into `Velocity` by sampling 16 directions, predicting each neighbor that steers by the velocity it wants; `Steering` is added in code

- **Status:** Accepted: the user chose who picks the desired velocity, how
  a neighbor that steers is predicted and a `Steering` added in code on
  2026-12-16, and accepted the rest, M14.6's own design, on 2026-12-17,
  when M14.7 was started.
- **Date:** 2026-12-16
- **Context:**
  - M14.6 builds G7 of the space fleet study
    (`docs/space-fleet-games.md`; ADR-0104, the space fleet milestones):
    pure steering functions in `nadir-collision`, avoidance by sampling 16
    directions round the desired one against at most eight neighbors and
    the danger zones a game registers, and in the facade a `Steering`
    component with an engine system before movement that writes
    `Velocity` (`collision.md`, "Steering").
  - The spec left open what the component holds, how two agents that
    both steer predict each other, and whether the component is
    reflected.
  - The user was asked on 2026-12-16 whether the game's AI writes the
    desired velocity or the component names a behavior, and whether
    `Steering` is reflected and saved or added in code, as `Trail` and
    `ParticleEmitter` are (ADR-0123, ADR-0125).
  - On avoidance, a first prototype the same day ran two agents of equal
    size and speed head on. There, plain sampling (each neighbor moved on
    at its velocity now) switched direction every tick: both dodged, so
    the next tick each saw the way clear, went straight, and dodged again.
    Reciprocal sampling (each takes half the avoiding, as reciprocal
    velocity obstacles do: van den Berg, Lin and Manocha, 2008) switched
    four times, and the user chose it.
  - Wider tests the same day overturned that: 2,000 random head-on pairs
    of 4 to 16 px at 40 to 200 px/s, 60 ticks a second, horizons of 0.5
    to 2 s. Reciprocal sampling overlapped by up to 1.1 px and switched
    direction up to 75 times: two agents that start at rest, or that see
    each other a little differently, turn to the same side of the world,
    and then each flips every tick, as each expects the other to keep
    still. A cost for turning counterclockwise (keeping right) and
    narrowing the chosen turn fixed the head-on pairs, but 1,000 random
    crossings still overlapped by up to 0.06 px with 60 switches.
    Predicting a neighbor that steers by the velocity it wants this tick,
    with the same two changes, never overlapped in either set, switched
    at most 7 times, and left no pair stuck; without the cost for turning
    counterclockwise, it left a pair running side by side forever, each in
    the other's way. Crowds of 6 to 12 agents crossing a circle to its
    far side overlapped by up to 8.6 px in that form, and 4.4 px in the
    reciprocal one. The user was asked again, with these numbers, and
    chose prediction by the wanted velocity.
- **Decision** (the user chose on 2026-12-16):
  - **The game's AI writes the desired velocity.** `Steering` holds
    `desired`, which a game's system in `Gameplay` writes, in pixels a
    second, from nadir-collision's behaviors or its own; the engine only
    avoids. The behaviors are pure functions: `seek`, `flee`, `arrive`
    (with an `Arrival` of a slowing radius and a tolerance), `orbit` (in a
    `Turn`, clockwise or counterclockwise), `follow_path` and `pursue`,
    which leads a moving target with `intercept_point`.
  - **A neighbor that steers is predicted by its desired velocity.**
    `avoid` moves each `Neighbor` on at the velocity it is given; the
    facade gives a neighbor with a `Steering` its `desired`, and anything
    else its `Velocity`. Neither of two agents reacts to the other's
    dodges, so each takes the whole avoiding, and they pass a little
    wider than they need.
  - **In code only.** `Steering` is added in code, never read from a
    prefab, written to a save or counted in the world's hash; a game adds
    it again after a load. Its effect on `Velocity` and `Transform`, which
    are hashed, is checked by replays.
  - Proposed, M14.6's own:
    - **The score.** The 16 candidates have the desired speed, at
      sixteenths of a turn from the desired direction, tried in the order
      0, 1, -1, 2, -2, … 7, -7, 8 steps (positive clockwise on screen).
      Each scores `|v - desired| / speed + 0.5 × |v - velocity| / speed`,
      plus 0.15 if it turns counterclockwise, plus `4 × (urgency + Σ
      weight × urgency of each danger)`, where a meeting `t` seconds away
      within the horizon has an urgency of `1 - t / horizon`, and the
      neighbors' urgency is that of the earliest meeting. The lowest wins,
      the first tried of equal scores. Free of meetings, the desired
      velocity always wins; the second term keeps an agent on the side it
      chose; the third is the convention to keep right. A meeting is when
      the two circles, the agent's `radius` and the neighbor's bounding
      circle, first touch; one already overlapping counts as now if the
      two close, and not at all if they part.
    - **Narrowing.** When the winner turns away from a meeting, and the
      direction a sixteenth nearer the desired one meets something, the
      turn is halved 6 times toward the desired direction, keeping the
      smallest that meets nothing, so an agent skirts what is in its way.
    - **Neighbors.** `neighbors` gives the solid colliders that a
      `circle` query finds, the agent's own body left out, nearest first
      by the gap to their bounding circles, at most `MAX_NEIGHBORS` (8),
      ties to the lower index; triggers are not neighbors.
    - **Dangers.** A `Danger` is a circle that moves at a velocity, with a
      weight (1 counts as much as a neighbor) and a layer: an agent heeds
      the dangers on a layer of its mask whose weight is above 0. The
      facade's `Dangers` resource holds a game's, which the game adds and
      clears.
    - **The system.** `nadir::steering`, first in the tick's `Movement`
      stage, before `nadir::movement`, and not while the game is paused,
      works out every agent's velocity, then writes them all, giving a
      `Velocity` to an agent that has none. It reads the `Collisions`
      world as the last tick left it, as `Gameplay` does: an agent's
      center is its `Collider`'s, or its position, and its neighbors are
      found within its `radius` plus twice as far as it goes in its
      horizon at the faster of its desired and current speeds.
    - **Determinism.** The functions use `+`, `-`, `*`, `/`, `sqrt` and
      comparisons alone, and turn by constants, so each gives the same
      bits on every system (ADR-0025, ADR-0106).
    - **F4.** The overlay "Steering", ticked at first, draws each agent's
      desired and chosen velocities as arrows reaching where each would
      take it in its horizon, and the danger zones as circles.
- **Consequences:**
  - Good: two agents pass each other, head on or crossing, without
    overlapping and with few changes of direction, and none waits on the
    other; agents stay apart from colliders that do not steer and from
    dangers a game marks.
  - Good: a tick of 1,000 agents costs one `circle` query an agent, and
    16 to 22 scores of at most 8 neighbors only for an agent whose desired
    velocity meets something: 3.1 to 3.4 ms on an i7-11800H, one thread
    (`steering_1k`, about 400 of the 1,000 turning aside), of which the
    queries are about 1.4 ms. No budget in `docs/00-overview.md` covers
    steering yet.
  - Bad: two agents that steer each dodge the whole way, so they pass
    wider than either needs to.
  - Bad: only directions at the desired speed are tried, so an agent
    never slows to let another by; in a crowd converging on one place,
    every candidate may meet someone, the least urgent wins, and agents
    without solid colliders may overlap.
  - Bad: an agent spawned this tick is not seen as a neighbor until the
    next, and a neighbor faster than twice the agent's speed may be seen
    late.
  - Bad: tiles are not neighbors: an agent dodging toward a wall slides
    along it.
  - Follow-up: M14.7 moves the fleet's raiders onto `Steering`.
- **Alternatives considered:**
  - The component naming a behavior: less code in a game, but the engine
    would hold targets by entity, follow `Navigation`'s paths itself, and
    grow with every behavior.
  - Plain sampling, as the spec first worded it: the jitter above, and
    overlaps of up to 2.8 px head on.
  - Reciprocal sampling, which the user chose first: the overlaps and
    jitter above, even with the convention to keep right and narrowing.
  - Optimal reciprocal collision avoidance (ORCA), or hybrid reciprocal
    velocity obstacles: exact, but they need a small linear-programming
    solver per agent, or cones built per neighbor.
  - `Steering` reflected and saved: prefabs would gain fields few games
    set, and `desired` is rewritten each tick anyway.
- **Revisit when:** a game's agents need to slow or wait for each other;
  a crowd of a game jams or overlaps where agents should flow; or a game
  needs steering in prefabs or saves.

## ADR-0127 — The game UI toolkit is a crate of its own, `nadir-ui`, at layer 4 over nadir-render; nadir-debug's UI keeps its own code; layout is one pass over the sizes of the pass before; focus moves to the nearest widget in the pressed direction

- **Status:** Accepted: the user chose on 2026-12-19 that the toolkit is a
  crate of its own, `nadir-ui`, and that nadir-debug's UI keeps its own
  code, and accepted the rest, M15.1's own design, which the decision
  lists as proposed, later that day.
- **Date:** 2026-12-19
- **Context:**
  - M15.1 starts G16 of the space fleet study, the game UI toolkit
    (`docs/space-fleet-games.md`; ADR-0104, the space fleet milestones):
    rows, columns, grids and overlays, ids from a hash of the label path,
    focus that moves to the nearest widget in the pressed direction, and
    the menu kit's screens on the new layout. Its "Decide first" asked
    whether the toolkit stays in the facade's `menu` module or becomes a
    crate, `nadir-ui`, at layer 3 over nadir-render and nadir-input, and
    whether the debug UI shares its code.
  - The menu kit (M9.2, ADR-0076: immediate mode, read from the game's
    actions in ticks) is 878 lines in `crates/engine/src/menu.rs`. Only
    `MenuInput::read` needs the ECS. The facade is the largest crate, at
    about 38,500 lines, and the study sizes the toolkit L.
  - nadir-debug's UI, about 12,500 lines, runs each frame on the live
    pointer and is not replayed; the studio draws it in its release
    builds (ADR-0108). The facade depends on nadir-debug, behind `dev`, so
    nadir-debug can use nothing of the facade's.
  - A crate depends only on crates in lower layers
    (`docs/01-architecture.md`, "Layers"), and nadir-render is at layer 3,
    so a crate over nadir-render cannot be at layer 3 itself.
  - No golden scene drew the sandbox's menus, which M15.1's acceptance
    names.
  - The user was asked on 2026-12-19, with each option's cost: a crate,
    with a README, copies of `LICENSE` and `NOTICE`, a row in the
    dependency matrix and the diagrams, or the facade, which grows and
    which nadir-debug could never share; and nadir-debug kept apart, or
    sharing ids and layout at the cost of reworking it and the studio
    within M15.1.
- **Decision** (the user chose the first two on 2026-12-19):
  - **A crate of its own, `nadir-ui`,** published to crates.io with the
    others, which makes 16, and re-exported by the facade as `nadir::ui`.
    Its row in the dependency matrix allows nadir-core, nadir-input and
    nadir-render, and nadir-platform for its tests' allocation counter,
    as a dev-dependency only, as nadir-audio's tests use it. It sits at
    layer 4, beside nadir-debug, not at layer 3 as the question said,
    because it depends on nadir-render. In M15.1 it uses nadir-core and
    nadir-render; nadir-input joins when its widgets read input (M15.2,
    M15.3).
  - **nadir-debug's UI keeps its own code.** nadir-debug does not depend
    on nadir-ui, and its row in the matrix is unchanged.
  - Proposed, M15.1's own:
    - **Ids.** A `UiId` is a 64-bit hash, by nadir-core's `FxLikeHasher`,
      of its parent's id and a key: a label, or an explicit key, such as
      a list row's index or its item's id, that stays the same while the
      text shown changes. `Layout::id` hashes a key under the innermost
      open container.
    - **Layout, one pass each time it runs.** `Layout::begin` takes the
      UI's size; the code opens and closes containers, places widgets of
      a given size in them, and `Layout::finish` ends the pass. A
      container arranges its children in a row, a column, a grid of fixed
      cells, or an overlay, all at its origin. It has padding on each
      side, spacing between children, an alignment of its children across
      (start, center, end or stretch; in a grid's cells and an overlay,
      both ways), and a width and a height that each fit its children,
      are fixed, or fill the space its parent offers, clamped between a
      minimum and a maximum. With an anchor, a container leaves its
      parent's flow and goes to a point of the UI given as a fraction of
      its size, plus an offset, with the same fraction of the container on
      it (the screen's edges), or to a UI point with a pivot.
      `Anchor::world` finds that point from a world position, through
      nadir-render's `WorldToScreen` and `UiSpace`. With nothing open, a
      container without an anchor, or a widget, goes at the UI's top-left
      corner.
    - **The sizes of the pass before.** Each container and widget keeps
      its rect by its id for the next pass. Where this pass needs a size
      it does not know yet, it uses that one: to place a container by its
      right, bottom or middle, to align a child in a parent that fits its
      children, or to fill a parent that does, across its flow. Along a
      row's or a column's flow, a fill takes the rest only of a size set
      as the parent opened, and fits in a parent that fits, as the rest of
      a size from the pass before would grow each pass by the children
      after the fill. The first pass uses the
      container's minimum size, 0 unless it sets one, and a layout whose
      sizes change settles in the next pass. A fill whose space is not
      known yet fits instead.
    - **What a container fits.** Its children, from its content's origin
      to the far edge of the farthest one: space before the first child
      counts, and space after the last does not.
    - **Focus.** A focusable widget belongs to the innermost open
      container that is a focus scope (`Scope::Own`), or else to the
      root's: a window keeps its own focus. `Layout::nearest` and
      `Layout::move_focus` choose by the rects of the pass before: among
      the scope's focusable widgets whose center lies past the focused
      one's in the pressed direction, the one with the least gap along
      the direction plus twice the gap across it; a tie goes to the one
      whose center is nearer across, then nearer along, then listed
      first. With nothing that way, `Wrap::Around` goes to the one, among
      those whose center lies behind the focused one's, that lines up
      best across and lies farthest back, and stays where nothing lies
      behind either, such as Right in a column; `Wrap::Stop` stays.
    - **The menu kit stays in the facade,** as `nadir::menu`, its API
      unchanged. Each `Menu` keeps a `Layout`: its column is a container
      anchored to the UI's top edge, at its left, middle or right
      (`MenuStyle::align`), `MenuStyle::top` down, of a fixed width (the
      rows' and the padding on both sides), with `MenuStyle::gap` between
      the rows and `MenuStyle::padding` round them; its panel is that
      container's rect; and its rows' ids are their indexes, explicit.
      Up and down move the focus with `Layout::nearest` and
      `Wrap::Around`. The sandbox's screens show what they showed: four
      golden scenes of its menus (main, display, audio and controls),
      drawn before the change, match after it.
    - **No allocation once warm.** A pass that places what the one
      before did allocates nothing.
- **Consequences:**
  - Good: the toolkit needs no ECS, builds and tests alone, and leaves
    the facade its glue; nadir-debug or the studio could take it up later
    without the facade.
  - Good: one pass a tick or frame, with no tree of widgets kept: the
    immediate mode ADR-0076 chose.
  - Bad: a 16th published crate, with its README, license copies and
    row in the matrix and the diagrams to keep true; the release that
    first publishes it needs a crates.io token that may make new crates
    (`docs/05-release.md`).
  - Bad: two immediate-mode UIs with ids and simple layout of their own,
    a few hundred lines that do the same work differently.
  - Bad: a size that changes shows one pass in the old place before it
    settles.
  - Bad: a menu page that starts with `MenuPage::space` now has its panel
    include that space; no page of the sandbox's does.
  - Follow-up: M15.2 to M15.4 build their widgets, drag and drop and
    styles in nadir-ui, with the facade's glue (their titles say
    "facade").
- **Alternatives considered:**
  - The facade's `menu` module: the smallest change, but the largest
    crate grows by the toolkit, and nadir-debug could never share it (the
    user chose the crate).
  - The crate at layer 3: it would depend on another crate of its own
    layer, which the layers forbid.
  - nadir-debug sharing ids and layout: two models (live frames for
    developers, replayed ticks for players), and the studio's UI at risk
    for nothing M15 needs (the user chose to keep them apart).
  - A retained tree of widgets: ADR-0076 chose immediate mode, which
    keeps a screen's items beside what they do.
  - Containers given as closures, as nadir-debug's `horizontal` is: the
    menu kit's page keeps its column open across calls, which a closure
    cannot.
  - A container fitting the union of its children: its rect would not
    start where it was placed when it starts with space.
  - Focus by order alone, as the menu kit's was: it cannot move across a
    grid or between columns.
- **Revisit when:** nadir-debug and nadir-ui grow the same part a second
  time beyond ids and simple layout, such as text measurement or scroll
  areas (M15.2); the studio needs a widget styled for players; or a
  layout's one-pass settling shows on screen in a game.

## ADR-0128 — Threads: a job pool in nadir-core, background jobs that land on a fixed tick, and a parallel schedule a game may choose; the single-threaded schedule stays; no `unsafe` unless absolutely necessary

- **Status:** Accepted in part: on 2026-12-19 the user chose to add a job
  pool and background jobs for the single-threaded schedule, and a
  parallel schedule a game may choose instead, with `unsafe` only if
  absolutely necessary. On 2026-12-22 the user accepted the pool's design,
  in `nadir_core::jobs` (M16.1). As built in M16.2, `Config::threads` is a
  new public field of `Config`, a break for a game that gives every field,
  and holds a `Workers`, `Count(0)` by default. On 2026-12-22 the user also
  accepted the background jobs' design (M16.3): they run on the pool's own
  workers, a job's ticks stand still while the game is paused, a result not
  taken in the tick it lands on is dropped, and frame systems get no result
  sooner until a game asks. On 2026-12-22 the user accepted the design of
  a world threads can share too (M16.6, split into M16.4, M16.5 and M16.6),
  with no store for a resource that can't be thread-safe until a game needs
  one: inserting such a resource doesn't compile. Measured in M16.6 on an
  i7-11800H, the locks change a tick of 5,000 entities by less than its
  runs differ, and make spawning and despawning 100 entities through
  commands take 13.6 µs in place of 7.3 µs, a cost the user accepted. On
  2026-12-22 the user accepted the rest of the design too (M16.7): declared
  access, checked under both schedules, and the world lent to the workers
  in an `Arc`. The threads take systems from a list they share, for which
  `nadir_core::jobs` gets a method, `Background::invite`. As built, nadir-ecs's
  `SystemInfo` borrows its system's access, so it has a lifetime and one
  more public field, a break for code that names or builds one. On
  2026-12-24 the user chose a field of its own for a game's choice of
  schedule (M16.8): `Config::schedule`, `ScheduleMode::Serial` by default,
  beside `Config::threads`. As built, nadir-core's `ScopeRecord` also says
  which thread recorded it. Each is one more public field, a break for code
  that gives every field.
- **Date:** 2026-12-19
- **Context:**
  - ADR-0006 runs the simulation on one thread: a sparse-set entity
    component system (ECS) behind `RefCell`, systems in stage and
    insertion order, and no parallel systems, because determinism
    (replays and tests, ADR-0025) mattered more than parallel speed.
  - ADR-0006's trigger to revisit, ECS overhead above 25% of a tick at
    budget load, is not met. In `bench/baseline.json`, recorded on a
    machine this record cannot name, a join of two or three components
    over 5,000 entities takes 8 to 14 µs, and a facade tick of 5,000
    entities 2.39 ms of its 4 ms budget. The heavy parts are collision
    (1.49 ms for the spatial hash and 1.05 ms for move-and-slide, of
    5,000 entities) and A* (5.3 ms across a 256 × 256 grid).
  - Threads already run beside the simulation: the audio thread, the
    asset server's workers, the `dev` watchers and the diagnostics
    channel's input and output. Only the main thread touches the ECS and
    the GPU (`docs/01-architecture.md`, "Threading model").
  - On 2026-12-19 the user asked for the engine to handle more complex
    CPU work, with a single-threaded choice kept for developers. Four
    ways were weighed: a job pool inside a system, background jobs
    across ticks, parallel systems and a render thread.
  - The constraints:
    - No third-party crates (`AGENTS.md`, rule 1), so no rayon.
    - `unsafe` only in nadir-sys, nadir-platform and nadir-gfx (rule 3),
      and by the user's choice not even there unless it is necessary.
    - No heap allocation in a steady frame's ECS iteration or collision
      (`docs/00-overview.md`).
    - The same world hash on every OS (ADR-0025).
    - nadir-ecs and nadir-collision may depend on nadir-core alone.
    - The overview assumes a dual-core CPU at least.
- **Decision** (the user chose the first three on 2026-12-19):
  - **A job pool and background jobs, for the single-threaded
    schedule.** A system may split a heavy loop across worker threads,
    and start work whose result lands on a later tick.
  - **A parallel schedule a game may choose.** Systems whose data does
    not overlap run at the same time. A game that doesn't choose it runs
    as before.
  - **`unsafe` only if absolutely necessary.** A task that finds no safe
    way stops and asks, with its measurements, and that decision gets a
    record of its own. Rule 3 still holds.
  - Proposed, the design:
    - **The pool is `nadir_core::jobs::JobPool`** (M16.1), in the one
      crate every other can reach. Its workers start once, 0 for none,
      and the calling thread works too. `map_chunks` splits a slice into
      chunks whose size depends on its length alone, never on the number
      of workers, and writes the results in chunk order, so 0 workers or
      16 give the same bits. A chunk's data is copied into buffers the
      workers own, swapped through bounded channels, which M16.1 checks
      allocate nothing once warm. Lending the caller's slices to threads
      that outlive the call would need `unsafe`.
    - **The facade's `Config::threads`** sets the workers
      (`Workers::Auto`, one fewer than the cores, or
      `Workers::Count(n)`), and from M16.8 the schedule:
      `ScheduleMode::Serial`, the default, or `ScheduleMode::Parallel`.
    - **Background jobs land on a fixed tick** (M16.3). A job's result
      comes back the number of ticks after its start that its system
      gave. That tick waits for it if no worker has finished it, so a
      slow machine gives the same world as a fast one.
    - **A world threads can share** (M16.6). Storages, resources, the
      entity allocator and the command queue move from `RefCell` to
      `std::sync` locks taken without waiting, so a conflicting borrow
      still panics, naming the system and the type. `Component` and
      resources become `Send + Sync`. One world serves both schedules.
    - **Declared access** (M16.7). A system lists the component,
      resource and event types it reads and writes, and whether it
      spawns entities. In the parallel mode, a stage runs at once the
      systems whose accesses don't conflict, keeps insertion order
      between those that do, and runs a system with no declared access
      alone. Each system's commands go in a buffer of its own, applied
      in insertion order, and spawning counts as access, so entities get
      the ids the serial schedule gives them. A borrow outside a
      system's access panics. So the parallel schedule gives the world
      the serial one gives.
    - **The world reaches the workers without `unsafe`**, and without an
      allocation a tick (M16.7). Keeping it in an `Arc` that the
      schedule lends the workers for a stage is the first way to try.
- **Consequences:**
  - Good: games use more than one core for heavy loops, slow searches
    and, once they declare their systems' access, whole systems, while a
    replay gives the same hashes under either schedule and any number of
    workers.
  - Good: a game that changes nothing runs as before, on one thread.
  - Bad: `Send + Sync` on `Component` and resources breaks a game whose
    component or resource holds an `Rc` or a `Cell`, a break of
    nadir-ecs's public API that is allowed before 1.0 with this record.
    A resource that can't be thread-safe needs a store of the main
    thread's, as M16.6 decides.
  - Bad: every borrow of a storage takes a lock in place of a `RefCell`
    count, under the serial schedule too; M16.6 measures it.
  - Bad: copying chunks into the workers' buffers costs time that
    borrowing would not; M16.1 measures it.
  - Bad: the parallel schedule helps only a game whose systems declare
    their access, and a dual-core machine gets one worker.
  - Follow-up: M16.1 to M16.9 build it; M16.8 makes the profiler and the
    trace export show the workers' scopes.
- **Alternatives considered:**
  - rayon: third party (`AGENTS.md`, rule 1).
  - `std::thread::scope` for each loop or stage: safe, but it spawns
    threads and allocates on every call, against the allocation budget.
  - A pool that lends the caller's slices to its workers, as rayon's
    does: it needs `unsafe`, which nadir-core may not hold, and
    nadir-ecs and nadir-collision can reach no crate that may.
  - A second, thread-safe world type beside the `RefCell` one: two
    copies of the ECS to keep alike.
  - A parallel schedule whose results depend on timing: replays and the
    determinism test would fail.
  - A render thread, drawing a frame behind the simulation: not asked
    for; it breaks "only main touches the GPU" and adds a frame of lag.
  - Staying single-threaded (ADR-0006): the user chose to add threads.
- **Revisit when:** copying into the workers' buffers takes more than a
  quarter of a pooled loop's time in its benchmark; the locks make a
  serial tick more than 10% slower (M16.6); or the parallel schedule
  gives a different world hash from the serial one on any OS.

## ADR-0129 — The UI toolkit's widgets: a pass over the layout that records its draws, text measured through a trait, icons in no-break spaces, and typed text from the events since the last tick

- **Status:** Accepted: the user accepted the design as written on
  2026-12-21.
- **Date:** 2026-12-19
- **Context:**
  - M15.2 builds the game UI toolkit's widgets on M15.1's layout
    (ADR-0127: the toolkit is the crate `nadir-ui`, at layer 4 over
    nadir-render, in immediate mode, laid out in one pass over the sizes
    of the pass before): nine-slice panels, labels that wrap, rich text
    with colors and inline icons, images, buttons, toggles, sliders,
    progress bars, lists, scroll areas, tabs and text fields. It asks for
    a test of each, a golden scene, 500 widgets timed, and no allocation
    once warm.
  - nadir-ui may depend on nadir-core, nadir-input and nadir-render
    (`docs/01-architecture.md`, "Dependency matrix"). A
    `nadir_render::Font` is decoded from its file through nadir-assets
    and nadir-codec, which nadir-ui may not use, so its tests cannot make
    one. nadir-debug met the same problem with a trait of text metrics
    (M7.5).
  - The menu kit (ADR-0076) reads the game's actions in ticks, so that a
    replay replays what the keys and a pad did, and draws in frames.
  - The facade's `UiEvents` resource holds one frame's typed text and
    keys, and `App::update` empties it each frame. A frame runs no tick
    or several, so a UI that runs in ticks would miss a frame's typing or
    read it twice.
  - nadir-render's text layout breaks lines only at a space, and draws a
    no-break space (U+00A0) as its space glyph, which it never breaks at.
  - The roadmap's "scroll areas moved by the wheel, a drag or a pad"
    leaves open what a drag moves.
- **Decision:**
  - **A `Ui` kept, and a `UiPass` for each pass.** `Ui::begin` takes a
    `UiInput`, a `UiStyle` and a `TextMeasure`, moves the focus by the
    directions pressed (repeating after 24 passes held, then every 6),
    and gives a `UiPass`, whose methods are the widgets. Each widget
    measures itself, is placed at once by `Layout::widget` or
    `Layout::focusable`, reads what the player did to it, and records its
    drawing. Focusable widgets take their ids from their labels, from a
    key the game gives (rows and text fields), or from their index (tabs);
    others from a count in the pass.
  - **Draws recorded, then replayed.** The pass records its draws in the
    `Ui`, and `Ui::draw`, from a frame system, replays them into the
    frame's `UiList`. A panel's frame is recorded as a slot when the
    panel opens and given its rect when it closes, so it lies behind its
    children. The recording keeps its buffers, so a warm pass allocates
    nothing.
  - **Text measured through a trait,** `TextMeasure`: a line's height, a
    text's size, and each glyph's place. `FontMeasure` measures with a
    loaded `Font`; nadir-ui's tests use a fake of fixed widths.
  - **Nine-slice frames** (`NineSlice`): a texture region and its border
    in texels; the corners are drawn at their size, the edges and middle
    stretched, and corners larger than the rect shrink by one shared
    ratio.
  - **Inline icons as no-break spaces.** Rich text keeps nadir-render's
    color markup, and `{i:N}` becomes the fewest no-break spaces as wide
    as icon `N`, so the font lays out the icon's room and wraps round it
    as round a word. The icon is drawn in the middle of its room and of
    its line.
  - **Scroll areas** are columns scrolled by an offset (a new
    `Container::scroll` field, which `Container::scrolled` sets), clipped
    with `UiView::clipped` to `Layout::current`, the open container's
    rect. The wheel moves the innermost area under the pointer that can
    scroll; the click drags the scroll bar's thumb, and a press on the
    track puts the thumb's middle there first; a widget the keys or a
    pad focus is scrolled into view. The offset is held between 0 and how
    far the content reaches past the area, and a change shows in the
    next pass. "A drag" is the thumb's: dragging the content itself, as
    on a touch screen, is not built.
  - **Text fields** are edited once activated. `Ui::editing` names the
    field, for the game to turn on `Input::set_text_mode`; the typed
    text and the keys Backspace, Delete, Left, Right, Home and End,
    repeats included, edit it, up to a number of characters; and Enter,
    Escape, a click elsewhere, the window losing the focus, or a pass
    that does not show the field ends editing. While a field is being
    edited, the keys move no focus.
  - **The facade's glue:** `TickUiEvents`, a resource of the window's UI
    events since the last tick, which `App::update` fills and empties
    after each tick, so a tick system sees each key and character once;
    and `nadir::read_ui_input`, which reads a `UiInput` from the world as
    `MenuInput::read` does, with the wheel and the typed events added.
    `MenuInput` is left as it is.
  - **`UiStyle` in code,** with default sizes and colors; M15.4 cooks it
    from data.
- **Consequences:**
  - Good: every widget is tested without a GPU or a font file; a warm
    pass of a screen of every kind of widget allocates nothing
    (`crates/ui/tests/allocations.rs`); `ui_500`, a screen of 500
    widgets laid out and replayed, takes 0.10 to 0.11 ms on an
    i7-11800H, for M15.4's budget.
  - Good: the layout grows without a break: `Container` is
    `#[non_exhaustive]`, and `Layout` gains `current`, `extent` and
    `scope`.
  - Bad: what the wheel and the scroll bar do shows a pass later, as the
    area's content is measured only as it closes.
  - Bad: the pointer, the wheel and typed text are not in replays; M15.3
    makes a click that changes the game an action or an event that a
    replay records.
  - Bad: `TickUiEvents` keeps the events while no tick runs, and drops
    the oldest half past 4,096, as `UiEvents` does.
  - Bad: an icon needs the font to have a space.
  - Follow-up: M15.3 builds drag and drop, tooltips, modal windows and
    context menus on these widgets; M15.4 cooks `UiStyle` from data,
    makes the menu kit's look the default, and sets the UI budget from
    `ui_500`.
- **Alternatives considered:**
  - Measuring text with `&Font` alone: nadir-ui's tests could not make
    one.
  - Drawing straight into the frame's `UiList` from the tick system: a
    frame with no tick would draw nothing, and two ticks would draw
    twice.
  - Icons as draws between runs of text: nadir-render lays out one text
    at a time, so the toolkit would have to break lines itself.
  - Reading typed text from `UiEvents` in a tick: lost in a frame with no
    tick, doubled in a frame with two.
  - Adding the wheel and typed text to `MenuInput`: new public fields on
    an exhaustive struct break the games that build one.
  - Scrolling by dragging the content: no supported OS has a touch
    screen as its main input (`AGENTS.md`, "Targets").
- **Revisit when:** `ui_500` takes more than the UI budget M15.4 sets; a
  game needs icons in a font with no space; or a player's report asks to
  drag a list's content.

## ADR-0130 — Drag and drop with a payload of the game's type, tooltips, modal windows and context menus over the rest; what a click or a drop changes reaches replays as player commands, in replay format version 2

- **Status:** Accepted: the user chose player commands for replays on
  2026-12-21, and accepted the rest of the design as written the same
  day.
- **Date:** 2026-12-21
- **Context:**
  - M15.3 adds to the game UI toolkit's widgets (ADR-0129) drag and drop,
    with a payload of a game type that each target accepts or refuses, by
    the pointer and by a pad (confirm picks up, the focus moves, confirm
    drops); tooltips; modal dialogs; and context menus. It asks that a
    click that changes the game reach it as an action or an event that a
    replay records, and that a replay of a session with drags match.
  - A replay holds each tick's actions alone (ADR-0025). The pointer, the
    wheel and typed text are not actions, so a drop made with the mouse
    would not replay. A drop made with the keys or a pad would, as the
    UI runs in ticks on the actions (ADR-0076, ADR-0129).
  - The replay format, NRPL, is at version 1, and the facade's
    determinism test compares a recording byte for byte with its fixture,
    `crates/engine/tests/determinism/replay.nrpl`.
  - `Ui` is `Clone` and `Send`, and a warm pass allocates nothing
    (ADR-0129). The ECS already has a `Commands` type, in the prelude.
  - Asked on 2026-12-21 how a drop by the pointer should reach replays,
    the user chose commands: the game makes each such change a command of
    its own type, which replays record.
- **Decision** (the user chose player commands on 2026-12-21; the rest is
  proposed):
  - **Slots.** `UiPass::slot(key, size, item, accepts)` is a focusable box
    holding an `Item<T>` (a payload of the game's `Copy` type and the
    sprite drawn for it), and returns a `Dropped<T>` (the payload and the
    slot it came from) in the pass a payload it accepts is dropped onto
    it. Confirm or a click on an item picks it up, and so does the click
    held and moved `DRAG_START` (3) units. While carried, it is drawn at
    the pointer if the click carries it, else on the focused widget, and
    a slot under it or focused is drawn in `UiColors::accepts` or
    `refuses`. Confirm, a click, or the carrying click coming up on a slot
    drops there. A refused payload, a drop on the source or on no slot,
    back, or `Ui::let_go` returns it to its slot, which takes the focus
    back if the keys carried it. A payload of another type is refused.
    The drop changes nothing itself: the game moves the item.
  - **One carry, type-erased.** The `Ui` holds the carried payload as an
    `Arc<dyn Any + Send + Sync>`, written in place for the same type, so
    `Ui` keeps no type parameter, stays `Clone` and `Send`, and a warm
    drag allocates nothing.
  - **A layer over the rest.** The recording gains a second layer, drawn
    after the first, in an unclipped view, into which the carried item, a
    tooltip, a modal window and a context menu draw.
  - **Tooltips.** `UiPass::tooltip(text)` gives the widget or container
    placed last a tooltip, shown once the pointer or the active scope's
    focus has rested on it for `TOOLTIP_DELAY` (30) passes, the pointer's
    winning, below the widget or above it, inside the UI; none while the
    click is held or an item is carried.
  - **Modal windows.** `UiPass::modal(id, container)` opens a panel, in
    the middle of the UI unless anchored, with a focus scope of its own,
    over a shade of the whole UI (`UiColors::shade`). From the pass after
    it first shows to the end of the first pass that does not show it, it
    holds the focus, from its first widget, and the pointer and the wheel
    reach only its widgets; then the scope active before is active again.
    Both ends lag a pass, as the window is usually called after the
    widgets behind it. Back stays the game's.
  - **Context menus.** `UiPass::context_menu(items)` gives the widget
    placed last a menu of rows and returns the row chosen. A new press,
    `UiInput::menu`, opens it while the widget has the focus, at the
    pointer if it is on the widget, else below it, kept inside the UI. It
    holds the focus and the pointer as a modal window does, over one, and
    closes on a choice, back, the menu press, a click outside, or a pass
    that does not call it; back, the menu press and a click outside close
    it before it is drawn. The facade's `read_ui_input` leaves `menu`
    unpressed, since the menu kit's `MenuActions` has no such action, and
    `nadir::ui_press(world, action)` reads it from one of the game's.
  - **Player commands.** A game whose UI changes the game sends each
    change as a value of its own type, which implements `PlayerCommand`
    (`encode` and `decode` to bytes), through the resource
    `PlayerCommands<C>`, which `App::add_player_commands::<C>()` adds; an
    app has one type. A tick system sends, a later one makes the changes,
    and the commands are cleared after the tick. A system at the end of
    the tick records them with the actions. While `App::play_replay`
    plays a replay with commands, each tick's commands are the replay's,
    read a tick ahead with the actions, and those sent live are dropped.
    A tick whose commands the game's type cannot read, or that has
    commands when the game added no type, fails the replay at their
    offset, as a damaged tick does.
  - **Replay format version 2.** Each tick's record is followed by a
    `u32` count of bytes and the tick's commands, each a `u32` length and
    the game's bytes. `InputRecorder::new` still writes version 1, so
    existing recordings and the determinism fixture keep their bytes;
    `InputRecorder::with_commands` writes version 2, with `record_with`
    for a tick's commands. `InputPlayer` reads both, and
    `next_tick_with_commands` gives each tick's command bytes.
- **Consequences:**
  - Good: a drop, a menu's choice or a typed name replays, by whatever
    input made it; `crates/engine/tests/drags.rs` replays a session of
    drags by the pointer and the keys over other live input and holds
    each tick's state.
  - Good: replays of version 1, and recorders that make them, are
    unchanged.
  - Good: a warm pass that drags, shows a tooltip, or holds a context menu
    open in a modal window allocates nothing
    (`crates/ui/tests/allocations.rs`).
  - Bad, breaking (allowed before 1.0, `AGENTS.md` rule 6): `UiInput`
    gains the public field `menu`, so a struct expression that lists
    every field no longer compiles (one written with `..UiInput::NONE`
    does); and `nadir_input::ReplayErrorKind` gains the variant
    `UnreadableCommands`, so an exhaustive `match` on it no longer
    compiles. `UiColors` is `#[non_exhaustive]`, so its new fields break
    nothing.
  - Bad: in a replay, the UI's own state (the focus, what is carried)
    follows the replayed actions and the live pointer, so it can differ
    from the session's. Only commands change the game in step: a game
    must make no change from a UI's result directly.
  - Bad: the keys and a pad move the focus within the active scope
    alone, so they cannot carry an item from one window to another; the
    pointer can.
  - Bad: a modal window and a context menu hold the pointer from the
    pass after they first show to the end of the first pass that does
    not, so a click in the pass one first shows still reaches the widgets
    behind, and one in the first pass that does not show it reaches
    nothing.
  - Bad: one type of player commands for each app.
  - Follow-up: M15.4 cooks the new colors with the rest of `UiStyle`; the
    fleet's refit and cargo screens (M15.6) send their moves as player
    commands.
- **Alternatives considered:**
  - Recording the pointer, the wheel and typed text in replays: the UI
    would replay itself, but a replay would then depend on the window's
    size, the UI's scale and every rect of the layout, so a change of a
    widget's size between builds would change what a replay does.
  - Replaying drags by the keys and a pad alone: a mouse player's drops
    would not replay.
  - A `Ui<T>` for one payload type: a screen of two kinds of slots would
    need two `Ui`s, with two focuses.
  - A new boxed payload each pass: a drag would allocate in every pass.
  - Naming the types `Commands`: the ECS's `Commands` is in the prelude.
- **Revisit when:** a game needs two types of commands, as from a mod
  (M22); a replay's commands grow past the size of its actions in a
  recorded session; or a player's report says a pad cannot carry an
  item between two windows.

## ADR-0131 — UI styles from data: one cooked file gives the look of the UI toolkit and of the menu kit, through the facade's `UiTheme`, which a game asks for its style each frame; the UI's budget is 0.5 ms for 500 widgets

- **Status:** Accepted: the user chose the budget and one file for both
  looks on 2026-12-21, and accepted the rest of the design as written the
  same day.
- **Date:** 2026-12-21
- **Context:**
  - M15.4 builds the last part of the space fleet study's G16 (ADR-0104):
    a `UiStyle` cooked from data, checked by the cook, reloaded while
    `cargo dev` runs, with the menu kit's look as the default style and
    every golden scene unchanged under it.
  - The toolkit's `UiStyle` (ADR-0129) and the menu kit's `MenuStyle`
    (ADR-0076) were two styles made in code. They shared their panel, row,
    focus, accent, text and track colors, but `UiColors` had no title or
    dim text color, and its shade behind a modal window had an alpha of
    128 where the menus' backdrop has 144.
  - nadir-ui, at layer 4, may use nadir-core, nadir-input and
    nadir-render alone (ADR-0127), so it can read no asset itself.
  - A `UiStyle` holds handles and a region of an atlas page. The cook
    decides where a sprite lies in its atlas, so a file must name
    sprites, and what the names give changes when the atlas is packed
    anew.
  - Each kind of file the engine reads has a strict reader in nadir-codec,
    which the cook shares, and a fuzz target; the particle emitter
    (ADR-0122, ADR-0123) is the pattern followed here.
  - `ui_500`, 500 widgets laid out and replayed without the renderer's
    glyphs and batches, took 104 to 109 µs at the median and 111 µs at
    the 95th percentile on an i7-11800H (2026-12-21, one thread, other
    programs running).
- **Decision** (the user chose the first two on 2026-12-21):
  - **The budget:** 500 widgets of the toolkit laid out and replayed in
    0.5 ms a pass or less on the min-spec machine, without the renderer's
    glyphs and batches.
  - **One file for both looks.** `MenuStyle::of(&UiStyle)` makes the menu
    kit's style of the toolkit's. `UiColors` gains `title` and `dim`,
    which no widget of the toolkit draws, and its default `shade` takes
    the menus' alpha of 144. The sandbox's menus read
    `assets/data/ui/menu.jsonc`.
  - **The file,** `data/ui/<name>.jsonc`, cooked to KBJ: it names a cooked
    font, one cooked atlas and the white sprite in it, and may give a
    panel's and a button's frame, each a sprite of that atlas with its
    border, seven sizes and thirteen colors. What it leaves out is the
    toolkit's own default. Any other member is refused. The scale is not
    in it, as it goes with the window and the player's choice.
  - **The cook checks what the file says,** and names the file and the
    field of a mistake. It does not check that the font, the atlas and the
    sprites exist, as those are outputs of other jobs; the game checks
    that as it loads the style, and says which is missing.
  - **`nadir::UiTheme`,** an asset of the facade: `UiTheme::load_now_in`
    loads the file, its font, its atlas and the atlas's pages, and refuses
    a style that cannot be drawn with them. `UiTheme::style(&server)`
    gives the `UiStyle`, looking the font, the atlas and the page up by
    their paths each time, or `None` while one is missing.
  - **Hot reload.** `style` keeps nothing between calls, so a game that
    asks each frame follows a reload of the file, the font or the atlas.
    When the file changes, the engine loads what it names now, once no
    load or reload is pending, and logs a style that cannot be drawn.
  - **A frame's sprite must not be trimmed.** Its border counts texels
    from the image's edges, so a sprite whose clear edges the cook cut off
    is refused, with what to do about it.
- **Consequences:**
  - Good: a game's menus and screens match, from one file that an artist
    can edit while the game runs. On the sandbox, with the cook watching,
    ten edits of the file reached the menus 204 to 444 ms after they were
    saved (median 324 ms).
  - Good: nothing breaks. `UiColors` is `#[non_exhaustive]`, both styles
    can still be made in code, and `MenuStyle::of(&UiStyle::new(…))`
    equals `MenuStyle::new(…)`, which a test holds.
  - Good: `style` allocates nothing, so asking each frame costs a few
    lookups by path.
  - Bad: the shade behind a modal window is darker than M15.3 drew it, by
    default.
  - Bad: a game that asks for its style once, at its start, does not
    follow a reload.
  - Bad: the frames and the white sprite share one atlas, so that a pass
    draws from as few textures as it can. A frame in another folder's
    group must be moved to this one's.
  - Bad: a missing font, atlas or sprite is found when the game loads the
    style, not by the cook, and the studio's broken references do not
    list it, as they do not list a particle emitter's.
  - Bad: an atlas packed anew without a sprite the style names is not
    logged as the style's fault: `style` gives `None`, and the last look
    stays with the regions of the old page.
  - Follow-up: M15.6's screens read a style of their own; M11.6 measures
    the budget on the min-spec machine.
- **Alternatives considered:**
  - Two files, or one for the toolkit alone: the menus and the screens
    would drift apart, or a game would write each color twice.
  - Replacing `MenuStyle` with `UiStyle`: one type, but it breaks each
    game that has menus, for no change on screen.
  - A `UiStyle` kept by the engine, as a resource it updates: a game with
    two styles, such as its menus' and its map's, would need a way to name
    them, which the asset's handle already is.
  - Checking the names in the cook: the cook would have to run the style's
    job after the atlases it names, and cook it again when they change, as
    a level's job does. It would find a wrong name sooner, for more work
    than two or three files a game are worth today.
  - Raw texture regions in the file, rather than sprite names: they would
    be wrong as soon as an image is added to the atlas.
- **Revisit when:** `ui_500` takes more than 0.5 ms on the min-spec
  machine; a game needs frames from more than one atlas, or a frame for
  another widget than a panel and a button; or a wrong name in a style
  reaches a release, which a check in the cook would have stopped.

## ADR-0132 — World views inside the UI: up to four more cameras a frame in named slots, each with a mask of layers, drawn only while the UI shows them, into pooled targets of premultiplied color; `FrameStats` gains `ui_views`, `views` and `view_draws`

- **Status:** Accepted: the cap of four, the camera, the size and the mask
  of each view, and the pooled targets are M15.5's plan, which the user
  approved with the roadmap's M15 (ADR-0104). The user accepted the rest
  of the design as written on 2026-12-21.
- **Date:** 2026-12-21
- **Context:**
  - M15.5 builds the space fleet study's G15
    (`docs/space-fleet-games.md`): minimaps, radars, and a ship turning on
    a pedestal in a refit screen. M15.6, the fleet's screens, uses it.
  - Until now a frame had one camera. The renderer planned one world pass,
    drew it into the virtual image, and then drew the UI over the scaled
    image (ADR-0055).
  - The UI toolkit records its drawing in a tick and replays it in every
    frame (ADR-0129), but a camera moves in every frame. A widget cannot
    hold the camera, or the picture would step 60 times a second beside a
    world that moves smoothly.
  - Extraction culls each sprite, particle pool and trail by the main
    camera (ADR-0119, ADR-0123, ADR-0125), so what only a view sees would
    never reach the renderer.
  - `nadir_collision::LayerMask`, a mask of collision layers, is already
    in the facade's prelude.
- **Decision:**
  - **Slots.** `RenderFrame::views` holds one `WorldView` at most in each
    of four `ViewSlot`s, `A` to `D`. A frame system sets the view, and the
    UI names the slot, with `UiList::view_image` or the toolkit's
    `UiPass::world_view`. `RenderFrame::clear` empties the slots.
  - **A view** is a `Camera2D`, the size of its image in pixels,
    `ViewLayers` (a mask of the 256 sprite layers), and a clear color,
    transparent by default. The mask applies to everything of the world
    that has a layer: sprites, texts, tile layers, particles and strips.
  - **Pixel-perfect,** as the main camera is: a view's zoom is rounded to
    a whole number, at least 1. A game shows more of the world with a
    larger image in a smaller rectangle.
  - **The main camera gets no mask.** Icons for a map alone stand where
    the main camera does not look.
  - **Only what is shown is drawn.** A view that no image shows, or whose
    images are all outside their clips, is not drawn. An image of an empty
    slot is not drawn, and counts in `FrameStats::skipped`.
  - **Premultiplied color.** The image holds color already times its
    alpha, and the UI draws it with one more pipeline of the sprite
    program, blended as premultiplied. What is half transparent or
    additive in a view then does to the UI under it what it would do drawn
    there.
  - **The pool** gives a view a target of exactly its size, whichever slot
    had it before. It destroys those that no view needs before it makes
    others, so it never holds more than four.
  - **Culling.** `RenderFrame::culling` gives a `WorldCulling`, which says
    whether the camera, or a view that draws the layer, shows a box. The
    facade's extraction asks it, so views are set in the `Camera` stage.
    In a frame with views, the renderer also leaves out of each pass the
    sprites and strips that the pass does not show.
  - **Measuring.** Each view drawn has a GPU timer: `GpuTimes::views`,
    `GpuTiming::views`, a line in the profiler's window, and a span in the
    trace. F1's draw calls count the views'.
- **Consequences:**
  - Good: a toolkit panel recorded in a tick shows a picture that moves in
    every frame, and a closed panel's view costs nothing.
  - Good: a frame without views is drawn as before. All 29 golden scenes
    are unchanged, and `facade_cull_50k`, which culls 50,000 sprites, takes
    as long as before the change, about 0.86 ms at the median on an
    i7-11800H.
  - Good: a view shows what the main camera would from the same place,
    pixel for pixel, which a test of 330 sprites, with tiles, texts,
    particles and strips, holds.
  - Bad: `FrameStats` is exhaustive, so a struct literal that names every
    field stops compiling, as in ADR-0119 and ADR-0123.
  - Bad: `FrameStats::sprites`, `strips` and `glyphs` count the main
    camera's pass alone. With views, `sprites` leaves out what only a view
    shows.
  - Bad: each view plans, sorts and packs the world again, so four views
    of a crowded world cost four more passes.
  - Bad: a view whose size changes in every frame remakes its target each
    time. The size of the rectangle can change freely.
  - Bad: a `Multiply` sprite over a view's clear ground darkens nothing,
    as it cannot reach the UI below.
  - Bad: a map cannot show less than a pixel a unit in the world, nor a
    fractional zoom, until M18.6.
  - Follow-up: M15.6 uses a view for its minimap or its refit screen;
    M18.6 brings its zooms to views; M10.3's Metal sources mind that a
    view's image is stored from its bottom row on OpenGL alone.
- **Alternatives considered:**
  - A list of views, with the UI naming one by its index: a view left out
    one frame would renumber the rest, and a panel would show another
    view's picture.
  - The camera in the image that the UI draws: the picture would step with
    the ticks, and two images of one view would draw it twice.
  - Views as textures, with a `Handle<Texture>` a sprite could show: the
    asset server would hold a texture that nothing loads, and a sprite in
    the world could show the view that draws it.
  - A mask for the main camera too: it would let icons stand in place in
    the world. It is one more rule for every sprite a game draws, which no
    game needs yet, and it can be added without a break.
  - Straight (not premultiplied) color in the image: half-transparent and
    additive pixels would be weighed by their alpha twice, and come out
    darker over the UI.
  - Targets kept by slot, or the larger of two sizes reused with a
    viewport: the first keeps targets that nothing uses, and the second
    saves memory for no game measured.
- **Revisit when:** a game needs a fifth view, or icons in place in the
  world that the main camera hides; or the profiler shows views taking
  more than 2 ms of a frame on the min-spec machine.

## ADR-0133 — The 4 ms limit on a storm of loads is checked by a benchmark that fails over its limit, not by `cargo test`

- **Status:** Accepted: the user chose it on 2026-12-26.
- **Date:** 2026-12-26
- **Context:**
  - M5.3's criterion is that a storm of 1,000 loads stalls the main thread
    for no more than 4 ms in a frame. The storm test
    (`crates/assets/tests/storm.rs`) timed each frame's finish by the wall
    clock, in up to five runs 2 s apart, of which one had to keep to the
    limit (ADR-0034), so that a shared machine's busy spell did not fail
    it.
  - ADR-0034's condition to revisit, all five runs over the limit in CI,
    came on 2026-11-21, on `windows-latest` (run 44858165058, slowest
    finishes 4.1 to 19.2 ms). The user kept the test as it was, until the
    next such failure.
  - It has failed that way in 4 of the 24 CI runs on `main` up to
    2026-12-25: three times on macOS, for `5f2ef7c`, `06b802b` and
    `e4849bc`, and on Windows for `472d3a7` (run 51850488165, slowest
    finishes 5.8 to 29.1 ms). The test took 13.6 to 26.5 s in the other
    five macOS runs from 2026-12-20 on, against about 0.6 s when it passes
    at the first try, so they passed at a later one.
  - The last failure stopped the Windows job before the sandbox's tests,
    which roadmap task M16.9 needed from it. No change to the asset server
    came between it and the run before, whose storm passed at the first
    try, and the test passed six times of six on the i7-11800H beside
    other programs.
  - The test ran in the dev profile. The other half of the criterion, that
    the frame which asks for the 1,000 images also keeps to 4 ms, holds
    only in an optimized build, which no automated check ran.
- **Decision:**
  - The benchmark `asset_storm_1k` runs the storm in release mode, 50
    times after its warm-up, with the files in memory. Its number for a
    storm is the longest that a frame spends on assets on the main thread,
    the 1,000 calls to `load` included in the first frame's.
  - A benchmark can have a limit. `cargo xtask bench` writes its report,
    then exits 1 if a median is over its benchmark's limit. The storm's is
    4 ms, and no other benchmark has one yet.
  - `cargo test` keeps a storm of 1,000 files that checks that every image
    loads with its own pixels, and times nothing.
- **Consequences:**
  - Good:
    - A busy CI machine no longer fails the storm, and a failure of it no
      longer hides the tests that come after.
    - Both halves of the criterion are checked by one command, on the
      optimized build that a game ships.
    - A median ignores the few storms that another process holds up, where
      a server that is slow itself is slow in each. With no workers, or
      with a finish that waits for every load, the median was 35.6 and
      12.5 ms, and the run failed. As it is, the median is 0.46 to 0.50 ms
      (i7-11800H, five runs).
  - Bad:
    - CI no longer checks the 4 ms: `cargo xtask bench` is run by hand, and
      only a run of it shows that the limit is broken. What keeps a frame
      short is still tested without a clock (`crates/assets/tests/server.rs`):
      a load and a finish never wait for a file, and a finish stops once
      its budget is spent.
    - A benchmark over its limit ends `cargo xtask bench` before the
      `diagnostics_*` benchmarks, which run in a second build.
- **Alternatives considered:**
  - Keeping the test and running a failed job again by hand: it fails
    about one run in six.
  - Timing the main thread's CPU time: another process's time slice would
    not count, but it needs new bindings in `nadir-sys` and
    `nadir-platform`, and assets may not depend on platform, even for
    tests (M2.3).
  - A higher limit, or more runs, in the test: the slowest finish was
    29.1 ms, so a limit that always passes checks little.
  - A benchmark that only prints its number, as the others do: nothing
    would say that the criterion is broken.
- **Revisit when:** CI gets a machine of its own that runs `cargo xtask
  bench`; or `asset_storm_1k` goes over 4 ms with no change to the asset
  server.

## ADR-0134 — A CSV table needs a schema beside it, a JSONC one may have one, and a schema's fields are required unless it says otherwise

- **Status:** Accepted: the user accepted it as written on 2026-12-26.
- **Date:** 2026-12-26
- **Context:**
  - Roadmap task M17.2 has the cook turn CSV tables into KBJ and check them
    by a `<table>.schema.jsonc` of types, ranges, defaults, ids and
    references (ADR-0104, the game of ships in space; its study,
    `docs/space-fleet-games.md`, G17). Neither says what the cook does with
    a table that has no schema, whether a schema may go with a table in
    JSONC, or how the schema file is written.
  - Later tasks rely on the answers: the fleet's hulls, weapons and items
    (M17.6), rule tables "from M17.2's CSV or JSONC" (M18.8), and mods that
    change records "checked against the tables' schemas" (M21.3).
  - Every cell of a CSV file is text (M17.1). Neither of the workspace's
    games has a CSV file or a schema yet, so nothing in it breaks.
- **Decision:**
  - A `.csv` below `data/` with no schema beside it fails the cook. A
    `.jsonc` there with a schema is a table, a list of objects held to the
    same checks, and one without stays plain data.
  - A schema is one JSONC object: `id`, the field whose values name the
    rows, and `fields`, by name, each with a `type` and that type's keys. A
    key or a type that the cook does not know is an error.
  - A field is required unless it has `"required": false` or a `default`.
  - In a CSV cell, a list's items are separated by commas. An empty cell is
    no value, never an empty string.
  - A reference is written as the other table's path and holds a row's id.
    Tables may refer to themselves and to each other.
  - Schemas are checked before any job runs, and are not written to the
    output or the pack.
- **Consequences:**
  - Good:
    - A misspelled column, a number typed as text and a reference to a row
      that is gone all fail the cook, with the line and the column.
    - The same rows cook to the same bytes from CSV and from JSONC, so a
      table can change format without a change to the game.
  - Bad:
    - A CSV file cannot be tried without writing a schema first.
    - A list whose strings hold commas cannot be written in CSV: such a
      table is written in JSONC.
    - A game has no schemas at run time. M21.3 needs them there, so it has
      to ship them, and move their reader and the checks, which are in
      `nadir-cook`, to a crate that the game links.
    - A file named `<name>.schema.jsonc` below `data/` was plain data
      before, and is now a schema.
- **Alternatives considered:**
  - Cooking a CSV file with no schema as text: the game would parse numbers
    from strings, and a mistake would show only when it loads them.
  - Guessing each column's type from its cells: one cell of text would
    change what the whole column is, without an error.
  - Schemas for CSV only: the study asks for checks on JSONC tables too,
    and M18.8 reads both.
  - Fields optional by default, as JSON Schema has them: a forgotten cell
    would pass.
  - A separator of its own for lists, such as `|` or `;`: commas read
    better, and a spreadsheet puts the quotes they need around the cell
    itself.
- **Revisit when:** a table needs a list of strings with commas and has to
  stay in a spreadsheet; or M21.3 ships the schemas with the game.

## ADR-0135 — A sprite's sidecar lists its points and shapes by name, a slice's point is its pivot or its box's center, and prefabs don't name them yet

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-26; the rest is how M17.3 built them. ADR-0138 looked again at
  prefabs that name a shape, for the fleet's ships, and left them out.
- **Date:** 2026-12-26
- **Context:**
  - Roadmap task M17.3 has a sprite carry named points and hit shapes, from
    its sidecar or from an Aseprite export's slices (named boxes), into the
    atlas file and the game (ADR-0104, the game of ships in space; its
    study, `docs/space-fleet-games.md`, G18). It leaves open how the sidecar
    writes them "per frame or for the whole sheet", where the point of a
    slice with no pivot is, and whether a prefab can name a shape.
  - The atlas file is at version 2 (ADR-0035), and its reader refuses a
    member it does not know.
  - Which outlines are convex was `nadir-collision`'s to say
    (`ConvexPolygon::new`, M13.2). Neither `nadir-codec` nor the cook may
    depend on that crate.
- **Decision** (the user chose the first three on 2026-12-26):
  - `points` and `shapes` are lists of entries, each with its own `name`. An
    entry may have a `frame`, one or `[first, last]`, and the same name can
    come again on other frames. An entry with no `frame` holds on every
    frame that no other entry of its name does.
  - A slice becomes a box and a point of its name. The point is the slice's
    pivot, or its box's center if it has none.
  - Rust alone makes colliders of shapes for now: `Collider::from_atlas` and
    `Hull::from_atlas`. A prefab still writes its shape out.
  - A sidecar's entry takes the place of a slice's point or box of its name,
    on the frames the entry holds on. A slice's first key holds on the
    frames before it too, as in Aseprite's own code.
  - The atlas file goes to version 3, whose sprites may have `points` and
    `shapes`, each entry with the first and last frame it is on. Files of
    versions 1 and 2 are refused as not supported, and cooked again.
  - The rule for a convex outline moves to `nadir_core::math::convex_winding`,
    which the collision world, the atlas file's reader and the cook all call.
  - A sidecar has no `box`: a box that turns with its entity has to be a
    polygon (ADR-0106).
- **Consequences:**
  - Good:
    - An artist places a hand or a hit box in Aseprite, or in one line of the
      sidecar, and a mistake fails the cook with its place.
    - A shape that cooks makes a collider: both sides go by one rule.
  - Bad:
    - A cooked folder or a `game.kpak` from before this version has to be
      cooked again. `nadir_codec::atlas::ErrorKind` gains variants, and is
      `#[non_exhaustive]` from now on: code that matches it needs a `_` arm.
    - A slice's box does not turn with its entity, and nor does the place of
      a box or a circle off the pivot. An outline that must turn is written
      as a polygon.
    - Nothing changes a collider as its sprite's animation shows other
      frames, or mirrors it with the sprite: the game does, if it needs to.
  - Follow-up: M17.4 traces shapes from a sprite's alpha, and M17.6 gives the
    fleet's ships their slots and outlines, where a prefab that names a shape
    may pay for itself.
- **Alternatives considered:**
  - An object keyed by name, such as `"points": { "hand": { "at": … } }`:
    shorter for one place, but a name on several frames needs a list inside
    it, so there would be two forms to read and to explain.
  - One list for each frame: a sheet of 40 frames would repeat what does not
    change 40 times.
  - A slice with no pivot giving no point: a point would need a pivot turned
    on in Aseprite for each slice, and forgetting it would show only in the
    game.
  - A prefab's `{"collider": {"sprite": …, "shape": …}}` now: it needs the
    atlas while the prefab is read, and no game asks for it before M17.6.
  - Reading versions 2 and 3: the cook makes every atlas file, so an old one
    is one command from being new.
- **Revisit when:** M17.6 writes the fleet's outlines and finds a prefab
  repeating what a sprite's shape says; or a game needs its colliders to
  follow its animation.

## ADR-0136 — A traced shape is an entry of the sidecar's `shapes`, within 1 px of the pixels of alpha 128 or more, and one of more than 32 parts stops the cook

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-27; the rest is how M17.4 built them.
- **Date:** 2026-12-27
- **Context:**
  - Roadmap task M17.4 has the cook trace a hit shape from a sprite's alpha,
    when its sidecar asks, with marching squares, Douglas–Peucker
    simplification and a convex decomposition (ADR-0104, the game of ships in
    space; its study, `docs/space-fleet-games.md`, G18). It leaves open how
    the sidecar asks, how far the shape may stray and which pixels are solid
    if it does not say, and what happens to an outline that needs more than
    the 32 parts that a shape and a `Hull` may have.
  - A trial over the games' art at alpha 128 and a tolerance of 1 px took the
    fleet's ship from 80 corners to 18, of which 6 turn inward. At 0.5 px the
    steps of the pixels stay, with 26 corners that turn inward. Counting
    every pixel above alpha 0 takes in the whole halo of the fleet's glow.
- **Decision** (the user chose the first three on 2026-12-27):
  - `"trace": {}` is a fourth kind of entry in `shapes`, beside `polygon`,
    `circle` and `parts`. It goes by the rules of ADR-0135: with no `frame`
    it holds on every frame that no other entry of its name does, so a shape
    written for one frame replaces the trace there.
  - `tolerance` is 1 px and `alpha`, the least that counts as solid, is 128,
    unless the entry gives them.
  - A frame whose trace needs more than 32 convex parts is an error, which
    names the entry and the frame. The cook never loosens a tolerance.
  - The outline runs along the pixels' edges, not between their centers, so a
    square of pixels has the four corners an artist sees. Solid pixels that
    meet only at a corner are joined there.
  - The outline's corners are whole numbers of quarter pixels, and only a
    distance is rounded, to an `f64`, to compare it with the tolerance, so
    that every machine cooks the same bytes.
  - A traced shape is written as polygons. The atlas file stays at version 3.
  - The incremental cache keeps a trace as it keeps the rest of an atlas
    group: the group is traced again only when one of its files changes.
- **Consequences:**
  - Good:
    - One line gives a sprite, or each frame of a sheet, a hit shape that
      follows the art as it changes.
    - A part made this way always makes a collider: it goes by the same
      check as a written polygon.
  - Bad:
    - A small change to the art can change the parts of its shape, and with
      them how a replay plays.
    - The split is not always the fewest parts possible: a merge that a
      better cut would allow can be missed. It keeps at most two cuts at
      each inward corner (Hertel and Mehlhorn), and more only to slice a
      convex part of more than 16 points.
    - A change to one image of a group traces every sprite of the group
      again.
  - Follow-up: M17.6 gives the fleet's hulls traced or written outlines.
- **Alternatives considered:**
  - A `"trace"` key of the sidecar's own: shorter for one shape, but a second
    one, or one for some frames, needs a list, and a rule of its own for
    which shape wins.
  - No defaults: every sidecar would repeat the same two numbers.
  - Loosening the tolerance until 32 parts are enough: the cook would always
    finish, but the shape would stray further than the sidecar says, and
    could change a lot after a small edit.
  - Marching squares between the pixels' centers, by their alpha: smoother on
    soft edges, but it cuts half a pixel off each corner of a square, and
    simplifying what is left tilts its sides.
  - A cache of traces for each image: another file format to check, to save
    a few milliseconds a sprite.
- **Revisit when:** a game's art needs more than 32 parts at a tolerance its
  author accepts; or tracing takes a noticeable share of a cook.

## ADR-0137 — Stats are a crate of their own, `nadir-stats`, which crates.io gets, with a table of names, and apply flat, then percent, then multiply

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-27; the rest is how M17.5 built them.
- **Date:** 2026-12-27
- **Context:**
  - Roadmap task M17.5 builds stats and modifiers, which the study of space
    fleet games calls L1 (`docs/space-fleet-games.md`). ADR-0104 (the second
    game, of ships in space) made it an engine crate, `nadir-stats`, and left
    its place to a record of its own.
  - Two things about it are hard to change once a game has data: how a stat is
    named in tables and saves, and the order in which modifiers apply, which
    every balance number depends on.
- **Decision** (the user chose the first three on 2026-12-27):
  - `crates/stats` is the package `nadir-stats`, at layer 2, allowed
    `nadir-core` alone. The facade wraps it in a component that saves.
    crates.io gets it, as its 17th crate from this workspace.
  - A game lists its stats, their caps, its stacking groups and its tags by
    name, in one table, `StatDefs`, as it starts. Code uses the small ids that
    the table gives, and data and saves use the names.
  - The order is the base plus flat modifiers, plus percents of that, which
    add up, times multipliers, which compound, then the caps. So
    (100 + 20) × 1.5 × 2 = 360.
  - A stacking group belongs to one step, and counts its highest, its lowest,
    or all of them, each by a factor less than the one before.
  - A block works a stat out when something it depends on changes, and its
    value is the last total of its list of contributions.
  - The library uses no other crate: only its tests use `nadir-core`, for
    seeded random numbers.
  - In the facade, `App::add_stats` turns stats on. `Stats` is a component
    around a `StatBlock`, as neither the block nor the trait `Component` is
    the facade's own type, and Rust allows such an implementation only beside
    one of the two.
  - Modifiers expire by timers of an engine key type, `StatExpiry`, and an
    engine system, `nadir::stat_expiry`. One removed early leaves its timer to
    fire and change nothing (ADR-0121, timers).
- **Consequences:**
  - Good:
    - The rules are tested without an engine, and any program can use them.
    - A tooltip lists how a value was made, and cannot disagree with it.
    - A game without stats has the same saves and world hashes as before.
  - Bad:
    - One order for every game. One that needs a flat bonus after the
      multipliers has to add it in its own code.
    - A game that renames or removes a stat cannot load the saves that hold
      it. M19.5 (saves that survive content changes) drops whole component
      types, not one name inside a component.
    - Every app's tick has one more system, which returns at once without
      stats.
    - A new crate's first release needs a crates.io token that may make new
      crates (`docs/05-release.md`).
  - Follow-up: M17.6 gives the fleet's ships stats, with modifiers from refits
    and skills, shown in tooltips.
- **Alternatives considered:**
  - A module of the facade: no new crate, but its rules could not be tested or
    used without the engine, and M18.8's rules would have to go through the
    facade to read a stat.
  - A Rust enum of stats, given to a generic block: a misspelled stat would
    not compile, but every type that touches a block would carry the enum, and
    tables and saves would still need names.
  - Names alone, with no ids: nothing to keep, but each read would look a name
    up.
  - Multipliers before flat bonuses, so that a flat bonus is never multiplied,
    or modifiers in the order they were added: the first is rarer in such
    games, and the second makes a value depend on which item went on first.
  - Working a value out when it is read: changes in a row would cost one pass,
    but a read would need `&mut` or a lock, and systems read stats at the same
    time under the parallel schedule (ADR-0128).
  - A debug window of stat sources in the engine: only the game knows what a
    source's number means, so the game adds one with `App::add_debug_window`.
- **Revisit when:** M17.6's balance needs a second flat step; a game's saves
  must outlive a stat's name; or a profile shows stats worked out many times
  a tick for one block.

## ADR-0138 — A game reads its cooked tables through `DataFile`, and the fleet builds its ships in Rust from a row and a sprite, so prefabs still name no shapes

- **Status:** Accepted: the user chose the first four points of the decision
  on 2026-12-27; the rest is how M17.6 built them.
- **Date:** 2026-12-27
- **Context:**
  - Roadmap task M17.6 puts the hulls, weapons and items of the fleet, the
    second game (ADR-0104), in tables that the cook checks (ADR-0134). It
    takes its ships' outlines and weapon slots from their sprites (ADR-0135),
    and gives them stats that refits and skills change (ADR-0137). Until
    then, a ship's numbers and its outline were in prefabs, and the weapons'
    numbers and places were in Rust.
  - Four things were open:
    - What a refit changes of the ship. The three slots and the hold's stock
      were the user's choice on 2026-12-21, and only weapons fit a slot.
    - Which skills there are, as nothing in the game earns one before its
      campaign (M18.9).
    - Whether a prefab can name a sprite's shape, which ADR-0135 left to this
      task. The ships' prefabs repeated what their sprites' shapes say.
    - How a game reads a cooked table. The fleet may depend on the facade
      alone, which had no type for one.
- **Decision** (the user chose the first four on 2026-12-27):
  - A weapon can change the ship that carries it. `modifiers.csv` has a row
    for each change: the item, the stat, the operation and the value. The
    slots and the hold's stock stay as they were.
  - The pilot has three skills, from `skills.csv`, always on, each a percent
    on one stat. The hull's own numbers drop to match, so the ship that the
    player starts with flies and fights as before.
  - Rust builds a ship from its row of `hulls.csv` and the sprite that the row
    names, whose shape `hull` is its outline and whose points are its slots
    and its engine. The fleet's four prefab files go. Prefabs still cannot
    name a shape.
  - `nadir::scene::DataFile`, a new asset, is any file that the cook wrote
    from `assets/data/`. `DataFile::read` makes the game's own reflected
    structs of it, and its errors name the file, the row and the field.
  - A ship's `Stats` hold its thrust, turn rate, top speed, damping, hull and
    shield, and nothing else does. `Integrity` and `Shield` keep only what is
    left of the last two.
  - Each source of modifiers has a number that must stay the same: a slot's
    from 0, and a skill's from 16, by its row.
  - A refit that changes how much hull or shield the ship can have leaves it
    the share that it had, so that swapping weapons never mends it.
  - The game checks what the cook cannot, as it starts: that the stats it
    reads are there, that a ship's sprite has its shape and its points, that
    no item is both a gun and a beam, and that no place starts with two
    items, or with one that it does not take. An error names the table or the
    sprite, and stops the game.
  - Under `dev`, the game makes its tables again when the cook writes one of
    them, or the sprites' atlas, anew while it runs. The ships and weapons
    that come next follow them. It refuses tables that change the stats, the
    id, the place or the kind of an item it has, or the id or the place of a
    skill. What an item or a skill does may change.
- **Consequences:**
  - Good:
    - A ship, a weapon, or what the ship starts with changes in a spreadsheet,
      and a mistake fails the cook with its line and column.
    - A tooltip lists where each of the ship's numbers comes from, and cannot
      disagree with the number.
    - A weapon's strength can have a price elsewhere, so a refit is a choice.
    - Any game reads its tables in a few lines.
  - Bad:
    - A new weapon needs a row in two tables, `guns` or `beams` and `items`,
      and one in `modifiers` for each change. A new kind of effect still needs
      Rust.
    - A level or a save cannot make a ship by a prefab's name. When battles
      are saved, the game will have to put its ships' sprites and outlines
      back after a load, as it will its turrets.
    - A struct for each table repeats its schema's fields. A column that has
      no field is only a warning in the log, and a field that has no column
      keeps its default, so a game needs a test that compares the two.
    - The skills change nothing in play yet, as the hull's numbers dropped to
      match them.
  - Follow-up: M18.9 saves battles, and has the pilot earn skills.
- **Alternatives considered:**
  - Modules in a fourth slot: more to choose from, but a new kind of item, a
    new place on the ship and on the screen, for what a weapon's row can say.
  - Skills earned by waves, or picked on the refit screen: rules and a screen
    that the campaign would replace.
  - A prefab that names a shape: levels and saves could name the ships, but
    reading it needs the atlas, and a prefab and a row would both describe
    each ship.
  - A table type in the engine, with ids and references resolved: less code in
    each game, but a larger API to settle on the strength of one game.
  - Letting the fleet use `nadir-codec`: no new type, but a game that uses the
    facade alone would still have no way to read its tables.
- **Revisit when:** a second game's tables repeat the fleet's lookups by id; a
  level has to place a ship; or a game's prefabs repeat their sprites' shapes.

## ADR-0139 — A game's speed scales the ticks of play, at most 32 a frame, while menus and frame time stay real; the development keys multiply it; an entity's time scale is saved

- **Status:** Accepted: the user chose the first four points of the decision
  on 2026-12-27; the rest is how M18.1 built them.
- **Date:** 2026-12-27
- **Context:**
  - Roadmap task M18.1 builds the first part of the study's time control
    (`docs/space-fleet-games.md`, G3, which ADR-0104 planned). Until then,
    only the development keys F5 to F7 and the console's `timescale` changed
    how fast the game runs (ADR-0064), and only in development builds.
  - The clock counts a frame for at most 250 ms, so a frame ran at most 15
    ticks. At 4 times real time, a game that draws 15 frames a second needs
    16.
  - The engine's menus run in ticks, so that a replay makes the same choices
    at the same ticks (ADR-0067). A speed of 0 that stopped every tick would
    leave a pause menu that nothing can close.
  - A tick of the fleet's battle took 43 to 73 µs on 2026-12-24, and one of
    5,000 colliding entities takes 2.4 ms (`bench/baseline.json`), both on an
    i7-11800H.
- **Decision** (the user chose the first four on 2026-12-27):
  - The development keys are a layer over the game's speed, `SimSpeed`. F5
    pauses and F7 scales on top of it, so a game at 2 with F7 at 2 runs at 4.
    F6 steps exactly one tick whatever the game's speed is, 0 included. The
    keys never change `SimSpeed`.
  - A frame runs at most 32 ticks, whatever the speed. The ticks over that
    never run.
  - `SimSpeed` scales the ticks of the `Boot` and `InGame` states alone.
    `MainMenu` and `Paused` tick in real time, and `Frame::dt` stays the
    frame's real length.
  - `TimeScale`, one entity's time, is reflected and saved: a save keeps it,
    a prefab can give it, the inspector edits it, and the world's hash covers
    it.
  - `FixedClock` in nadir-core takes the speed. A frame counts for at most
    250 ms of real time, as before, and the ticks get that times the speed.
    (F7's scale still comes before that limit, ADR-0064.) The cap drops
    whole ticks, so where the frame lies between two of them stays the same.
  - `SimLag` is the game's time that a frame left out: what the 250 ms cut
    off, at the game's speed, and the ticks over the cap. So it also tells a
    game at real time that its machine can't keep up.
  - A tick that sets the speed to 0 is its frame's last. The ticks that were
    still due are dropped, and are not lag, so a game that pauses itself stops
    at that tick at any speed.
  - A speed below 0, or one that is not a number, counts as 0. An infinite
    one runs the most ticks a frame may.
  - `nadir::movement` and `nadir::animate` apply `TimeScale`, and nothing
    else of the engine does. One below 0, or not finite, counts as 0. A child
    (`Parent`) doesn't take its parent's.
  - The speed is not saved, not in the world's hash and not in a replay,
    which holds what each tick read and so matches at any speed.
  - The schedule clears the events' tick buffers after a frame that had no
    tick too. No tick reads what was sent between ticks, and at 0 what the
    frames send would pile up there.
- **Consequences:**
  - Good:
    - A game gets speed buttons and a pause from one number, in every build.
    - A pause menu works at any speed, and a camera or a UI that moves by
      `Frame::dt` keeps its pace while the game is stopped or sped up.
    - The same frame lengths and speeds give the same ticks on every machine,
      as the cap counts ticks and not time.
  - Bad:
    - At 0, no tick runs in play. Whatever sets the speed again, or opens the
      pause menu, has to be a frame system. All that a tick does waits for
      the next one: player commands, the `SaveEvent` that tells how a save
      went, and the colliders of what is spawned.
    - The cap doesn't bound a frame's length: 32 ticks of 10 ms hold a frame
      for 320 ms.
    - The world's hash names each reflected type, so every world's hash
      changed, and one logged beside a recording before M18.1 no longer
      matches.
    - The rest of the engine runs on for a slowed entity: its timers, the
      expiry of its stats, its particles, its trail and its sound. Steering
      expects it to move at its whole velocity.
  - Follow-up: M18.2 adds fast-forward, and sound that pauses with the game.
    M18.9 puts speed buttons on the fleet's campaign map.
- **Alternatives considered:**
  - Development keys that write `SimSpeed`: one number in place of two, but a
    game that sets its speed each frame would undo a key at once, and the
    game's own buttons would show the developer's speed.
  - A cap of 16: half the worst frame, but a speed of 16 is then the most at
    60 frames a second, and 8 at 30.
  - A cap that each game sets in `Config`: more flexible, but a public setting
    that no game needs yet.
  - A budget of time in place of a cap on ticks: a frame would never run long,
    but the ticks a frame runs would depend on the machine. M18.2's
    fast-forward has one.
  - The speed in every state, as the task's text reads: one rule, but a game
    at 0 would have to set its speed back before it opens a menu, and at 4 a
    held key would repeat four times as fast there.
  - `Frame::dt` scaled too: a paused map could not be scrolled by it.
  - `TimeScale` in code only, as `Steering` is: no stored hash would change,
    but each game would have to put it back after a load, though the timer
    that ends the effect is saved.
- **Revisit when:** a game needs more than 32 times real time at 60 frames a
  second; M18.9's campaign map holds a frame over 33 ms at its fastest speed;
  or a slowed ship's steering visibly misjudges its way.

## ADR-0140 — While a game runs, threads write its log file and its stderr, so that no log call waits for a disk; a full queue leaves lines out and counts them, and a killed game can lose its last ones

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-28; the rest is how they were built.
- **Date:** 2026-12-28
- **Context:**
  - Since M1.4, each log call wrote its own line, to stderr and to
    `nadir.log`, while it held the lock of the process's one logger. So the
    thread that logged waited for the disk, and so did every other thread
    that logged meanwhile.
  - That takes about 1 µs on a quiet disk. While another program kept the
    same disk busy, one `info!` took up to 8.6 s, measured on 2026-12-28 on
    an i7-11800H laptop (Linux, ext4 on an NVMe SSD), with files of 400 MB
    being written and forced to the disk. A frame at 60 frames a second has
    16.7 ms.
  - nadir-core is published, and programs that use it without the facade
    expect a line to be in the file once its log call has returned. It has
    no `unsafe`, and no code for one system alone.
- **Decision** (the user chose the first three on 2026-12-28):
  - While `App::run` runs, a thread writes the log file. A log call copies
    its line into a queue and goes on. What is left is written as the run
    ends, when something panics, and once a crash dump is written.
  - At most 1 MiB of lines, about 10,000, wait for that thread. The lines
    after those are left out of the file, and one line in their place says
    how many are missing. The ring buffer, which the console, the crash
    reports and the studio read, still gets every line.
  - A second thread, with a queue of its own, writes stderr in the same
    way, except where stderr is a terminal: log calls write that
    themselves, as before.
  - nadir-core offers this as `log::Writer`, whose threads write while it
    lives and whose drop waits for them, and `log::flush`, which waits for
    them for a given time. Without a `Writer`, each log call writes its own
    line as before, so a program that starts none is not affected.
  - After a line that finds no room, no other gets in until the thread has
    taken all that wait. So all that are missing are missing at one place.
  - The wait as the run ends, and the one after a panic's report or a crash
    dump, last 30 s at most, over three times the longest write measured. A
    panic also waits first, for up to 5 s, so that stderr shows its message,
    which the hook set before the engine's prints, after the lines that led
    to it. So does `show_error_dialog`, whose message is a line on stderr
    too.
  - `log::flush` doesn't take the logger's lock, so that a panic hook can
    call it even where the panic came while its thread held that lock.
  - `log::open_file` and `log::close_file` wait for the lines logged before
    them, however long the disk takes, so that each line is in the file
    that was open when it was logged.
- **Consequences:**
  - Good:
    - No log call waits for a disk. With the disk kept busy for 18 s, the
      longest log call of a game with a window took 0.08 ms, and its
      longest frame 17 ms. The same game without this change, beside it,
      waited 7.0 s in one call and had three frames over 34 ms. Every line
      was in both files.
    - A log call got cheaper on a quiet disk too: 0.7 µs in the median, from
      1.2 µs.
    - A game whose stderr is a pipe that nobody reads no longer stops for
      good once the pipe is full.
  - Bad:
    - What the threads have not written when the process ends is lost. That
      happens to a game that is killed, and on Linux and macOS to one that
      crashes with no panic. It loses the last fraction of a millisecond, or
      on a busy disk all since the disk stopped taking lines. Until now, the
      file had each line once its log call returned.
    - The same goes for a game that ends itself with `std::process::exit`,
      unless it calls `nadir::log::flush` first.
    - The end of a run, and a panic, can take up to 30 s longer. In a run
      of 28 s on a busy disk, the end waited 2.1 s. A thread that logs while
      the end of a run waits, waits with it.
    - Where stderr is not a terminal, what a program prints there itself can
      come before lines logged earlier, unless it calls `log::flush` first.
    - Where stderr is not a terminal, a thread that panics while it holds
      stderr's lock spends both waits for nothing, as stderr's thread needs
      that lock. That is so when a `Display` that `eprintln!` calls panics.
      Its report comes after 5 s, and the game goes on, or ends, after 35 s.
    - A run has one or two more threads. Each keeps two buffers of the size
      that its largest burst of lines needed, under 2 MiB each.
- **Alternatives considered:**
  - A thread for every file that `log::open_file` opens: no program would
    ever wait, but one that uses nadir-core alone and never calls `flush`
    would lose its last lines, and so would what is logged after
    `App::run`.
  - A log call that waits for the thread for a short, bounded time: on a
    quiet disk nothing would be lost, but each call would take 78 µs in the
    median (measured), as the two threads have to wake each other.
  - Waiting for room when the queue is full: no line would be missing, but
    the game would freeze again after 1 MiB of lines.
  - A queue with no limit: no line would be missing, but a game that logs
    faster than its disk writes would fill the memory.
  - `std::sync::mpsc` with a `String` for each line: less code, but each
    log call would allocate, and the channel's limit would count lines, not
    bytes.
  - stderr as it was: one thread less, but a game that the studio, a CI job
    or a desktop starts, whose stderr is a file or a pipe, could still
    freeze.
  - Changing only the documents: a game that logs while something else
    writes to the disk would go on freezing.
- **Revisit when:** a crash cannot be explained because its log lacks the
  lines before it; a game's log says that records are missing, outside a
  test; or log calls show up in a frame's profile.

## ADR-0141 — While a game runs, a thread writes its saves and its settings file, so that no frame waits for a disk; `Saved` comes once the file is on the disk, the end of a run waits until all are written, and a killed game keeps the save before

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-28; the rest is how they were built.
- **Date:** 2026-12-28
- **Context:**
  - Since M9.7 (ADR-0078), the engine wrote a save's file on the main thread,
    between two ticks. `write_file` makes the file's bytes, writes them to a
    temporary file, has the system force that to the disk (`sync_all`), and
    renames it over the save before, which it keeps as a backup. Since M9.3
    (ADR-0077), the engine wrote `settings.jsonc` there too, after each frame
    that changed a setting. Both records say to look again once a write shows
    as a spike in a frame's time.
  - It does. On a quiet disk, the frame that saved 200 entities took 8.3 ms in
    the median, and one that saved 5,000 took 23 ms, where a frame at 60
    frames a second has 16.7 ms. While another program wrote files of 400 MB
    and forced each to the disk, four saves of 200 entities took 12.6 s in the
    median and 24.4 s at most, and the game stood still meanwhile. All of it
    was measured on 2026-12-28 on an i7-11800H laptop (Linux, ext4 on an NVMe
    SSD).
  - Forcing the file to the disk can't be left out: without it, a power cut
    soon after a save can leave an empty or damaged file in its place.
  - `write_file` ends by renaming the new file into place. ADR-0068, the
    record of M9.4's saves, left out flushing the folder after that, so a
    power cut just after a save could bring back the save before.
  - nadir-scene is published, and a program that calls its `write_file`
    expects the save to be on the disk once the call returns.
- **Decision** (the user chose the first three on 2026-12-28):
  - While `App::run` runs, a thread, `nadir-disk`, writes the saves. The
    engine still takes what it saves from the world between ticks, and then
    hands it over. `SaveEvent::Saved` comes in the first tick after the file
    is on the disk, and `SaveFailed` in the first after its write failed.
  - As a run ends, its window closes, and `App::run` returns once every save
    and the settings are written, however long that takes.
  - The same thread writes the settings file.
  - At most one write waits for each file: a later one takes the place of one
    that has not begun. So of the saves of a slot that wait for the disk, only
    the last is written, and the game hears of that one alone.
  - At most 16 slots may have a save that is not written yet, as each is kept
    in memory until it is. A save of one slot more fails, and its `SaveFailed`
    says why.
  - `Saved` comes once the thread has flushed the save's folder too, so that a
    power cut can't undo the rename. On Windows, `File::open` opens no folder,
    so there the rename reaches the disk when the system writes it, moments
    later.
  - The runs of a game take turns to write, because a player can start the game
    again while a closed run still writes. From its first write until none
    waits, the thread holds the lock of `saves.lock`, an empty file in the
    game's data folder. The system frees the lock when the process ends,
    however it ends. If the lock can't be had, a warning says so once, and the
    writes are made without turns.
  - A slot has its new save at once: `Saves::exists` says so, and
    `Saves::load` restores it from memory until it is written.
  - Without `App::run`, as in `App::update` and `App::offscreen`, a write is
    made before the frame ends, so that tests and recordings go the same each
    time. So it is in a run whose thread the system refuses, after a warning.
  - A write that panics counts as one that failed, and the thread goes on
    with the next.
  - The public API gains nothing, and nadir-scene's `write_file` is as it was.
- **Consequences:**
  - Good:
    - No frame waits for these writes. With the disk kept busy for 24 s, a
      game with a window that saved 200 entities every 3 s, and changed a
      volume in between, had no frame over 17 ms in its 16 s. The same game
      without this change, beside it, had one of 25 s, and stood still for
      35 s in all. After both runs, the disk had their last save and their
      last volume.
    - A save takes less of a frame on a quiet disk too, as the thread makes
      the file's bytes: 0.11 ms for 200 entities, from 8.3 ms, and 2.0 ms for
      5,000, from 23 ms.
    - A game started again while the last run still writes can't lose a save to
      that run. Two runs with a window were checked, the first with each of its
      flushes made 5 s longer. Without turns, the first moved the second's newer
      save aside, and lost its own. With them, the slot ended with the second's
      save, and with the first's as its backup.
  - Bad:
    - What is not written when the process ends is lost, where a save used to
      be on the disk before the next frame. That happens to a game that is
      killed, which is how the studio stops a demo; to one that crashes with
      no panic; and to one that ends itself with `std::process::exit`. Each
      keeps the save before: a game that was killed while it wrote its second
      save still had its first, whole.
    - The end of a run takes as long as the disk does: 22 s in the run above,
      with the window closed and nothing on the screen to say that the game
      still runs. The dialog that tells of a panic that ended the run comes
      after the wait.
    - A game started again meanwhile finds the save before until the new one is
      written, and may read the settings from before the last change. So a
      player who continues at once goes on from the older save.
    - A run that is stopped while it writes, or whose disk never answers, keeps
      the next run's saves waiting too.
    - The folder's flush made a save 2.7 ms longer in the median on a quiet
      disk, on the thread. On a busy one it waits as the file's does.
    - The time in a save's header is when its file was written, which can be
      seconds after the game saved.
    - A save's event can come seconds after the save, with the game paused, in
      its main menu or in another play. A game that heard of its saves only
      while it plays now has to hear of them in every state, as the sandbox
      does. That breaks what `SaveEvent` promised: the next tick.
    - Which tick the event comes in differs from one run to the next, so
      nothing that a replay must repeat may depend on it.
    - A load still reads its file on the main thread, and so waits for a busy
      disk. A development build still writes `debug_ui.jsonc` there.
    - On a quiet disk, dragging a volume's slider still writes the settings
      about once a frame, though now on the thread.
- **Alternatives considered:**
  - `Saved` in the next tick, always: the same tick in every run, but before
    the file is safe. A player who reads "Saved" and switches the machine off
    could still lose that save.
  - A wait of at most 30 s as a run ends, as for the log (ADR-0140): a write
    that takes longer would be lost, and the longest one measured took 24.4 s.
  - Moving only the saves: a settings menu could still freeze the game.
  - A thread for each write: no queue, but two writes of one file at the same
    time could leave the older one in place.
  - A temporary file of its own for each run, and no turns: two runs could no
    longer mix their files, but the older save could still replace the newer.
  - On Windows, a rename that returns once it is on the disk (`MoveFileExW`
    with `MOVEFILE_WRITE_THROUGH`): it takes a new OS binding, and so new
    `unsafe` code, to close a gap of moments.
  - A new run that opens its window only once the last one has written: it
    would find the newest save, but the player would wait for the disk with
    nothing on the screen.
  - The job pool, or the asset server's workers: the pool has no threads
    unless a game asks for them, and a write that waits for seconds would hold
    up the loops or the loads that share them.
  - Making the file's bytes on the main thread, and only writing them on the
    other: for 5,000 entities, making them takes longer than a quiet disk
    takes to write them.
- **Revisit when:** a load shows as a spike in a frame's time, or players
  report that a game started again at once loaded an old save (then the thread
  reads the file too, in its turn); taking what a save keeps from the world
  shows as a spike (then it is taken over several ticks); players report that a
  game they closed still runs; or a game needs more than 16 slots written at a
  time.

## ADR-0142 — While the world stands still, the effect and ambience buses keep their place in silence, and music and the interface play on; a fast-forward runs ticks of play within a budget of time each frame, with no input, and ends where the game stops

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-31; the rest is how M18.2 built them. ADR-0143 has a change of the
  game's own mode end a fast-forward too.
- **Date:** 2026-12-31
- **Context:**
  - Roadmap task M18.2 builds the second part of the study's time control
    (`docs/space-fleet-games.md`, G3, which ADR-0104 planned). ADR-0139, the
    record of a game's speed, left it two things: sound that stops with the
    game, and a way to run many ticks at once.
  - Three things stop the world: a `SimSpeed` of 0; the `Paused` state, whose
    menu ticks in real time; and F5 in development builds. Sound played on
    through all three.
  - The mixer knew only a bus's volume. A bus at 0 plays on, unheard: its
    loops move on, its one-off sounds end, and its music is decoded.
  - At any speed, a frame runs at most 32 ticks. At 60 frames a second, an
    hour of the game's time then takes 1 minute 53 seconds at best.
  - `App::run` takes the app, so nothing in a running game can call a method
    of it.
- **Decision** (the user chose the first three on 2026-12-31):
  - A pause holds the `Sfx` and `Ambience` buses by default, and `Music` and
    `Ui` play on. The game can change which.
  - The engine holds them whenever the world stands still, for any of the
    three reasons, and during a fast-forward. A one-off sound (one that does
    not loop) played on a held bus is skipped, so that none bursts out
    afterward.
  - A fast-forward ends where the game stops: at a `SimSpeed` of 0, or when
    the game leaves the state it began in. The game sees how many ticks ran,
    and can start another for the rest.
  - The resource `PausedBuses` says which buses the engine holds. It pauses
    and resumes them over 50 ms, at the start of a frame and before the
    systems of a transition, and holds them again after those systems if they
    stopped the world. Any other bus is the game's to pause.
  - The mixer holds a bus itself (`Audio::pause_bus` and `resume_bus`), apart
    from its volume. Once the fade has silenced it, what plays there is
    neither mixed nor decoded, and goes on from the same sample when the bus
    resumes. What is stopped there meanwhile ends at once, and a loop or a
    track that starts there waits.
  - A one-off sound for a paused bus is left out before it reaches the
    mixer's queue. So it takes no place there, and doesn't count as dropped.
  - A world that is left takes its held one-off sounds with it. They end once
    the game is in the main menu, a loading has replaced the level, or a save
    is restored. A loop ends with its entity, or when the game stops it, as
    ever, and before its bus resumes.
  - A game asks for a fast-forward through a resource, `FastForward`, and
    `App::fast_forward` does the same for a test or a tool.
  - Its ticks run in the state the game plays in when it begins, `InGame` or
    `Boot`: that is how the game chooses the state. In a menu, during a
    loading and at a speed of 0, it waits to begin.
  - A save that is loaded ends it too, so that the saved game goes on from
    where it was. That holds for one that waits, such as one that a level's
    start began before the save was restored over it.
  - Each of its frames runs ticks until the budget is spent, which is checked
    after each tick, and one at least. Then the frame stages run once, as
    ever. The clock isn't told the time meanwhile, so no ticks are owed at
    the end.
  - The actions its ticks read hold nothing that the player does. One that was
    held reads as let go. A replay that plays feeds them as it feeds any tick.
    What reaches a tick by another way still does: a player command that a
    frame system sends, and the live input that a system reads for itself,
    such as the pointer's place, which no tick that is to replay may go by.
  - `SimSpeed` and F7 don't change its pace. F5 holds it, and F6 runs one of
    its ticks.
  - How far it is belongs to no save, replay or hash, as it depends on the
    machine. A recording holds what each tick read, so it plays the same in
    real time.
- **Consequences:**
  - Good:
    - What a pause cuts off is heard to its end afterward, as a long
      explosion or a spoken line, and nothing is heard twice.
    - What waits on a held bus costs the audio thread almost nothing, as it is
      neither mixed nor decoded.
    - A loading screen keeps moving during a fast-forward, says how far it is,
      and can let the player skip the rest.
    - It is quick. The fleet's battle, given 12 ms of each frame, ran 43,800
      ticks a second, 730 times real time, while its window still drew 60
      frames a second (a release build on Linux, on an i7-11800H with Intel
      graphics, over 2.5 s). An hour of its time takes 5 s, not 1 minute 53
      seconds.
    - The world after a fast-forward has the same hash as after as many ticks
      played live with nothing pressed, whatever the budget, with no worker
      threads and with four.
  - Bad:
    - In a pause menu, the volume sliders of the held buses change nothing
      that can be heard, as the sandbox's Effects and Ambience sliders do.
    - A sound that a pause menu plays on `Sfx` is skipped. A menu has to play
      its sounds on `Ui`. So is the sound of an `AudioEmitter` that doesn't
      loop and starts while its bus is held, and the emitter doesn't start it
      again.
    - A loop that starts while its bus falls silent is heard for the rest of
      those 50 ms, such as the ambience of a level that a fast-forward begins
      in.
    - The engine resumes a bus of `PausedBuses` as the world goes on, even one
      that the game had paused itself.
    - It is only as quick as the game's ticks. A tick of 5,000 colliding
      entities takes about 2.4 ms on the same machine, so 12 ms of a frame hold
      5 or 6 of them: about 5 times real time, by that count.
    - The world is drawn as it rushes by. A game that wants it hidden has to
      draw over it.
    - A frame system finds the events of all its frame's ticks at once, which
      may be hundreds. What those ticks play once on a bus that isn't held,
      such as `Ui`, starts all at once too.
    - A budget of seconds holds the window still for as long. The next frame
      then counts as a late one: it runs up to 15 ticks, and `SimLag` has the
      rest.
    - A player who skips the rest is at a tick that depends on the machine, as
      at any moment of live play. Only a recording can bring that game back.
    - A recording doesn't hold that the player skipped the rest. If a tick
      started the fast-forward, it starts again as the recording plays, and
      runs to its last tick. The ticks and their hashes are the same, but the
      ones that were played live after the skip rush by.
  - Follow-up: M18.9's new campaign lives through its first days in a
    fast-forward, and is the first game to use one.
- **Alternatives considered:**
  - Turning a held bus down to a volume of 0: nothing new in the mixer, but
    sounds would run on unheard, and a bus's volume is the player's setting.
  - Leaving out one-off sounds in the mixer: the queue holds 1,024 commands,
    so a fast-forward's ticks would fill it, and what came after would be
    dropped.
  - Stopping all that is held when its world is left: an emitter whose entity
    lives on, as in a main menu that keeps the level behind it, would never
    start its loop again.
  - A fast-forward that waits while the game is stopped, then goes on (offered
    to the user): the game would leap ahead long after it was asked to.
  - One that runs at a speed of 0: the map could stand still all along, but a
    tick that stops the game couldn't end it.
  - Running all its ticks in one call: the window would stand still, with no
    loading screen, until the system says that the game doesn't respond. A
    budget with no end does this for a test.
  - A number of ticks a frame in place of a budget of time: the same frames on
    each machine, but too few ticks on a fast one, and frames that take too
    long on a slow one.
  - Letting the clock count the time meanwhile: it would owe the ticks of all
    that time at the end, and 32 of them, the most that a frame runs, would
    follow the last one at once.
- **Revisit when:** a game wants other buses held in a fast-forward than in a
  pause; a sound that was skipped in a pause is missed in play; M18.9's first
  days take longer than 10 s to load on the min-spec machine; or a game wants a
  fast-forward to go on through its menus.

## ADR-0143 — A game's own modes are a second state machine inside `InGame`: a pause stops a mode's ticks and not its drawing, a change of mode ends a fast-forward, each play starts in the first mode, and a save brings its own; what enter and exit systems ask for comes before the next tick

- **Status:** Accepted: the user chose the first three points of the decision
  on 2026-12-31, and the fourth on 2027-01-01; the rest is how M18.3 built
  them.
- **Date:** 2026-12-31
- **Context:**
  - Roadmap task M18.3 builds the first part of the study's modes
    (`docs/space-fleet-games.md`, G4, which ADR-0104 planned): a second state
    machine over the game's own enum, inside `InGame`, by `GameState`'s rules.
  - `GameState` is a fixed enum whose states mean something to the engine:
    whether ticks run, and whether the world is drawn (ADR-0067). A game with a
    campaign map and battles has two ways to play, which the engine can't tell
    apart. ADR-0067 was to be looked at again once a game needed a state of
    its own.
  - M18.2 left a question. A fast-forward ends where the game leaves the
    `GameState` it began in (ADR-0142), but a mode changes inside `InGame`.
  - Since ADR-0067, a state that an enter or exit system asked for waited for
    the end of the frame or of the next tick, whichever came first. So did a
    save or a load (ADR-0078). At some lengths of a frame a tick ran in
    between, and at others none did, so a replay could leave the game it was
    recorded from. M18.3 was first built with this gap closed for the modes
    alone, and its review found it open for the rest. A game with modes meets it
    readily: a battle that opens paused, for the player's orders, asks for a
    state as its mode is entered.
- **Decision** (the user chose the first three on 2026-12-31, and the fourth on
  2027-01-01):
  - A fast-forward ends where the game changes its mode, as it does where the
    game pauses. The game sees how many ticks ran, and can start another for
    the rest.
  - A pause stops the tick systems of the mode, and not its frame systems, so
    that what they draw stays behind a pause menu.
  - Each play starts in the mode given to `App::add_mode`: after the main
    menu, and in each level that is loaded. The game can ask for another mode
    along with the level, and a save that is loaded brings its own.
  - What the enter and exit systems of a state or a mode ask for, be it a state,
    a mode, a save or a load, comes before the next tick, whatever the frames.
  - A game has one enum of modes, made with `reflect_enum!`, which implements
    the trait `Mode`. In nadir-scene, the resource `Modes<M>` holds the mode
    and the change queued, and `ModeSystems<M>` the systems that run as a mode
    is entered or left.
  - A **play** is the time that the game spends in `InGame` and `Paused`, from
    when it comes there until it leaves for a menu or a loading. The game is in
    a mode only while a play is on, and a pause is a part of the play. While
    none is on, asking for a mode chooses the one that the next play starts in.
  - As a play starts, the enter systems of the state run, then a load that
    waited for its level is restored, then the enter systems of the mode run.
    As it ends, the mode's exit systems run first, then the state's.
  - A change of mode is queued, and made between ticks after the state's
    transition. In nadir-scene, a call makes one change, as
    `StateSystems::apply` does.
  - As a frame starts, after each tick, and after the frame stages, the facade
    makes all the changes that are due, one at a time. First comes the save or
    the load asked for, on the world as it is; or else the state's transition;
    or else the change of mode. Then it looks again, for what the systems of
    that change asked for, until nothing is left. It stops after 32 in a row,
    with a warning, as two modes that ask for each other would never end, and
    leaves the rest for the next of these places. A save or a load that was
    asked for between two frames, by a test or a tool that calls `App::update`
    itself, still waits for the next tick, or for the stages of a frame with
    none.
  - A play that a transition or a load begins enters its mode at once, before
    any other change. So a save that the enter systems of `InGame` ask for has
    what the systems of the mode spawn.
  - A mode asked for along with a level is that of the level's play, and of no
    other:
    - The change waits for the state's transition, and so does the start of a
      play that the game is already asked to leave. So a level and its mode stay
      together, even where the enter systems of a mode, or of a state, ask for
      both.
    - The mode is forgotten if the game leaves the level's loading, for another
      level or for its main menu. So is a change that is still queued as the
      game goes to its main menu or loads a save.
  - A save keeps the mode and the queued change, under the enum's name, as it
    keeps any resource that is registered as saved. So the file's format
    doesn't change. A save from before the game had modes loads into the first.
    One asked for in the same tick as a level is of the level that the game
    leaves, so it keeps neither the new level nor the mode asked for with it.
  - A load ends the play that it replaces. One of a save with a level ends it
    as the game leaves for that level; if the save then doesn't fit, the level's
    play starts in the first mode. One of a save with no level is restored where
    the game is, and ends the play only once the save is sure to fit, so one
    that doesn't leaves the player in the mode they were in. For this,
    nadir-scene's new `check_restore` makes every value of the save, drops them
    and changes nothing. Then the mode's exit systems run, in the world that
    they know, and then the save is restored as ever.
  - The enter systems of a play that goes on from a save are told so, by
    `ModeChange::restored`, so that they don't spawn what the save has.
  - Before the systems of a change run, the facade ends the fast-forward that
    runs and resumes the sound that it held, so that what they play is heard. A
    fast-forward that has not begun still waits, so that a tick can ask for a
    mode and for the fast-forward that runs in it.
  - An enum has at most 32 modes. A run condition is a plain function, which
    can't hold a mode, so there is one function for each place in the enum.
- **Consequences:**
  - Good:
    - The engine's states keep their meaning. The map and the battle are both
      `InGame` to the engine, so its systems, its loading and its pause work
      the same in each.
    - A replay meets each state, each mode and the world of each save at the
      same tick. A campaign of 1,200 ticks, whose enter systems ask for modes,
      pauses, saves and loads, with a level and four loads in it, came out the
      same in 12 replays, in its states, its modes and its world's hash at each
      tick. Nine of them were three pacings of frames, each under the serial
      schedule and under the parallel one with one worker and with four. The
      other three were fast-forwards on three budgets.
    - Each tick of a play runs in one of the game's modes. Where an enter system
      of `InGame` leaves it at once, as a new game that goes on to its level
      does, no play starts and no tick runs there.
    - A game saved in the tick that asks for a battle goes on into that battle
      once it is loaded.
  - Bad:
    - A change that a frame system asks for is made at the end of the frame, at
      a tick that depends on the frames, as a state's is. A game that must
      replay asks from its tick systems.
    - Games on Nadir 0.5 see a difference in their states. One that its own
      enter system leaves used to get a tick, or the stages of a frame, whichever
      came first, and now gets neither. A game that did some of its work there
      has to leave the state from a tick system instead. The sandbox's first tick
      now runs in its main menu, not in `Boot`.
    - Systems that ask for each other in a circle make 32 changes at each of the
      three places, with a warning each time, and a replay of them may leave the
      game it was recorded from.
    - A save that an exit system asks for as the game leaves for a level fails,
      as the level is loading once the change is made. The tick that asks for
      the level has to ask for the save.
    - A save with no level that is loaded in the middle of a play has its values
      made twice. On an i7-11800H laptop, in release mode, that took about 1.5 ms
      more for 1,000 entities, and about 40 ms more for 20,000.
    - A game starts in `Boot` unless it says otherwise, where no play is on. One
      that uses no states has to start in `InGame`, or its modes never begin.
    - The exit systems of a state that ends a play find the next play's mode in
      `Modes`, not the one that was left.
    - A system for two modes is added twice, as one for two states is.
    - The console's `schedule` doesn't list the enter and exit systems of the
      modes, as it doesn't the states'. The main loop logs them, at debug
      level.
    - Renaming the enum, or a mode that a save is in, breaks that save, as
      renaming any saved type does.
    - What belongs to a mode, such as the ships of a battle, is the game's to
      spawn and despawn as the mode is entered and left.
  - Follow-up: M18.4 lets the entities of one mode sleep while another runs,
    and M18.9 gives the fleet game a campaign map beside its battles.
- **Alternatives considered:**
  - Letting a fast-forward run on into the next mode (offered to the user): the
    ticks that are left would rush through the battle.
  - A pause that stops a mode's frame systems too (offered to the user): a
    battle's display would vanish behind the pause menu.
  - Starting each play in the mode that the last one ended in (offered to the
    user): a new game could start in the last game's battle.
  - Letting a game add states to `GameState`: for each, the engine would have to
    ask whether ticks run, whether the world is drawn and whether it holds
    still.
  - Several enums of modes at once: the order in which they change would need
    rules of its own, and neither game of the study needs two.
  - Run conditions that can hold a value, for any number of modes: a break of
    nadir-ecs's `RunCondition`, for games with more than 32 ways to play.
  - One change a call in the facade too: a tick would run between two chained
    changes at some lengths of a frame and not at others, so a replay would
    leave the game it was recorded from.
  - Changes of mode alone before the next tick, as this was first built: a game
    that is to replay would have to ask for its states, saves and loads from
    tick systems only, and nothing would tell it when it does not.
  - What these systems ask for always made after the next tick, and never at the
    end of a frame: a replay would meet it at the same tick too. But that tick
    would run in a state that the game has asked to leave, as a battle that is to
    open paused, and no tick runs while a level loads.
  - Keeping a mode that the game asked for until a play starts in it: a battle
    whose loading the player leaves for the main menu would come up in their
    next game.
  - Ending the play before the save is read: simpler, but a save that doesn't
    fit would cost the player their battle.
  - Loading a save in two steps, the first of which spawns its entities and makes
    their values, with the exit systems run in between: the values would be made
    once. But an exit system that despawns what it doesn't know, as the wrecks of
    a battle, would take the save's entities with them.
- **Revisit when:** a game needs more than 32 modes, or two enums of them at
  once; a game reaches the limit of 32 changes in a row without a circle; or a
  game wants a fast-forward to go on through a change of mode.

## ADR-0144 — Part of the world can sleep: each entity is in one of 65,536 groups, which the engine's systems skip while the group is stopped or hidden; one tile grid is in use at a time, timers of a stopped group stand still, and a level can load into a group beside the main one

- **Status:** Accepted: the user chose the first four points of the decision on
  2027-01-01; the rest is how M18.4 builds them.
- **Date:** 2027-01-01
- **Context:**
  - Roadmap task M18.4 builds the second part of the study's modes
    (`docs/space-fleet-games.md`, G4, which ADR-0104 planned). A game that goes
    from its campaign map into a battle must find the map as it left it: nothing
    on it has moved, nothing of it is on the battle's screen, and no battle ship
    has met a fleet of the map. M18.3 gave such a game its modes (ADR-0143), but
    a change of mode moves no entity and hides none.
  - The engine's systems work on every entity of the world. And a world has one
    of each of these: a level, which the next level's load removes; a collision
    world, with one tile grid; a clear color; and a scope that holds the level's
    assets, `Scope::Level`, which is unloaded whole.
  - The task had three questions to decide first, and a fourth came up as it was
    planned: what becomes of the timers that wait while part of the world
    sleeps.
- **Decision** (the user chose the first four on 2027-01-01):
  - Groups in one world, and no second world. Each entity has a group, and every
    system of the engine skips the entities of a group that is stopped or
    hidden. Saves, sound, input and assets work as they did. A game's own
    systems have to skip them too, for which there is a helper.
  - A group's number is a `u16`, so there are 65,536. The engine keeps short
    lists of the groups that don't run or aren't drawn. While both are empty, no
    system looks up an entity's group but `nadir::particles`, as the particles
    keep their emitter's.
  - One tile grid is in use at a time. Each group's level keeps its own grid and
    its own tile layers, and the layers show while the group does. Collisions
    use the grid of the lowest-numbered running group that has one. Two levels
    that run at once can't both have walls, and the log warns when that
    happens.
  - Timers stand still with the group. One that names an entity of a stopped
    group has as long left when the group wakes, and so does a stat modifier of
    such an entity that expires. A timer that names no entity runs on. While a
    group is stopped, the engine looks through the waiting timers each tick, and
    puts off those of its entities by a tick, in step with the ends of their
    modifiers.
  - An entity's group is its own `Group`. Without one, it is that of its nearest
    parent that has one, and else the main group, 0. So a ship's turrets sleep,
    hide and go with the ship. Whatever its group, a child is where its parent
    puts it.
  - The resource `Groups` says of each group whether it runs and whether it is
    drawn. The two are apart: a battle can stand still on the screen, and a
    galaxy can go on behind a station's interior. To sleep is to do neither.
  - A stopped group's entities don't move, steer or animate. The collision world
    is without them: it follows what `Groups` says at the start of each tick,
    before the movement and before the triggers. Their searches for a path wait,
    but for one that already runs in the background, and the last path found
    stays. A trigger pair of theirs waits too: the game hears of no exit as one
    of the two falls asleep, and of no second entry if they still overlap once
    both run.
  - A hidden group's sprites, trails, particles and tile layers are left out of
    the frame. A sound emitter is heard only while its group runs and is drawn.
    A listener and a music area count only while their group is drawn. The clear
    color is the background of the lowest-numbered group that is drawn and has a
    level, and the game's own if there is none.
  - What belongs to no entity belongs to no group, and goes on: the zones of
    `Dangers`, a sound that a system plays at a place, and the particles of
    `Particles::burst`. `Particles::burst_in` puts a burst in a group.
  - `load_level_into` loads a level into a group, in place of that group's last
    one, and leaves the others alone. The level that `load_level` loads is the
    main group's. Each entity that a level spawns gets the level's group, unless
    its prefab or the level gives it another. One level can't be in two groups
    at once, as its entities' save ids would repeat.
  - `unload_group` removes a group's level, every entity in the group, its
    particles and its assets. What a level spawned goes with the level, even if
    the game has moved it to another group since.
  - A system, which has no whole world to change, asks `Groups` for either. It is
    made between ticks, in the order asked, before a save or a load that is
    asked for, and before a change of state or of mode. So a battle's enter
    system can ask for its arena and for an autosave, which then has the arena
    in it. And the exit system can ask for the battle to be unloaded, as a save
    that was asked for along with the change of mode is made before that system
    runs. A level that can't be loaded ends the main loop with the error, as one
    of the state `Loading` does.
  - A group's level loads its assets in a scope of its own, `Scope::Group(n)`, a
    new variant of nadir-assets' public enum. So unloading one group's level
    frees what only it used. The enum is `#[non_exhaustive]` from now on.
  - A save keeps each entity's group, what `Groups` says, and the name of each
    group's level. A load puts the save's levels in place of the world's, the
    main one first, before it restores the entities over them. A save from
    before the game had groups has them all run and drawn.
  - A save whose list of levels doesn't fit is refused before anything changes:
    one with a level for the main group in it, with two for one group, or with a
    name that isn't a level's. So is a save with no main level, one of whose
    levels is the main group's now. If one of its levels is missing, or an
    entity's values don't fit, once its main level is there, the game goes on in
    that level as a new game has it, with every group run and drawn.
  - A load forgets what systems had asked of `Groups`, which was for the game
    that it replaces, and what its loading screen asks for once the save's levels
    are there. The enter systems of a mode that a save brings back must
    not ask for their arena again: the save has it. `ModeChange::restored` tells
    them.
  - The state `Loading` replaces the main group's level alone. The levels of the
    other groups, and what `Groups` says, are the game's to put right as a play
    ends, as the exit systems of a battle's mode do.
  - Two crates below the facade gain a method each: nadir-stats'
    `StatBlock::postpone` puts off the ends of a block's modifiers, and
    nadir-collision's `PathQueue::update_where` passes over the requests that
    aren't ready. `Collisions::set_grid` sets the main group's grid, and the new
    `Collisions::set_group_grid` any group's.
- **Consequences:**
  - Good:
    - A game with no sleeping group behaves as it did, and pays for the check of
      an empty list for each entity that a system works on. Counted on an Intel
      i7-11800H under Linux, that is 1.2% more instructions in a tick of 5,000
      colliding entities, and 3.1% more in a frame of 10,000 sprites.
    - A save made in a battle has the sleeping map in it, and loads into the
      battle, with no file of its own for either.
    - A replay goes the same way through a battle in a group. A campaign that
      autosaves as its battle begins, loses it, loads it again, wins it and wakes
      its map came out the same, in its world's hash at each tick, at three
      pacings of its frames, each under the serial schedule and under the
      parallel one with one worker and with four.
  - Bad:
    - A game's own system that doesn't ask for its entities' groups goes on
      working on sleepers. Nothing tells it.
    - While a group sleeps, each system looks up each entity's group and, for one
      without a group, its parent. In the same count, 5,000 entities asleep beside
      the 5,000 that collide added 6.1% to the tick.
    - A match on `Scope` outside nadir-assets has to have a catch-all arm.
    - `Group` is one more reflected type, which a world's hash covers, so the
      hash of every world differs from Nadir 0.5's. One logged beside an older
      recording no longer matches it. The recordings themselves play as they
      did, and the files' formats don't change.
    - A save's assets load in one scope: the main level's, or the one that stays
      if the save has no main level. So what only a battle's restored entities
      use stays loaded when the battle goes.
    - As before, a load leaves the entities without a `SaveId` in the world,
      whichever group they are in, and no save keeps which triggers overlap. So
      a pair that overlapped on a map that slept is entered again once the map
      of the loaded game wakes.
  - Follow-up: M18.9 gives the fleet game a campaign map that sleeps while its
    battles run.
- **Alternatives considered:**
  - A second `World` for the battle (offered to the user): the app, the saves,
    the sound, the assets and the replays would each have to handle two worlds,
    which is much more work, across more crates.
  - 64 groups, one bit each (offered to the user): a little cheaper to check, but
    a game that gives each room or star system a group of its own would run out.
  - Collisions with every running group's grid (offered to the user): slower
    moves and casts, a break of nadir-collision's public API, and levels would
    need a place in the world, as each starts at (0, 0).
  - A grid for the main level alone (offered to the user): a battle's arena made
    in LDtk would have no walls.
  - Timers that run on (offered to the user): a boost would run out, and a
    fleet's arrival timer go off, while the map stands frozen.
  - Making what systems ask of `Groups` after a save that is asked for with it,
    as this was first planned: the autosave that a battle's enter system asks for
    would have no arena in it.
  - Leaving a level's entity that the game has moved to another group in the
    world as the level goes: a ship captured in a battle would stay on the map.
    But its sprite could go with the battle's assets, and its save id is one that
    the level has again each time it loads.
- **Revisit when:** a game needs walls in two groups that run at once, or a
  profile shows the lookups of groups, or the look through the timers, taking
  more than 5% of a tick.
