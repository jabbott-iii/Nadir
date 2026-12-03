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

//! OpenGL contexts through EGL: the window's, on X11, and offscreen ones, on
//! Mesa's surfaceless platform.
//!
//! - **One context a thread.** A thread has at most one context of ours,
//!   which holds the thread's [`Claim`]. Under libglvnd the GL functions
//!   are stubs that call into whichever context is current on the thread,
//!   so with two contexts on one thread, one would draw with the other's
//!   objects.
//! - **The API is set per thread.** `eglBindAPI` applies to the calling
//!   thread only, and a new thread starts with OpenGL ES, so it is called
//!   before every `eglCreateContext`.
//! - **Displays.** EGL gives the same display for the same native display,
//!   to the whole process, and does not count initializations: one
//!   `eglTerminate` ends it for everyone. The surfaceless display is
//!   therefore initialized by every headless context and never terminated,
//!   so it lives until the process exits. The X11 display belongs to one
//!   window, and is terminated before its X connection closes: a new
//!   connection can get the same address, and EGL would hand back the old
//!   display for it.
//! - **Teardown.** A context is released before it is destroyed, also on
//!   the way out: a thread that ends with its context current leaks it.
//! - **Handles.** EGL's handles live in the types of the `owned` module,
//!   which alone makes them: a display that is initialized, and a config,
//!   surface or context of it. Its functions check that each handle is of
//!   their display, so none assumes what a raw handle is.

use core::cell::OnceCell;
use core::ffi::{CStr, c_char, c_void};
use core::ptr::{self, NonNull};

use nadir_core::log::{debug, info, warn};
use nadir_sys::dynlib::Library as _;
use nadir_sys::gl::{
    GL_CONTEXT_CORE_PROFILE_BIT, GL_CONTEXT_PROFILE_MASK, GL_MAJOR_VERSION, GL_MINOR_VERSION,
    GL_RENDERER, GL_VERSION, GLenum, GLint, PFNGLGETINTEGERVPROC, PFNGLGETSTRINGPROC,
};
use nadir_sys::linux::egl::{
    EGL_BAD_ALLOC, EGL_BAD_ATTRIBUTE, EGL_BAD_CONFIG, EGL_BAD_DISPLAY, EGL_BAD_MATCH,
    EGL_BAD_NATIVE_WINDOW, EGL_BAD_PARAMETER, EGL_BAD_SURFACE, EGL_BLUE_SIZE, EGL_CONTEXT_LOST,
    EGL_CONTEXT_MAJOR_VERSION, EGL_CONTEXT_MINOR_VERSION, EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
    EGL_CONTEXT_OPENGL_PROFILE_MASK, EGL_DEFAULT_DISPLAY, EGL_EXTENSIONS, EGL_FALSE,
    EGL_GL_COLORSPACE, EGL_GL_COLORSPACE_SRGB, EGL_GREEN_SIZE, EGL_HEIGHT, EGL_MAX_SWAP_INTERVAL,
    EGL_MIN_SWAP_INTERVAL, EGL_NATIVE_VISUAL_ID, EGL_NO_CONTEXT, EGL_NO_DISPLAY, EGL_NO_SURFACE,
    EGL_NONE, EGL_NOT_INITIALIZED, EGL_OPENGL_API, EGL_OPENGL_BIT, EGL_PBUFFER_BIT,
    EGL_PLATFORM_SURFACELESS_MESA, EGL_PLATFORM_X11_KHR, EGL_RED_SIZE, EGL_RENDERABLE_TYPE,
    EGL_SUCCESS, EGL_SURFACE_TYPE, EGL_VERSION, EGL_WIDTH, EGL_WINDOW_BIT, EGLConfig, EGLContext,
    EGLDisplay, EGLNativeWindowType, EGLSurface, EGLint, Egl, PFNEGLGETPLATFORMDISPLAYPROC,
};
use nadir_sys::linux::x11::{Display, VisualID, Window};

use self::owned::{Config, Context, EglDisplay, Surface};
use super::library::{Library, System};
use crate::PlatformError;
use crate::gpu::{Claim, GlContextId};

/// The OpenGL version we ask for, with the core profile.
const GL_REQUIRED: (GLint, GLint) = (3, 3);

// ---------------------------------------------------------------------------
// The library
// ---------------------------------------------------------------------------

/// EGL as loaded, and what the library says of itself.
///
/// The `SAFETY` comments below rely on `egl` having been loaded from libEGL,
/// which is never unloaded.
struct Client {
    egl: Egl,
    /// `eglGetPlatformDisplay`, if the library is EGL 1.5 or later.
    get_platform_display: Option<PFNEGLGETPLATFORMDISPLAYPROC>,
    /// The client extensions, separated by spaces. Empty if the library
    /// cannot say.
    extensions: String,
    /// Whether `eglGetProcAddress` gives the core GL functions too, and not
    /// only those of extensions.
    all_proc_addresses: bool,
}

impl Client {
    /// Loads EGL.
    fn load() -> Result<Self, PlatformError> {
        let library =
            Library::system(System::Egl).map_err(|reason| PlatformError::LibraryNotFound {
                library: System::Egl.name(),
                reason,
            })?;
        // SAFETY: the library is libEGL, which defines these functions as its
        // headers declare them, and a `Library` is never unloaded.
        let egl =
            unsafe { Egl::load(&library) }.map_err(|missing| PlatformError::MissingSymbols {
                library: System::Egl.name(),
                symbols: missing.names,
            })?;
        // An EGL older than 1.5 answers both with null.
        let version = query_client(&egl, EGL_VERSION)
            .as_deref()
            .and_then(parse_version);
        let extensions = query_client(&egl, EGL_EXTENSIONS).unwrap_or_default();
        let is_1_5 = version.is_some_and(|version| version >= (1, 5));
        let get_platform_display = if is_1_5 {
            // SAFETY: the name is a C string.
            let found = unsafe { (egl.eglGetProcAddress)(c"eglGetPlatformDisplay".as_ptr()) };
            found.map(|function| {
                // SAFETY: the library is EGL 1.5, so this is its
                // `eglGetPlatformDisplay`, whose type this is. The pointer is
                // only converted here.
                unsafe {
                    core::mem::transmute::<unsafe extern "C" fn(), PFNEGLGETPLATFORMDISPLAYPROC>(
                        function,
                    )
                }
            })
        } else {
            None
        };
        let all_proc_addresses =
            is_1_5 || has_extension(&extensions, "EGL_KHR_client_get_all_proc_addresses");
        Ok(Self {
            egl,
            get_platform_display,
            extensions,
            all_proc_addresses,
        })
    }

    /// The error of the last EGL call on this thread, as the error of
    /// `call`. Call it right after the call that failed: every EGL call sets
    /// the error anew.
    fn failure(&self, call: &'static str) -> PlatformError {
        let code = (self.egl.eglGetError)();
        PlatformError::GpuCallFailed {
            call,
            error: error_text(code),
        }
    }
}

// ---------------------------------------------------------------------------
// Displays, and what they make
// ---------------------------------------------------------------------------

/// EGL's handles, each kept in a type that only this module makes: an
/// initialized display, and a config, surface or context of that display.
///
/// The handles are private, so a handle that a function here is given is
/// one it can use: each config, surface and context keeps its display's
/// handle, and each function checks it. A surface and a context are
/// destroyed by functions that take them, so that nothing uses them after;
/// one that is dropped instead leaks.
mod owned {
    use super::*;

    /// The error for a handle of another display, which the code outside
    /// this module never passes: refused rather than given to EGL.
    fn another_display(call: &'static str) -> PlatformError {
        PlatformError::GpuCallFailed {
            call,
            error: "a handle of another EGL display".to_string(),
        }
    }

    /// An initialized EGL display, with EGL as loaded. Only
    /// [`EglDisplay::surfaceless`] and [`EglDisplay::x11`] make one.
    pub(super) struct EglDisplay {
        client: Client,
        handle: EGLDisplay,
        version: (EGLint, EGLint),
        /// Separated by spaces.
        extensions: String,
        /// Whether dropping it terminates it: an X11 display, which is
        /// terminated before its X connection closes. The surfaceless one is
        /// never terminated (see the module documentation).
        terminate: bool,
    }

    /// A config of a display, from [`EglDisplay::choose_config`].
    #[derive(Clone, Copy)]
    pub(super) struct Config {
        display: EGLDisplay,
        handle: EGLConfig,
    }

    /// A surface of a display. [`EglDisplay::destroy_surface`] destroys it;
    /// dropped, it leaks.
    pub(super) struct Surface {
        display: EGLDisplay,
        handle: EGLSurface,
    }

    /// A context of a display. [`EglDisplay::destroy_context`] destroys it;
    /// dropped, it leaks.
    pub(super) struct Context {
        display: EGLDisplay,
        handle: EGLContext,
    }

    impl EglDisplay {
        /// Initializes the display of Mesa's surfaceless platform, which needs
        /// no display server, or finds it initialized.
        pub(super) fn surfaceless(client: Client) -> Result<Self, PlatformError> {
            let get_platform_display = client
                .get_platform_display
                .filter(|_| has_extension(&client.extensions, "EGL_MESA_platform_surfaceless"));
            let Some(get_platform_display) = get_platform_display else {
                return Err(PlatformError::GpuCallFailed {
                    call: "eglGetPlatformDisplay",
                    error: "the EGL library has no surfaceless platform \
                            (EGL_MESA_platform_surfaceless)"
                        .to_string(),
                });
            };
            // SAFETY: the surfaceless platform takes `EGL_DEFAULT_DISPLAY` as
            // its native display, and the attribute list may be null.
            let handle = unsafe {
                get_platform_display(
                    EGL_PLATFORM_SURFACELESS_MESA,
                    EGL_DEFAULT_DISPLAY,
                    ptr::null(),
                )
            };
            if handle == EGL_NO_DISPLAY {
                return Err(client.failure("eglGetPlatformDisplay"));
            }
            // SAFETY: `eglGetPlatformDisplay` gave the handle, and the
            // display has no native display to keep open.
            unsafe { Self::initialize(client, handle, false) }
        }

        /// Initializes the EGL display of an X server, which dropping it
        /// terminates.
        ///
        /// # Safety
        ///
        /// `native` is open, and stays open until this value is dropped.
        pub(super) unsafe fn x11(
            client: Client,
            native: NonNull<Display>,
        ) -> Result<Self, PlatformError> {
            let (handle, call) = match client.get_platform_display {
                Some(get_platform_display) => {
                    let platforms = ["EGL_KHR_platform_x11", "EGL_EXT_platform_x11"];
                    if !platforms
                        .iter()
                        .any(|platform| has_extension(&client.extensions, platform))
                    {
                        return Err(PlatformError::GpuCallFailed {
                            call: "eglGetPlatformDisplay",
                            error: "the EGL library has no X11 platform".to_string(),
                        });
                    }
                    // SAFETY: the native display of the X11 platform is an
                    // Xlib `Display *`, which the caller keeps open, and the
                    // attribute list may be null.
                    let handle = unsafe {
                        get_platform_display(
                            EGL_PLATFORM_X11_KHR,
                            native.as_ptr().cast(),
                            ptr::null(),
                        )
                    };
                    (handle, "eglGetPlatformDisplay")
                }
                None => {
                    // An EGL older than 1.5 has only this, which guesses the
                    // platform from the display.
                    // SAFETY: the native display is an open Xlib `Display *`,
                    // which the caller keeps open.
                    let handle = unsafe { (client.egl.eglGetDisplay)(native.as_ptr().cast()) };
                    (handle, "eglGetDisplay")
                }
            };
            if handle == EGL_NO_DISPLAY {
                return Err(match client.failure(call) {
                    // No driver took the display, and none said why.
                    PlatformError::GpuCallFailed { call, error }
                        if error == error_text(EGL_SUCCESS) =>
                    {
                        PlatformError::GpuCallFailed {
                            call,
                            error: "no EGL driver can draw on this X display".to_string(),
                        }
                    }
                    other => other,
                });
            }
            // SAFETY: `eglGetPlatformDisplay` or `eglGetDisplay` gave the
            // handle, and the caller keeps the X display open until the value
            // is dropped.
            unsafe { Self::initialize(client, handle, true) }
        }

        /// Initializes `handle`, or finds it initialized, and reads its
        /// version and extensions.
        ///
        /// # Safety
        ///
        /// `eglGetPlatformDisplay` or `eglGetDisplay` gave `handle`. With
        /// `terminate`, its native display stays open until the value is
        /// dropped.
        unsafe fn initialize(
            client: Client,
            handle: EGLDisplay,
            terminate: bool,
        ) -> Result<Self, PlatformError> {
            let (mut major, mut minor) = (0, 0);
            // SAFETY: the display came from `eglGetPlatformDisplay` or
            // `eglGetDisplay` (the caller), and the version goes to two live
            // `EGLint`s.
            let initialized =
                unsafe { (client.egl.eglInitialize)(handle, &raw mut major, &raw mut minor) };
            if initialized == EGL_FALSE {
                return Err(client.failure("eglInitialize"));
            }
            // SAFETY: the display is initialized.
            let extensions = unsafe { (client.egl.eglQueryString)(handle, EGL_EXTENSIONS) };
            let extensions = if extensions.is_null() {
                String::new()
            } else {
                // SAFETY: EGL returned a NUL-terminated string, which lives
                // until the display is terminated. It is copied here.
                let extensions = unsafe { CStr::from_ptr(extensions) };
                extensions.to_string_lossy().into_owned()
            };
            Ok(Self {
                client,
                handle,
                version: (major, minor),
                extensions,
                terminate,
            })
        }

        /// EGL, as loaded.
        pub(super) fn client(&self) -> &Client {
            &self.client
        }

        /// The version of EGL that the display has.
        pub(super) fn version(&self) -> (EGLint, EGLint) {
            self.version
        }

        /// Whether `name` is one of the display's extensions.
        pub(super) fn has_extension(&self, name: &str) -> bool {
            has_extension(&self.extensions, name)
        }

        /// Returns the first config, in EGL's order, that draws OpenGL to
        /// surfaces of `surface_type`, has exactly 8 bits each of red, green
        /// and blue, and that `accept` takes.
        pub(super) fn choose_config(
            &self,
            surface_type: EGLint,
            accept: impl Fn(&ConfigRecord) -> bool,
        ) -> Result<(Config, ConfigRecord), PlatformError> {
            // EGL_ALPHA_SIZE stays out: asking for alpha would make EGL put
            // configs with alpha first, whose windows a compositor blends
            // with what is behind them.
            let attributes = [
                EGL_SURFACE_TYPE,
                surface_type,
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_NONE,
            ];
            let mut count = 0;
            // SAFETY: the display is initialized, the list ends with
            // `EGL_NONE`, and with no array EGL only writes the count, to a
            // live `EGLint`.
            let chosen = unsafe {
                (self.client.egl.eglChooseConfig)(
                    self.handle,
                    attributes.as_ptr(),
                    ptr::null_mut(),
                    0,
                    &raw mut count,
                )
            };
            if chosen == EGL_FALSE {
                return Err(self.client.failure("eglChooseConfig"));
            }
            let mut handles: Vec<EGLConfig> =
                vec![ptr::null_mut(); usize::try_from(count).unwrap_or(0)];
            // The length came from an `EGLint`.
            let room = EGLint::try_from(handles.len()).unwrap_or(0);
            // SAFETY: as above, and the array has room for `room` configs.
            let chosen = unsafe {
                (self.client.egl.eglChooseConfig)(
                    self.handle,
                    attributes.as_ptr(),
                    handles.as_mut_ptr(),
                    room,
                    &raw mut count,
                )
            };
            if chosen == EGL_FALSE {
                return Err(self.client.failure("eglChooseConfig"));
            }
            handles.truncate(usize::try_from(count).unwrap_or(0));
            // Each is a config of this display, which just gave it.
            let configs: Vec<Config> = handles
                .into_iter()
                .map(|handle| Config {
                    display: self.handle,
                    handle,
                })
                .collect();
            let mut records = Vec::with_capacity(configs.len());
            for config in &configs {
                records.push(ConfigRecord {
                    red: self.attribute(config, EGL_RED_SIZE)?,
                    green: self.attribute(config, EGL_GREEN_SIZE)?,
                    blue: self.attribute(config, EGL_BLUE_SIZE)?,
                    visual: self.attribute(config, EGL_NATIVE_VISUAL_ID)?,
                });
            }
            let index = pick(&records, accept).ok_or(PlatformError::NoGlConfig)?;
            Ok((configs[index], records[index]))
        }

        /// Reads an attribute of a config.
        pub(super) fn attribute(
            &self,
            config: &Config,
            attribute: EGLint,
        ) -> Result<EGLint, PlatformError> {
            if config.display != self.handle {
                return Err(another_display("eglGetConfigAttrib"));
            }
            let mut value = 0;
            // SAFETY: the display is initialized, the config is its own
            // (checked above), and the value goes to a live `EGLint`.
            let read = unsafe {
                (self.client.egl.eglGetConfigAttrib)(
                    self.handle,
                    config.handle,
                    attribute,
                    &raw mut value,
                )
            };
            if read == EGL_FALSE {
                return Err(self.client.failure("eglGetConfigAttrib"));
            }
            Ok(value)
        }

        /// Makes an OpenGL 3.3 core context of a config.
        pub(super) fn create_context(&self, config: &Config) -> Result<Context, PlatformError> {
            if config.display != self.handle {
                return Err(another_display("eglCreateContext"));
            }
            // Before EGL 1.5, only `EGL_KHR_create_context` can ask for a
            // version of desktop OpenGL.
            if self.version < (1, 5) && !self.has_extension("EGL_KHR_create_context") {
                return Err(PlatformError::GlTooOld { found: None });
            }
            let bound = (self.client.egl.eglBindAPI)(EGL_OPENGL_API);
            if bound == EGL_FALSE {
                // The display has no desktop OpenGL.
                return Err(PlatformError::GlTooOld { found: None });
            }
            let attributes = [
                EGL_CONTEXT_MAJOR_VERSION,
                GL_REQUIRED.0,
                EGL_CONTEXT_MINOR_VERSION,
                GL_REQUIRED.1,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ];
            // SAFETY: the display is initialized, the config is its own
            // (checked above), there is no context to share objects with,
            // and the list ends with `EGL_NONE`.
            let handle = unsafe {
                (self.client.egl.eglCreateContext)(
                    self.handle,
                    config.handle,
                    EGL_NO_CONTEXT,
                    attributes.as_ptr(),
                )
            };
            if handle == EGL_NO_CONTEXT {
                let code = (self.client.egl.eglGetError)();
                return Err(match code {
                    // The driver has no such version or profile.
                    EGL_BAD_MATCH | EGL_BAD_ATTRIBUTE => PlatformError::GlTooOld { found: None },
                    _ => PlatformError::GpuCallFailed {
                        call: "eglCreateContext",
                        error: error_text(code),
                    },
                });
            }
            Ok(Context {
                display: self.handle,
                handle,
            })
        }

        /// Makes a surface of 1 by 1 pixels that is not on any screen.
        pub(super) fn create_pbuffer(&self, config: &Config) -> Result<Surface, PlatformError> {
            if config.display != self.handle {
                return Err(another_display("eglCreatePbufferSurface"));
            }
            let attributes = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
            // SAFETY: the display is initialized, the config is its own
            // (checked above), and the list ends with `EGL_NONE`.
            let handle = unsafe {
                (self.client.egl.eglCreatePbufferSurface)(
                    self.handle,
                    config.handle,
                    attributes.as_ptr(),
                )
            };
            if handle == EGL_NO_SURFACE {
                return Err(self.client.failure("eglCreatePbufferSurface"));
            }
            Ok(Surface {
                display: self.handle,
                handle,
            })
        }

        /// Makes the surface of an X window, in sRGB with `srgb`, and linear
        /// without.
        ///
        /// # Safety
        ///
        /// `window` is a window of the display's X display, of the visual of
        /// `config`, and it is destroyed only after the surface.
        pub(super) unsafe fn create_window_surface(
            &self,
            config: &Config,
            window: Window,
            srgb: bool,
        ) -> Result<Surface, PlatformError> {
            if config.display != self.handle {
                return Err(another_display("eglCreateWindowSurface"));
            }
            // An X window id is the native window of the X11 platform.
            let native: EGLNativeWindowType = window as EGLNativeWindowType;
            let srgb_list = [EGL_GL_COLORSPACE, EGL_GL_COLORSPACE_SRGB, EGL_NONE];
            let attributes = if srgb {
                srgb_list.as_ptr()
            } else {
                ptr::null()
            };
            // SAFETY: the display is initialized, the config is its own
            // (checked above), the window is one of its X display's and of
            // the config's visual (the caller), and the list, if any, ends
            // with `EGL_NONE`.
            let handle = unsafe {
                (self.client.egl.eglCreateWindowSurface)(
                    self.handle,
                    config.handle,
                    native,
                    attributes,
                )
            };
            if handle == EGL_NO_SURFACE {
                return Err(self.client.failure("eglCreateWindowSurface"));
            }
            Ok(Surface {
                display: self.handle,
                handle,
            })
        }

        /// Makes `context` current on this thread, drawing to and reading
        /// from `surface`, or from no surface.
        pub(super) fn make_current(
            &self,
            surface: Option<&Surface>,
            context: &Context,
        ) -> Result<(), PlatformError> {
            if context.display != self.handle
                || surface.is_some_and(|surface| surface.display != self.handle)
            {
                return Err(another_display("eglMakeCurrent"));
            }
            let surface = surface.map_or(EGL_NO_SURFACE, |surface| surface.handle);
            // SAFETY: the display is initialized, and the surface (or
            // `EGL_NO_SURFACE`, which EGL refuses where it is not allowed)
            // and the context are its own (checked above). The context is
            // current on no other thread: a `Context` is neither `Send` nor
            // `Sync`, so it stays on the thread that made it.
            let current = unsafe {
                (self.client.egl.eglMakeCurrent)(self.handle, surface, surface, context.handle)
            };
            if current == EGL_FALSE {
                return Err(self.client.failure("eglMakeCurrent"));
            }
            Ok(())
        }

        /// Releases the context current on this thread, if any. Logs a
        /// failure, which leaves nothing to do.
        pub(super) fn release_current(&self) {
            // SAFETY: the display is initialized. With no surfaces and no
            // context, this releases whatever is current on this thread.
            let released = unsafe {
                (self.client.egl.eglMakeCurrent)(
                    self.handle,
                    EGL_NO_SURFACE,
                    EGL_NO_SURFACE,
                    EGL_NO_CONTEXT,
                )
            };
            if released == EGL_FALSE {
                warn!(
                    "could not release the OpenGL context: {}",
                    self.client.failure("eglMakeCurrent")
                );
            }
        }

        /// Destroys a surface. Logs a failure, which leaves nothing to do.
        pub(super) fn destroy_surface(&self, surface: Surface) {
            if surface.display != self.handle {
                warn!("left an EGL surface of another display alone");
                return;
            }
            // SAFETY: the display is initialized, the surface is its own
            // (checked above), and nothing uses it after this: it was taken.
            // EGL destroys a surface that is still current once it is not.
            let destroyed =
                unsafe { (self.client.egl.eglDestroySurface)(self.handle, surface.handle) };
            if destroyed == EGL_FALSE {
                warn!(
                    "could not destroy an EGL surface: {}",
                    self.client.failure("eglDestroySurface")
                );
            }
        }

        /// Destroys a context. Logs a failure, which leaves nothing to do.
        pub(super) fn destroy_context(&self, context: Context) {
            if context.display != self.handle {
                warn!("left an OpenGL context of another EGL display alone");
                return;
            }
            // SAFETY: the display is initialized, the context is its own
            // (checked above), and nothing uses it after this: it was taken.
            // EGL destroys a context that is still current once it is not.
            let destroyed =
                unsafe { (self.client.egl.eglDestroyContext)(self.handle, context.handle) };
            if destroyed == EGL_FALSE {
                warn!(
                    "could not destroy an OpenGL context: {}",
                    self.client.failure("eglDestroyContext")
                );
            }
        }

        /// Shows the back buffer of a window's surface.
        pub(super) fn swap_buffers(&self, surface: &Surface) -> Result<(), PlatformError> {
            if surface.display != self.handle {
                return Err(another_display("eglSwapBuffers"));
            }
            // SAFETY: the display is initialized, and the surface is its own
            // (checked above).
            let swapped = unsafe { (self.client.egl.eglSwapBuffers)(self.handle, surface.handle) };
            if swapped == EGL_FALSE {
                return Err(self.client.failure("eglSwapBuffers"));
            }
            Ok(())
        }

        /// Sets the swap interval of the surface of the context current on
        /// this thread, if there is one. Returns whether EGL took it.
        pub(super) fn set_swap_interval(&self, interval: EGLint) -> bool {
            // SAFETY: the display is initialized, and the interval applies to
            // the surface of the context current on this thread, if any.
            let set = unsafe { (self.client.egl.eglSwapInterval)(self.handle, interval) };
            set != EGL_FALSE
        }
    }

    impl Drop for EglDisplay {
        fn drop(&mut self) {
            if !self.terminate {
                return;
            }
            // SAFETY: the display is initialized, its X display is still open
            // (the caller of `x11`), and nothing uses it after this.
            let terminated = unsafe { (self.client.egl.eglTerminate)(self.handle) };
            if terminated == EGL_FALSE {
                warn!(
                    "could not terminate the EGL display: {}",
                    self.client.failure("eglTerminate")
                );
            }
        }
    }

    /// The checks of the handles, on Mesa's surfaceless display, with handles
    /// of another display made up here: each is refused before EGL sees it.
    #[cfg(all(test, feature = "headless-test"))]
    mod tests {
        use nadir_core::log;

        use super::*;

        /// A display handle that no display has.
        fn elsewhere() -> EGLDisplay {
            NonNull::dangling().as_ptr()
        }

        fn refused(call: &'static str) -> PlatformError {
            PlatformError::GpuCallFailed {
                call,
                error: "a handle of another EGL display".to_string(),
            }
        }

        fn surfaceless() -> (EglDisplay, Config) {
            let client = Client::load().unwrap_or_else(|error| panic!("{error}"));
            let display = EglDisplay::surfaceless(client).unwrap_or_else(|error| panic!("{error}"));
            let (config, _) = display
                .choose_config(EGL_PBUFFER_BIT, |_| true)
                .unwrap_or_else(|error| panic!("{error}"));
            (display, config)
        }

        #[test]
        fn a_config_of_another_display_is_refused() {
            let (display, config) = surfaceless();
            let other = Config {
                display: elsewhere(),
                ..config
            };
            assert_eq!(
                display.attribute(&other, EGL_RED_SIZE),
                Err(refused("eglGetConfigAttrib"))
            );
            assert_eq!(
                display.create_context(&other).err(),
                Some(refused("eglCreateContext"))
            );
            assert_eq!(
                display.create_pbuffer(&other).err(),
                Some(refused("eglCreatePbufferSurface"))
            );
            // The display's own is taken.
            assert_eq!(display.attribute(&config, EGL_RED_SIZE), Ok(8));
        }

        #[test]
        fn a_surface_or_context_of_another_display_is_refused_and_left_alone() {
            let (display, config) = surfaceless();
            let context = display
                .create_context(&config)
                .unwrap_or_else(|error| panic!("{error}"));
            let pbuffer = display
                .create_pbuffer(&config)
                .unwrap_or_else(|error| panic!("{error}"));
            let other_context = Context {
                display: elsewhere(),
                handle: context.handle,
            };
            let other_pbuffer = Surface {
                display: elsewhere(),
                handle: pbuffer.handle,
            };
            assert_eq!(
                display.make_current(None, &other_context),
                Err(refused("eglMakeCurrent"))
            );
            assert_eq!(
                display.make_current(Some(&other_pbuffer), &context),
                Err(refused("eglMakeCurrent"))
            );
            assert_eq!(
                display.swap_buffers(&other_pbuffer),
                Err(refused("eglSwapBuffers"))
            );
            display.destroy_surface(other_pbuffer);
            display.destroy_context(other_context);
            let lines = log::tail(log::RING_CAPACITY);
            for left in [
                "left an EGL surface of another display alone",
                "left an OpenGL context of another EGL display alone",
            ] {
                assert!(lines.iter().any(|line| line.contains(left)), "{lines:?}");
            }
            // The display's own were left alone, and work.
            assert_eq!(display.make_current(Some(&pbuffer), &context), Ok(()));
            display.release_current();
            display.destroy_surface(pbuffer);
            display.destroy_context(context);
        }
    }
}

/// Asks the library about itself, which EGL 1.5 can answer with no display.
/// Returns `None` if it cannot.
fn query_client(egl: &Egl, name: EGLint) -> Option<String> {
    // SAFETY: with `EGL_NO_DISPLAY`, EGL 1.5 answers for the library and
    // needs nothing initialized, and an older EGL returns null.
    let text = unsafe { (egl.eglQueryString)(EGL_NO_DISPLAY, name) };
    if text.is_null() {
        return None;
    }
    // SAFETY: EGL returned a NUL-terminated string that it owns, and that
    // lives as long as the library, which is never unloaded.
    let text = unsafe { CStr::from_ptr(text) };
    Some(text.to_string_lossy().into_owned())
}

/// What `EglDisplay::choose_config` reads of a config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConfigRecord {
    red: EGLint,
    green: EGLint,
    blue: EGLint,
    /// The id of the X visual of the config, or 0 if it has none.
    visual: EGLint,
}

/// Returns the index of the first record with exactly 8 bits each of red,
/// green and blue that `accept` takes. EGL's order is kept: it puts the
/// configs it would choose first.
fn pick(records: &[ConfigRecord], accept: impl Fn(&ConfigRecord) -> bool) -> Option<usize> {
    records
        .iter()
        .position(|record| (record.red, record.green, record.blue) == (8, 8, 8) && accept(record))
}

/// Looks GL functions up for a context of ours.
struct GlLookup {
    /// Whether to ask `eglGetProcAddress` first.
    from_egl: bool,
    /// libOpenGL, opened the first time it is needed, if it can be.
    libopengl: OnceCell<Option<Library>>,
}

impl GlLookup {
    fn new(client: &Client) -> Self {
        Self {
            from_egl: client.all_proc_addresses,
            libopengl: OnceCell::new(),
        }
    }

    /// Returns the GL function called `name`, or null.
    fn get(&self, egl: &Egl, name: &CStr) -> *const c_void {
        if self.from_egl {
            // SAFETY: the name is a C string.
            let found = unsafe { (egl.eglGetProcAddress)(name.as_ptr()) };
            if let Some(function) = found {
                return function as *const c_void;
            }
        }
        let libopengl = self.libopengl.get_or_init(|| {
            // Its functions call into the context current on the thread.
            Library::system(System::OpenGl).ok()
        });
        libopengl
            .as_ref()
            .map_or(ptr::null(), |library| library.symbol(name))
    }
}

/// What a new context says it is.
struct GlStrings {
    version: String,
    renderer: String,
}

/// Checks that the context current on this thread is OpenGL 3.3 or later
/// with the core profile, and returns its version and renderer.
fn check_context(lookup: impl Fn(&CStr) -> *const c_void) -> Result<GlStrings, PlatformError> {
    let get_string = lookup(c"glGetString");
    let get_integer = lookup(c"glGetIntegerv");
    for (call, function) in [("glGetString", get_string), ("glGetIntegerv", get_integer)] {
        if function.is_null() {
            return Err(PlatformError::GpuCallFailed {
                call,
                error: "the graphics driver does not have it".to_string(),
            });
        }
    }
    // SAFETY: the pointer is `glGetString`, whose type this is. It is only
    // converted here.
    let get_string =
        unsafe { core::mem::transmute::<*const c_void, PFNGLGETSTRINGPROC>(get_string) };
    // SAFETY: the pointer is `glGetIntegerv`, whose type this is. It is only
    // converted here.
    let get_integer =
        unsafe { core::mem::transmute::<*const c_void, PFNGLGETINTEGERVPROC>(get_integer) };
    let string = |name: GLenum| {
        // SAFETY: a context is current on this thread, and every version of
        // GL has `glGetString`.
        let text = unsafe { get_string(name) };
        if text.is_null() {
            return None;
        }
        // SAFETY: GL returned a NUL-terminated string, which lives as long as
        // the context. It is copied here.
        let text = unsafe { CStr::from_ptr(text.cast::<c_char>()) };
        Some(text.to_string_lossy().into_owned())
    };
    let integer = |name: GLenum| {
        // A version that does not know the name leaves the value alone.
        let mut value = 0;
        // SAFETY: a context is current on this thread, every version of GL
        // has `glGetIntegerv`, and these names give one integer each.
        unsafe { get_integer(name, &raw mut value) };
        value
    };
    let Some(version) = string(GL_VERSION) else {
        return Err(PlatformError::GpuCallFailed {
            call: "glGetString",
            error: "it gave no GL_VERSION".to_string(),
        });
    };
    let renderer = string(GL_RENDERER).unwrap_or_default();
    let (major, minor) = (integer(GL_MAJOR_VERSION), integer(GL_MINOR_VERSION));
    if !is_3_3_core(major, minor, integer(GL_CONTEXT_PROFILE_MASK)) {
        return Err(PlatformError::GlTooOld {
            found: Some(version),
        });
    }
    Ok(GlStrings { version, renderer })
}

/// Whether a context of this version and profile mask is what we ask for.
fn is_3_3_core(major: GLint, minor: GLint, profile_mask: GLint) -> bool {
    (major, minor) >= GL_REQUIRED && profile_mask & GL_CONTEXT_CORE_PROFILE_BIT != 0
}

/// Whether a swap interval is one that the config allows.
fn interval_supported(interval: i32, (min, max): (EGLint, EGLint)) -> bool {
    interval >= 0 && (min..=max).contains(&interval)
}

// ---------------------------------------------------------------------------
// Headless
// ---------------------------------------------------------------------------

/// An offscreen OpenGL context: see [`HeadlessGl`](crate::HeadlessGl).
pub(crate) struct Headless {
    /// Never terminated: see the module documentation.
    display: EglDisplay,
    /// The 1 by 1 pbuffer that the context is current with, if it needs one.
    pbuffer: Option<Surface>,
    /// Taken only by `drop`.
    context: Option<Context>,
    lookup: GlLookup,
    // Declared last, so that the claim is given up after the context is
    // gone.
    claim: Claim,
}

impl Headless {
    /// Makes an offscreen 3.3 core context and makes it current on this
    /// thread.
    pub(crate) fn new() -> Result<Self, PlatformError> {
        let claim = Claim::take()?;
        let display = EglDisplay::surfaceless(Client::load()?)?;
        let (config, _) = display.choose_config(EGL_PBUFFER_BIT, |_| true)?;
        let context = display.create_context(&config)?;
        let lookup = GlLookup::new(display.client());
        let mut headless = Self {
            display,
            pbuffer: None,
            context: None,
            lookup,
            claim,
        };
        // From here on, dropping `headless` destroys the context.
        let context = headless.context.insert(context);
        if !headless
            .display
            .has_extension("EGL_KHR_surfaceless_context")
        {
            headless.pbuffer = Some(headless.display.create_pbuffer(&config)?);
        }
        headless
            .display
            .make_current(headless.pbuffer.as_ref(), context)?;
        let strings = check_context(|name| headless.get_proc_address(name))?;
        debug!(
            "made an offscreen OpenGL context: {} on {}",
            strings.version, strings.renderer
        );
        Ok(headless)
    }

    /// Returns the GL function called `name`, or null.
    pub(crate) fn get_proc_address(&self, name: &CStr) -> *const c_void {
        self.lookup.get(&self.display.client().egl, name)
    }

    /// The id of the context, current while it exists.
    pub(crate) fn id(&self) -> GlContextId {
        self.claim.id()
    }
}

impl Drop for Headless {
    fn drop(&mut self) {
        self.display.release_current();
        if let Some(pbuffer) = self.pbuffer.take() {
            self.display.destroy_surface(pbuffer);
        }
        if let Some(context) = self.context.take() {
            self.display.destroy_context(context);
        }
        // The display stays initialized: see the module documentation.
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// The OpenGL context of an X11 window, and its EGL display.
///
/// It is made in two steps, because the window needs the visual of the
/// config: [`WindowGl::open`] chooses the config, and
/// [`WindowGl::make_current`] makes the surface and the context.
pub(super) struct WindowGl {
    /// Terminated when it is dropped, after `drop` has released the rest.
    display: EglDisplay,
    config: Config,
    /// The X visual of the config.
    visual: VisualID,
    /// The smallest and largest swap intervals of the config.
    swap_range: (EGLint, EGLint),
    /// `None` until `make_current`, and after `release`.
    surface: Option<Surface>,
    /// `None` until `make_current`, and after `release`.
    context: Option<Context>,
    lookup: GlLookup,
    // Declared last, so that the claim is given up after the context is
    // gone.
    claim: Claim,
}

impl WindowGl {
    /// Takes this thread's claim, initializes the EGL display of
    /// `x_display`, and chooses the first OpenGL config, with 8-bit red,
    /// green and blue, whose X visual `accept_visual` takes.
    ///
    /// # Safety
    ///
    /// `x_display` is open, and stays open until this value is dropped,
    /// which terminates the EGL display.
    pub(super) unsafe fn open(
        x_display: NonNull<Display>,
        accept_visual: impl Fn(VisualID) -> bool,
    ) -> Result<Self, PlatformError> {
        let claim = Claim::take()?;
        // SAFETY: the caller keeps the X display open until this value, and
        // with it the EGL display, is dropped.
        let display = unsafe { EglDisplay::x11(Client::load()?, x_display) }?;
        // From here on, dropping `display` terminates it.
        let (config, record) = display.choose_config(EGL_WINDOW_BIT, |record| {
            VisualID::try_from(record.visual)
                .is_ok_and(|visual| visual != 0 && accept_visual(visual))
        })?;
        // `choose_config` took only configs with a visual id that converts.
        let visual = VisualID::try_from(record.visual).unwrap_or(0);
        let swap_range = (
            display.attribute(&config, EGL_MIN_SWAP_INTERVAL)?,
            display.attribute(&config, EGL_MAX_SWAP_INTERVAL)?,
        );
        Ok(Self {
            lookup: GlLookup::new(display.client()),
            display,
            config,
            visual,
            swap_range,
            surface: None,
            context: None,
            claim,
        })
    }

    /// The X visual that the window must have.
    pub(super) fn visual(&self) -> VisualID {
        self.visual
    }

    /// Makes the window's surface and context, makes the context current on
    /// this thread, checks it, and sets the swap interval to 1 with `vsync`
    /// and to 0 without.
    ///
    /// # Safety
    ///
    /// `window` is a window of the X display, of the visual that
    /// [`WindowGl::visual`] gives, and it is destroyed only after
    /// [`WindowGl::release`], or after this value is dropped.
    pub(super) unsafe fn make_current(
        &mut self,
        window: Window,
        vsync: bool,
    ) -> Result<(), PlatformError> {
        // ADR-0013: blend in linear space, which needs an sRGB framebuffer.
        let mut colorspace = "linear";
        if self.display.version() >= (1, 5) || self.display.has_extension("EGL_KHR_gl_colorspace") {
            // SAFETY: the window is one of the X display's, of the config's
            // visual, and is destroyed only after the surface (the caller).
            match unsafe {
                self.display
                    .create_window_surface(&self.config, window, true)
            } {
                Ok(surface) => {
                    self.surface = Some(surface);
                    colorspace = "sRGB";
                }
                Err(error) => {
                    warn!("could not make an sRGB window surface, so it is linear: {error}");
                }
            }
        }
        if self.surface.is_none() {
            // SAFETY: as above.
            let surface = unsafe {
                self.display
                    .create_window_surface(&self.config, window, false)
            }?;
            self.surface = Some(surface);
        }
        let context = self
            .context
            .insert(self.display.create_context(&self.config)?);
        self.display.make_current(self.surface.as_ref(), context)?;
        let strings = check_context(|name| self.get_proc_address(name))?;
        let interval = i32::from(vsync);
        if !self.set_swap_interval(interval) {
            warn!(
                "the driver cannot set the swap interval to {interval}, only from {} to {}",
                self.swap_range.0, self.swap_range.1
            );
        }
        info!(
            "OpenGL {} on {}: X visual {:#x}, {colorspace} window surface, swap interval {} to {}",
            strings.version, strings.renderer, self.visual, self.swap_range.0, self.swap_range.1
        );
        Ok(())
    }

    /// Releases the context, and destroys it and the window's surface, so
    /// that the window can be destroyed. Does nothing the second time.
    pub(super) fn release(&mut self) {
        if self.surface.is_none() && self.context.is_none() {
            return;
        }
        self.display.release_current();
        if let Some(surface) = self.surface.take() {
            self.display.destroy_surface(surface);
        }
        if let Some(context) = self.context.take() {
            self.display.destroy_context(context);
        }
    }

    /// Returns the GL function called `name`, or null.
    pub(super) fn get_proc_address(&self, name: &CStr) -> *const c_void {
        self.lookup.get(&self.display.client().egl, name)
    }

    /// The id of the context. It is current from `make_current` until this
    /// value is dropped; before `make_current`, nothing reads it.
    pub(super) fn id(&self) -> GlContextId {
        self.claim.id()
    }

    /// Shows the back buffer.
    pub(super) fn swap_buffers(&self) -> Result<(), PlatformError> {
        match &self.surface {
            Some(surface) => self.display.swap_buffers(surface),
            // Released, or not made yet: what EGL says of `EGL_NO_SURFACE`.
            None => Err(PlatformError::GpuCallFailed {
                call: "eglSwapBuffers",
                error: error_text(EGL_BAD_SURFACE),
            }),
        }
    }

    /// Sets the swap interval, if the config allows it: see
    /// [`GlContext::set_swap_interval`](crate::GlContext::set_swap_interval).
    pub(super) fn set_swap_interval(&self, interval: i32) -> bool {
        // EGL would take any interval, and quietly use the nearest one it
        // allows.
        interval_supported(interval, self.swap_range) && self.display.set_swap_interval(interval)
    }
}

impl Drop for WindowGl {
    fn drop(&mut self) {
        // The display, dropped after this, terminates itself.
        self.release();
    }
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Reads the `<major>.<minor>` at the start of an EGL version string, such
/// as `1.5 libglvnd`.
fn parse_version(text: &str) -> Option<(EGLint, EGLint)> {
    let number = text.split_ascii_whitespace().next()?;
    let (major, minor) = number.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Whether `name` is one of the extensions in `list`, which are separated by
/// spaces. A name must match whole: `EGL_KHR_create_context` is not in
/// `EGL_KHR_create_context_no_error`.
fn has_extension(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace()
        .any(|extension| extension == name)
}

/// Names an EGL error code, for a message.
fn error_text(code: EGLint) -> String {
    let name = match code {
        EGL_SUCCESS => "no error code",
        EGL_NOT_INITIALIZED => "EGL_NOT_INITIALIZED",
        EGL_BAD_ALLOC => "EGL_BAD_ALLOC",
        EGL_BAD_ATTRIBUTE => "EGL_BAD_ATTRIBUTE",
        EGL_BAD_CONFIG => "EGL_BAD_CONFIG",
        EGL_BAD_DISPLAY => "EGL_BAD_DISPLAY",
        EGL_BAD_MATCH => "EGL_BAD_MATCH",
        EGL_BAD_NATIVE_WINDOW => "EGL_BAD_NATIVE_WINDOW",
        EGL_BAD_PARAMETER => "EGL_BAD_PARAMETER",
        EGL_BAD_SURFACE => "EGL_BAD_SURFACE",
        EGL_CONTEXT_LOST => "EGL_CONTEXT_LOST",
        _ => return format!("EGL error {code:#06x}"),
    };
    name.to_string()
}

#[cfg(test)]
pub(super) mod gl_test {
    use core::ffi::{CStr, c_char, c_void};

    use nadir_sys::gl::{
        GL_COLOR_ATTACHMENT0, GL_COLOR_BUFFER_BIT, GL_CONTEXT_CORE_PROFILE_BIT,
        GL_CONTEXT_PROFILE_MASK, GL_FRAMEBUFFER, GL_FRAMEBUFFER_COMPLETE, GL_MAJOR_VERSION,
        GL_MINOR_VERSION, GL_NO_ERROR, GL_RENDERER, GL_RGBA, GL_RGBA8, GL_TEXTURE_2D,
        GL_UNSIGNED_BYTE, PFNGLBINDFRAMEBUFFERPROC, PFNGLBINDTEXTUREPROC,
        PFNGLCHECKFRAMEBUFFERSTATUSPROC, PFNGLCLEARCOLORPROC, PFNGLCLEARPROC,
        PFNGLDELETEFRAMEBUFFERSPROC, PFNGLDELETETEXTURESPROC, PFNGLFRAMEBUFFERTEXTURE2DPROC,
        PFNGLGENFRAMEBUFFERSPROC, PFNGLGENTEXTURESPROC, PFNGLGETERRORPROC, PFNGLGETINTEGERVPROC,
        PFNGLGETSTRINGPROC, PFNGLREADPIXELSPROC, PFNGLTEXIMAGE2DPROC,
    };

    use crate::GlContext;

    /// Looks the GL function `$name` up in `$gl` and converts its address
    /// to the function pointer type that the caller's `let` names. Panics
    /// if the context has no such function.
    ///
    /// The conversion is `unsafe`, so the macro is used inside an `unsafe`
    /// block, whose `SAFETY:` comment says that the type is the one
    /// `nadir_sys::gl` declares for `$name`. It is a macro, not a generic
    /// function, so that `transmute` takes the address by value and checks
    /// at compile time that the type is the size of an address. A generic
    /// function would need `transmute_copy`, which reads the address
    /// through a reference, and which code scanning (CodeQL) reports as a
    /// read through a pointer that may be null.
    macro_rules! function {
        ($gl:expr, $name:expr) => {{
            let name: &CStr = $name;
            let address = $gl.get_proc_address(name);
            assert!(!address.is_null(), "no {name:?}");
            core::mem::transmute::<*const c_void, _>(address)
        }};
    }

    /// Checks that the context of `gl` is OpenGL 3.3 or later with the core
    /// profile, and that it draws: it clears a 4 by 4 render target to a
    /// color and reads every pixel back. Returns `GL_RENDERER`.
    pub(in crate::linux) fn check_context_and_draw(gl: &dyn GlContext) -> String {
        // SAFETY: each type below is the one declared for its name.
        let get_string: PFNGLGETSTRINGPROC = unsafe { function!(gl, c"glGetString") };
        // SAFETY: as above.
        let get_integer: PFNGLGETINTEGERVPROC = unsafe { function!(gl, c"glGetIntegerv") };
        // SAFETY: as above.
        let get_error: PFNGLGETERRORPROC = unsafe { function!(gl, c"glGetError") };
        // SAFETY: as above.
        let gen_textures: PFNGLGENTEXTURESPROC = unsafe { function!(gl, c"glGenTextures") };
        // SAFETY: as above.
        let bind_texture: PFNGLBINDTEXTUREPROC = unsafe { function!(gl, c"glBindTexture") };
        // SAFETY: as above.
        let tex_image: PFNGLTEXIMAGE2DPROC = unsafe { function!(gl, c"glTexImage2D") };
        // SAFETY: as above.
        let delete_textures: PFNGLDELETETEXTURESPROC =
            unsafe { function!(gl, c"glDeleteTextures") };
        // SAFETY: as above.
        let gen_framebuffers: PFNGLGENFRAMEBUFFERSPROC =
            unsafe { function!(gl, c"glGenFramebuffers") };
        // SAFETY: as above.
        let bind_framebuffer: PFNGLBINDFRAMEBUFFERPROC =
            unsafe { function!(gl, c"glBindFramebuffer") };
        // SAFETY: as above.
        let framebuffer_texture: PFNGLFRAMEBUFFERTEXTURE2DPROC =
            unsafe { function!(gl, c"glFramebufferTexture2D") };
        // SAFETY: as above.
        let check_framebuffer: PFNGLCHECKFRAMEBUFFERSTATUSPROC =
            unsafe { function!(gl, c"glCheckFramebufferStatus") };
        // SAFETY: as above.
        let delete_framebuffers: PFNGLDELETEFRAMEBUFFERSPROC =
            unsafe { function!(gl, c"glDeleteFramebuffers") };
        // SAFETY: as above.
        let clear_color: PFNGLCLEARCOLORPROC = unsafe { function!(gl, c"glClearColor") };
        // SAFETY: as above.
        let clear: PFNGLCLEARPROC = unsafe { function!(gl, c"glClear") };
        // SAFETY: as above.
        let read_pixels: PFNGLREADPIXELSPROC = unsafe { function!(gl, c"glReadPixels") };

        // In what follows, the context of `gl` is current on this thread,
        // and it is OpenGL 3.3 or later, which has every one of these
        // functions.
        let integer = |name| {
            let mut value = 0;
            // SAFETY: the context is current, and the name gives one integer.
            unsafe { get_integer(name, &raw mut value) };
            value
        };
        let version = (integer(GL_MAJOR_VERSION), integer(GL_MINOR_VERSION));
        assert!(version >= (3, 3), "OpenGL {version:?}");
        assert_ne!(
            integer(GL_CONTEXT_PROFILE_MASK) & GL_CONTEXT_CORE_PROFILE_BIT,
            0
        );
        // SAFETY: the context is current.
        let renderer = unsafe { get_string(GL_RENDERER) };
        assert!(!renderer.is_null());
        // SAFETY: GL returned a NUL-terminated string, copied here.
        let renderer = unsafe { CStr::from_ptr(renderer.cast::<c_char>()) };
        let renderer = renderer.to_string_lossy().into_owned();

        let (mut texture, mut framebuffer) = (0, 0);
        // SAFETY: the context is current, and the name goes to a live `GLuint`.
        unsafe { gen_textures(1, &raw mut texture) };
        // SAFETY: the context is current, and the texture is a new name.
        unsafe { bind_texture(GL_TEXTURE_2D, texture) };
        // SAFETY: the context is current, and with no pixels GL reads nothing.
        unsafe {
            tex_image(
                GL_TEXTURE_2D,
                0,
                GL_RGBA8,
                4,
                4,
                0,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                core::ptr::null(),
            )
        };
        // SAFETY: the context is current, and the name goes to a live `GLuint`.
        unsafe { gen_framebuffers(1, &raw mut framebuffer) };
        // SAFETY: the context is current, and the framebuffer is a new name.
        unsafe { bind_framebuffer(GL_FRAMEBUFFER, framebuffer) };
        // SAFETY: the context is current, and the texture is bound and has a
        // level 0.
        unsafe {
            framebuffer_texture(
                GL_FRAMEBUFFER,
                GL_COLOR_ATTACHMENT0,
                GL_TEXTURE_2D,
                texture,
                0,
            )
        };
        // SAFETY: the context is current.
        let status = unsafe { check_framebuffer(GL_FRAMEBUFFER) };
        assert_eq!(status, GL_FRAMEBUFFER_COMPLETE);
        // 0.2, 0.4 and 0.6 are 51, 102 and 153 of 255, exactly.
        // SAFETY: the context is current.
        unsafe { clear_color(0.2, 0.4, 0.6, 1.0) };
        // SAFETY: the context is current.
        unsafe { clear(GL_COLOR_BUFFER_BIT) };
        let mut pixels = [0u8; 4 * 4 * 4];
        // SAFETY: the context is current, and the buffer holds 4 rows of 4
        // RGBA pixels of 4 bytes, rows of 16 bytes, which the default pack
        // alignment of 4 needs no padding for.
        unsafe {
            read_pixels(
                0,
                0,
                4,
                4,
                GL_RGBA,
                GL_UNSIGNED_BYTE,
                pixels.as_mut_ptr().cast(),
            )
        };
        // SAFETY: the context is current, and 0 is the default framebuffer.
        unsafe { bind_framebuffer(GL_FRAMEBUFFER, 0) };
        // SAFETY: the context is current, and the name is a live `GLuint`.
        unsafe { delete_framebuffers(1, &raw const framebuffer) };
        // SAFETY: the context is current, and the name is a live `GLuint`.
        unsafe { delete_textures(1, &raw const texture) };
        // SAFETY: the context is current.
        let error = unsafe { get_error() };
        assert_eq!(error, GL_NO_ERROR);
        for pixel in pixels.as_chunks::<4>().0 {
            assert_eq!(*pixel, [51, 102, 153, 255], "on {renderer}");
        }
        renderer
    }
}

#[cfg(all(test, feature = "headless-test"))]
mod headless_tests {
    use std::env;
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use nadir_core::UVec2;
    use nadir_core::log::{self, info};

    use super::gl_test::check_context_and_draw;
    use crate::{GlContext, PlatformError, create_headless_gl};

    /// Names a part of the renderer, such as `llvmpipe`, that the context
    /// must have. Unset or empty, any renderer will do.
    const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

    #[test]
    fn a_headless_context_is_opengl_3_3_core_and_draws() {
        let gl = create_headless_gl().unwrap();
        let renderer = check_context_and_draw(&gl);
        info!("the headless OpenGL renderer is {renderer}");
        let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
        assert!(
            renderer.contains(&expected),
            "the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`. With \
             libglvnd, Mesa can be chosen with \
             __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json"
        );
    }

    #[test]
    fn a_headless_context_has_no_default_framebuffer() {
        let gl = create_headless_gl().unwrap();
        assert_eq!(gl.swap_buffers(), Ok(()));
        assert!(!gl.set_swap_interval(0));
        assert!(!gl.set_swap_interval(1));
        assert_eq!(gl.drawable_size(), UVec2::ZERO);
    }

    #[test]
    fn a_headless_context_waits_for_its_work() {
        let gl = create_headless_gl().unwrap();
        // With nothing sent yet, and after a drawing.
        assert_eq!(gl.finish(), Ok(()));
        check_context_and_draw(&gl);
        assert_eq!(gl.finish(), Ok(()));
    }

    #[test]
    fn a_headless_context_finds_gl_functions_only() {
        let gl = create_headless_gl().unwrap();
        assert!(!gl.get_proc_address(c"glGetString").is_null());
        // libglvnd gives a stub for any name that starts with `gl`, so the
        // name that is missing is not one.
        assert!(gl.get_proc_address(c"nadirNoSuchFunction").is_null());
    }

    #[test]
    fn a_headless_context_has_an_id_that_is_current_while_it_exists() {
        let gl = create_headless_gl().unwrap();
        let id = gl.context_id().unwrap();
        assert!(id.is_current());
        drop(gl);
        assert!(!id.is_current());
        let next = create_headless_gl().unwrap();
        assert!(
            next.context_id()
                .is_some_and(|next| next != id && next.is_current())
        );
    }

    #[test]
    fn a_thread_has_one_headless_context_at_a_time() {
        let first = create_headless_gl().unwrap();
        assert_eq!(
            create_headless_gl().err(),
            Some(PlatformError::GlContextExists)
        );
        drop(first);
        let second = create_headless_gl().unwrap();
        check_context_and_draw(&second);
    }

    /// Whether the log shows that a context could not be released or
    /// destroyed, which happens to the other contexts if a drop ends the
    /// display they share.
    fn teardown_failed() -> Vec<String> {
        log::tail(log::RING_CAPACITY)
            .into_iter()
            .filter(|record| {
                record.contains("could not release the OpenGL context")
                    || record.contains("could not destroy an OpenGL context")
            })
            .collect()
    }

    #[test]
    fn dropping_a_headless_context_leaves_the_others_on_the_display() {
        // The second context is made and dropped while the first exists, and
        // nothing initializes the display again before the first goes.
        let (made, dropped) = (Barrier::new(2), Barrier::new(2));
        thread::scope(|scope| {
            scope.spawn(|| {
                let first = create_headless_gl();
                made.wait();
                dropped.wait();
                let first = first.unwrap();
                check_context_and_draw(&first);
            });
            scope.spawn(|| {
                made.wait();
                let second = create_headless_gl();
                let made_second = second.is_ok();
                drop(second);
                dropped.wait();
                assert!(made_second);
            });
        });
        assert_eq!(teardown_failed(), Vec::<String>::new());
    }

    #[test]
    fn headless_contexts_draw_on_several_threads_at_once() {
        const THREADS: usize = 4;
        const ROUNDS: usize = 3;
        // In each round, every thread makes a context before any draws with
        // its own and drops it. A drop that ended the shared display would
        // make the others' creations or teardowns fail.
        let barrier = Barrier::new(THREADS);
        let failures = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..THREADS {
                scope.spawn(|| {
                    for _ in 0..ROUNDS {
                        let gl = create_headless_gl();
                        barrier.wait();
                        // A failure must not leave the other threads waiting
                        // at the barrier, so it is counted, not raised.
                        let drew = panic::catch_unwind(AssertUnwindSafe(|| {
                            check_context_and_draw(&gl.unwrap());
                        }));
                        if drew.is_err() {
                            failures.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        assert_eq!(failures.into_inner(), 0);
        assert_eq!(teardown_failed(), Vec::<String>::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_from_the_start_of_the_string() {
        assert_eq!(parse_version("1.5 libglvnd"), Some((1, 5)));
        assert_eq!(parse_version("1.5"), Some((1, 5)));
        assert_eq!(parse_version("1.4 (DRI2)"), Some((1, 4)));
        assert_eq!(parse_version("10.12 Vendor 3.4"), Some((10, 12)));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("abc"), None);
        assert_eq!(parse_version("1."), None);
        assert_eq!(parse_version("1"), None);
    }

    #[test]
    fn an_extension_matches_only_whole() {
        let list = "EGL_KHR_create_context_no_error EGL_KHR_create_context EGL_KHR_gl_colorspace";
        assert!(has_extension(list, "EGL_KHR_create_context"));
        assert!(has_extension(list, "EGL_KHR_create_context_no_error"));
        assert!(has_extension(list, "EGL_KHR_gl_colorspace"));
        assert!(!has_extension(
            "EGL_KHR_create_context_no_error",
            "EGL_KHR_create_context"
        ));
        assert!(!has_extension("", "EGL_KHR_create_context"));
        assert!(!has_extension(list, ""));
    }

    /// A config with these bits of color and this visual.
    fn record(bits: EGLint, visual: EGLint) -> ConfigRecord {
        ConfigRecord {
            red: bits,
            green: bits,
            blue: bits,
            visual,
        }
    }

    #[test]
    fn the_first_8_bit_config_that_is_accepted_is_picked() {
        // As Mesa orders them: 10-bit configs come first.
        let records = [
            record(10, 0x40),
            record(10, 0x41),
            record(8, 0),
            record(8, 0x70),
            record(8, 0x40),
            record(8, 0x41),
        ];
        let window = |record: &ConfigRecord| record.visual == 0x40 || record.visual == 0x41;
        assert_eq!(pick(&records, window), Some(4));
        assert_eq!(pick(&records, |_| true), Some(2));
        assert_eq!(pick(&records, |record| record.visual == 0x41), Some(5));
        assert_eq!(pick(&records, |_| false), None);
        assert_eq!(pick(&[], |_| true), None);
        // Red, green and blue must each be 8.
        let uneven = ConfigRecord {
            red: 8,
            green: 8,
            blue: 10,
            visual: 0x40,
        };
        assert_eq!(pick(&[uneven], |_| true), None);
    }

    #[test]
    fn an_interval_must_be_in_the_range_of_the_config() {
        assert!(!interval_supported(0, (1, 1)));
        assert!(interval_supported(1, (1, 1)));
        assert!(!interval_supported(-1, (0, 1000)));
        assert!(interval_supported(0, (0, 1000)));
        assert!(interval_supported(2, (0, 1000)));
        assert!(!interval_supported(2, (0, 1)));
        assert!(!interval_supported(1, (0, 0)));
        // A range that starts below 0 still allows no negative interval.
        assert!(!interval_supported(-1, (-1, 1)));
    }

    #[test]
    fn only_3_3_or_later_with_the_core_profile_is_taken() {
        let core = GL_CONTEXT_CORE_PROFILE_BIT;
        let compatibility = 0x2;
        assert!(is_3_3_core(3, 3, core));
        assert!(is_3_3_core(4, 6, core));
        assert!(is_3_3_core(4, 0, core));
        assert!(!is_3_3_core(3, 2, core));
        assert!(!is_3_3_core(3, 3, compatibility));
        assert!(!is_3_3_core(4, 6, 0));
        assert!(!is_3_3_core(0, 0, 0));
    }

    #[test]
    fn an_egl_error_is_named_by_its_code() {
        assert_eq!(error_text(0x3009), "EGL_BAD_MATCH");
        assert_eq!(error_text(0x3001), "EGL_NOT_INITIALIZED");
        assert_eq!(error_text(0x300E), "EGL_CONTEXT_LOST");
        // EGL_BAD_CURRENT_SURFACE, which is not declared.
        assert_eq!(error_text(0x3007), "EGL error 0x3007");
        assert_eq!(error_text(0x3000), "no error code");
    }
}
