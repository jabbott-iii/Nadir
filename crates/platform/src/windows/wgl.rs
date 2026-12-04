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

//! OpenGL contexts through WGL: the window's, and offscreen ones, which
//! draw with a hidden window.
//!
//! - **Extensions first.** By itself, `opengl32.dll` makes only OpenGL 1.1
//!   contexts. A 3.3 core context, and a pixel format chosen by its
//!   attributes, come from the driver's WGL extensions, which can only be
//!   looked up while some context is current. So the first context of the
//!   process makes a legacy one in a hidden window, looks the extensions up,
//!   and deletes it. Every later context uses the same functions, as GLFW
//!   and SDL do: Microsoft says they may differ by pixel format, but a
//!   driver gives the same ones for every format of its GPU. A driver that
//!   lacks them, such as Microsoft's GDI Generic renderer, gives
//!   [`PlatformError::GlTooOld`].
//! - **One context a thread.** A thread has at most one context of ours,
//!   which holds the thread's [`Claim`]: WGL and GL act on the context
//!   current on the calling thread.
//! - **Pixel formats.** A window takes one pixel format, once, and keeps it
//!   until it is destroyed. Ours is drawn by the GPU, double-buffered, with
//!   exactly 8 bits each of red, green and blue. A window's is also
//!   sRGB-capable where the driver allows it (ADR-0013).
//! - **Device contexts.** Our window classes have `CS_OWNDC`, so a window's
//!   device context is its own: it keeps the pixel format, lives as long as
//!   the window, and is never released.
//! - **Teardown.** A context is released before it is deleted, and deleted
//!   before its window is destroyed.

use core::ffi::{CStr, c_char, c_void};
use core::mem::transmute;
use core::ptr;
use std::io;
use std::sync::OnceLock;

use nadir_core::log::{debug, info, warn};
use nadir_sys::gl::{GL_VERSION, PFNGLGETSTRINGPROC};
use nadir_sys::windows::gdi32::{
    ChoosePixelFormat, DescribePixelFormat, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_MAIN_PLANE,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR, SetPixelFormat, SwapBuffers,
};
use nadir_sys::windows::kernel32::{GetModuleHandleW, GetProcAddress};
use nadir_sys::windows::opengl32::{
    ERROR_INVALID_PROFILE_ARB, ERROR_INVALID_VERSION_ARB, PFNWGLCHOOSEPIXELFORMATARBPROC,
    PFNWGLCREATECONTEXTATTRIBSARBPROC, PFNWGLGETEXTENSIONSSTRINGARBPROC,
    PFNWGLGETPIXELFORMATATTRIBIVARBPROC, PFNWGLGETSWAPINTERVALEXTPROC, PFNWGLSWAPINTERVALEXTPROC,
    WGL_ACCELERATION_ARB, WGL_BLUE_BITS_ARB, WGL_CONTEXT_CORE_PROFILE_BIT_ARB,
    WGL_CONTEXT_MAJOR_VERSION_ARB, WGL_CONTEXT_MINOR_VERSION_ARB, WGL_CONTEXT_PROFILE_MASK_ARB,
    WGL_DOUBLE_BUFFER_ARB, WGL_DRAW_TO_WINDOW_ARB, WGL_FRAMEBUFFER_SRGB_CAPABLE_ARB,
    WGL_FULL_ACCELERATION_ARB, WGL_GREEN_BITS_ARB, WGL_PIXEL_TYPE_ARB, WGL_RED_BITS_ARB,
    WGL_SUPPORT_OPENGL_ARB, WGL_TYPE_RGBA_ARB, wglCreateContext, wglDeleteContext,
    wglGetProcAddress, wglMakeCurrent,
};
use nadir_sys::windows::types::{FALSE, HDC, HGLRC, HINSTANCE, HWND};
use nadir_sys::windows::user32::{
    CS_OWNDC, CreateWindowExW, DefWindowProcW, DestroyWindow, GetDC, RegisterClassExW, WNDCLASSEXW,
    WS_OVERLAPPED,
};

use super::wide;
use crate::PlatformError;
use crate::gl_check::{GL_REQUIRED, check_context};
use crate::gpu::{Claim, GlContextId};

/// The name of the class of the hidden windows, and their title.
const HIDDEN_CLASS_NAME: &str = "Nadir OpenGL";

/// The most pixel formats [`Extensions::choose_format`] reads.
const MAX_FORMATS: usize = 64;

// ---------------------------------------------------------------------------
// Looking functions up
// ---------------------------------------------------------------------------

/// Returns the GL or WGL function called `name` for the context current on
/// this thread, or null: from the driver, or, for those of OpenGL 1.0 and
/// 1.1, from `opengl32.dll`.
fn proc_address(name: &CStr) -> *const c_void {
    // SAFETY: the name ends with a NUL.
    let found = unsafe { wglGetProcAddress(name.as_ptr()) };
    if is_function(found) {
        return found;
    }
    opengl32_function(name)
}

/// Whether what `wglGetProcAddress` returned is a function. Some drivers
/// return 1, 2, 3 or -1, not null, for one they lack.
fn is_function(address: *const c_void) -> bool {
    !matches!(address.addr(), 0..=3 | usize::MAX)
}

/// Returns the function called `name` that `opengl32.dll` exports, or null.
/// The DLL is one of the program's imports, as `nadir-sys` links it, so it
/// stays loaded until the process exits.
fn opengl32_function(name: &CStr) -> *const c_void {
    let module_name = wide("opengl32.dll");
    // SAFETY: the name ends with a NUL.
    let module = unsafe { GetModuleHandleW(module_name.as_ptr()) };
    if module.is_null() {
        return ptr::null();
    }
    // SAFETY: the module is loaded until the process exits (see above), and
    // the name ends with a NUL.
    unsafe { GetProcAddress(module, name.as_ptr()) }
}

/// The `GL_VERSION` of the context current on this thread, through the
/// `glGetString` of `opengl32.dll`, which every context has.
fn current_version() -> Option<String> {
    let get_string = opengl32_function(c"glGetString");
    if get_string.is_null() {
        return None;
    }
    // SAFETY: the pointer is `glGetString`, whose type this is. It is only
    // converted here.
    let get_string = unsafe { transmute::<*const c_void, PFNGLGETSTRINGPROC>(get_string) };
    // SAFETY: a context is current on this thread (the callers), and every
    // version of GL has `glGetString`.
    let text = unsafe { get_string(GL_VERSION) };
    if text.is_null() {
        return None;
    }
    // SAFETY: GL returned a NUL-terminated string, which lives as long as
    // the context. It is copied here.
    let text = unsafe { CStr::from_ptr(text.cast::<c_char>()) };
    Some(text.to_string_lossy().into_owned())
}

/// The error of a WGL or pixel format call that just failed, with what
/// `GetLastError` says.
fn call_failed(call: &'static str) -> PlatformError {
    PlatformError::GpuCallFailed {
        call,
        error: io::Error::last_os_error().to_string(),
    }
}

// ---------------------------------------------------------------------------
// The hidden window
// ---------------------------------------------------------------------------

/// Whether the class of the hidden windows is registered. It is registered
/// once, and kept until the process exits.
static HIDDEN_CLASS: OnceLock<Result<(), PlatformError>> = OnceLock::new();

/// A window that is never shown, for a context with no window of its own:
/// WGL draws only through a window's device context. It is destroyed when
/// it is dropped, and holds raw pointers, so it stays on its thread.
struct HiddenWindow {
    hwnd: HWND,
    /// The window's own device context: the class has `CS_OWNDC`.
    dc: HDC,
}

impl HiddenWindow {
    fn new() -> Result<Self, PlatformError> {
        // SAFETY: a null name asks for the program itself.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        if instance.is_null() {
            return Err(PlatformError::CallFailed {
                call: "GetModuleHandleW",
            });
        }
        HIDDEN_CLASS
            .get_or_init(|| register_hidden_class(instance))
            .clone()?;
        let name = wide(HIDDEN_CLASS_NAME);
        // SAFETY: the class is registered, and both strings end with a NUL.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                1,
                1,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null_mut(),
            )
        };
        if hwnd.is_null() {
            return Err(PlatformError::CallFailed {
                call: "CreateWindowExW",
            });
        }
        // From here on, dropping `window` destroys it.
        let mut window = Self {
            hwnd,
            dc: ptr::null_mut(),
        };
        window.dc = GetDC(hwnd);
        if window.dc.is_null() {
            return Err(PlatformError::CallFailed { call: "GetDC" });
        }
        Ok(window)
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        // SAFETY: the window is ours, on this thread, which the value never
        // leaves.
        if unsafe { DestroyWindow(self.hwnd) } == FALSE {
            warn!(
                "could not destroy a hidden window: {}",
                io::Error::last_os_error()
            );
        }
    }
}

/// Registers the class of the hidden windows, whose messages all go to
/// `DefWindowProcW`.
fn register_hidden_class(instance: HINSTANCE) -> Result<(), PlatformError> {
    let name = wide(HIDDEN_CLASS_NAME);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_OWNDC,
        lpfnWndProc: Some(DefWindowProcW),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: ptr::null_mut(),
        hCursor: ptr::null_mut(),
        hbrBackground: ptr::null_mut(),
        lpszMenuName: ptr::null(),
        lpszClassName: name.as_ptr(),
        hIconSm: ptr::null_mut(),
    };
    // SAFETY: the struct is filled in, and its name ends with a NUL, which
    // Windows copies. `DefWindowProcW` is callable for as long as the
    // program runs, and from inside itself.
    if unsafe { RegisterClassExW(&raw const class) } == 0 {
        return Err(PlatformError::CallFailed {
            call: "RegisterClassExW",
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Contexts
// ---------------------------------------------------------------------------

/// An OpenGL context of ours, current on this thread from when it is made
/// until it is dropped, which releases and deletes it. It holds a raw
/// pointer, so it stays on its thread.
struct Context {
    handle: HGLRC,
}

impl Context {
    /// Makes a legacy context for `dc`, of whatever version
    /// `opengl32.dll` gives, and makes it current on this thread.
    ///
    /// # Safety
    ///
    /// `dc` is the device context of a window of this thread, with a pixel
    /// format that supports OpenGL, and the window outlives the value. No
    /// other context of ours is current on this thread.
    unsafe fn legacy(dc: HDC) -> Result<Self, PlatformError> {
        // SAFETY: as the caller promises.
        let handle = unsafe { wglCreateContext(dc) };
        if handle.is_null() {
            return Err(call_failed("wglCreateContext"));
        }
        // SAFETY: the context was just made, so it is current on no thread,
        // and only the value deletes it. `dc` is as the caller promises.
        unsafe { Self::adopt(dc, handle) }
    }

    /// Takes a context that was just made, and makes it current on this
    /// thread with `dc`. If that fails, the context is deleted.
    ///
    /// # Safety
    ///
    /// `handle` is a live context that is current on no thread, and that
    /// only the value deletes. `dc` is as for [`Context::legacy`], of the
    /// context's pixel format.
    unsafe fn adopt(dc: HDC, handle: HGLRC) -> Result<Self, PlatformError> {
        // From here on, dropping `context` deletes it.
        let context = Self { handle };
        // SAFETY: as the caller promises.
        if unsafe { wglMakeCurrent(dc, handle) } == FALSE {
            return Err(call_failed("wglMakeCurrent"));
        }
        Ok(context)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: null for both releases the context current on this
        // thread: this one, or none if it never became current.
        if unsafe { wglMakeCurrent(ptr::null_mut(), ptr::null_mut()) } == FALSE {
            warn!(
                "could not release the OpenGL context: {}",
                io::Error::last_os_error()
            );
        }
        // SAFETY: the context was current on this thread only, which the
        // value never leaves, and it was just released. Nothing uses it
        // after this.
        if unsafe { wglDeleteContext(self.handle) } == FALSE {
            warn!(
                "could not destroy an OpenGL context: {}",
                io::Error::last_os_error()
            );
        }
    }
}

/// Whether `wglCreateContextAttribsARB` failed because the driver has no
/// such version or profile. NVIDIA's drivers set high bits of the code too,
/// so only the low 16 are compared.
fn is_version_error(code: Option<i32>) -> bool {
    code.is_some_and(|code| {
        matches!(
            code.cast_unsigned() & 0xFFFF,
            ERROR_INVALID_VERSION_ARB | ERROR_INVALID_PROFILE_ARB
        )
    })
}

// ---------------------------------------------------------------------------
// The extensions
// ---------------------------------------------------------------------------

/// The driver's WGL extensions that a 3.3 core context needs.
struct Extensions {
    create_context_attribs: PFNWGLCREATECONTEXTATTRIBSARBPROC,
    choose_pixel_format: PFNWGLCHOOSEPIXELFORMATARBPROC,
    get_pixel_format_attribiv: PFNWGLGETPIXELFORMATATTRIBIVARBPROC,
    /// Whether a pixel format can be sRGB-capable.
    srgb: bool,
    /// Whether a context can set the swap interval of its window.
    swap_control: bool,
}

/// The extensions, looked up by the first context of the process. A
/// failure is kept too: the driver does not change while the game runs.
static EXTENSIONS: OnceLock<Result<Extensions, PlatformError>> = OnceLock::new();

/// Returns the extensions, looking them up the first time.
fn extensions() -> Result<&'static Extensions, PlatformError> {
    EXTENSIONS
        .get_or_init(load_extensions)
        .as_ref()
        .map_err(Clone::clone)
}

/// Looks the extensions up, through a legacy context in a hidden window,
/// which are both gone when it returns. It makes the legacy context current
/// on this thread meanwhile, so it runs before this thread's context of
/// ours is made.
fn load_extensions() -> Result<Extensions, PlatformError> {
    let window = HiddenWindow::new()?;
    let request = PIXELFORMATDESCRIPTOR {
        nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
        nVersion: 1,
        dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
        iPixelType: PFD_TYPE_RGBA,
        cColorBits: 24,
        iLayerType: PFD_MAIN_PLANE,
        ..PIXELFORMATDESCRIPTOR::default()
    };
    // SAFETY: the request is filled in, and the device context is of a
    // window of this thread.
    let format = unsafe { ChoosePixelFormat(window.dc, &raw const request) };
    if format == 0 {
        return Err(call_failed("ChoosePixelFormat"));
    }
    // SAFETY: as above. The window is new, so it has no pixel format yet.
    if unsafe { SetPixelFormat(window.dc, format, &raw const request) } == FALSE {
        return Err(call_failed("SetPixelFormat"));
    }
    // Dropped before `window`, which outlives it.
    // SAFETY: the device context has a pixel format that supports OpenGL,
    // and this thread has no context of ours yet (see above).
    let _legacy = unsafe { Context::legacy(window.dc) }?;

    let too_old = || PlatformError::GlTooOld {
        found: current_version(),
    };
    let list = proc_address(c"wglGetExtensionsStringARB");
    if list.is_null() {
        return Err(too_old());
    }
    // SAFETY: the pointer is `wglGetExtensionsStringARB`, whose type this
    // is. It is only converted here.
    let list = unsafe { transmute::<*const c_void, PFNWGLGETEXTENSIONSSTRINGARBPROC>(list) };
    // SAFETY: the legacy context is current, with this device context.
    let list = unsafe { list(window.dc) };
    let list = if list.is_null() {
        String::new()
    } else {
        // SAFETY: the driver returned a NUL-terminated string, which it
        // keeps. It is copied here.
        let list = unsafe { CStr::from_ptr(list) };
        list.to_string_lossy().into_owned()
    };
    let required = [
        "WGL_ARB_create_context",
        "WGL_ARB_create_context_profile",
        "WGL_ARB_pixel_format",
    ];
    if !required.iter().all(|name| has_extension(&list, name)) {
        return Err(too_old());
    }
    let create_context_attribs = proc_address(c"wglCreateContextAttribsARB");
    let choose_pixel_format = proc_address(c"wglChoosePixelFormatARB");
    let get_pixel_format_attribiv = proc_address(c"wglGetPixelFormatAttribivARB");
    let functions = [
        create_context_attribs,
        choose_pixel_format,
        get_pixel_format_attribiv,
    ];
    if functions.iter().any(|function| function.is_null()) {
        return Err(too_old());
    }
    let srgb = has_extension(&list, "WGL_ARB_framebuffer_sRGB")
        || has_extension(&list, "WGL_EXT_framebuffer_sRGB");
    let swap_control = has_extension(&list, "WGL_EXT_swap_control");
    debug!("WGL extensions: {list}");
    Ok(Extensions {
        // SAFETY: the pointer is `wglCreateContextAttribsARB`, whose type
        // this is. It is only converted here.
        create_context_attribs: unsafe {
            transmute::<*const c_void, PFNWGLCREATECONTEXTATTRIBSARBPROC>(create_context_attribs)
        },
        // SAFETY: the pointer is `wglChoosePixelFormatARB`, whose type this
        // is. It is only converted here.
        choose_pixel_format: unsafe {
            transmute::<*const c_void, PFNWGLCHOOSEPIXELFORMATARBPROC>(choose_pixel_format)
        },
        // SAFETY: the pointer is `wglGetPixelFormatAttribivARB`, whose type
        // this is. It is only converted here.
        get_pixel_format_attribiv: unsafe {
            transmute::<*const c_void, PFNWGLGETPIXELFORMATATTRIBIVARBPROC>(
                get_pixel_format_attribiv,
            )
        },
        srgb,
        swap_control,
    })
}

/// A pixel format, and its bits of color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FormatRecord {
    number: i32,
    red: i32,
    green: i32,
    blue: i32,
}

/// Returns the number of the first format with exactly 8 bits each of red,
/// green and blue. The driver's order is kept: it puts the best match
/// first.
fn pick(records: &[FormatRecord]) -> Option<i32> {
    records
        .iter()
        .find(|record| (record.red, record.green, record.blue) == (8, 8, 8))
        .map(|record| record.number)
}

impl Extensions {
    /// Returns the number of the pixel format to draw into a window with:
    /// drawn by the GPU, double-buffered, with exactly 8 bits each of red,
    /// green and blue, and sRGB-capable if `srgb`. `None` if the driver has
    /// none.
    ///
    /// # Safety
    ///
    /// `dc` is the device context of a window of this thread.
    unsafe fn choose_format(&self, dc: HDC, srgb: bool) -> Result<Option<i32>, PlatformError> {
        // A name of 0 ends the list, so without `srgb` it ends early.
        let srgb_name = if srgb {
            WGL_FRAMEBUFFER_SRGB_CAPABLE_ARB
        } else {
            0
        };
        let attributes = [
            WGL_DRAW_TO_WINDOW_ARB,
            1,
            WGL_SUPPORT_OPENGL_ARB,
            1,
            WGL_DOUBLE_BUFFER_ARB,
            1,
            WGL_ACCELERATION_ARB,
            WGL_FULL_ACCELERATION_ARB,
            WGL_PIXEL_TYPE_ARB,
            WGL_TYPE_RGBA_ARB,
            WGL_RED_BITS_ARB,
            8,
            WGL_GREEN_BITS_ARB,
            8,
            WGL_BLUE_BITS_ARB,
            8,
            srgb_name,
            1,
            0,
        ];
        let mut formats = [0_i32; MAX_FORMATS];
        let mut count = 0_u32;
        // SAFETY: the device context is as the caller promises, the list
        // ends with 0, there is no list of floats, and the array has room
        // for the `MAX_FORMATS` numbers it is told of.
        let chosen = unsafe {
            (self.choose_pixel_format)(
                dc,
                attributes.as_ptr(),
                ptr::null(),
                MAX_FORMATS as u32,
                formats.as_mut_ptr(),
                &raw mut count,
            )
        };
        if chosen == FALSE {
            return Err(call_failed("wglChoosePixelFormatARB"));
        }
        let count = usize::try_from(count).map_or(0, |count| count.min(MAX_FORMATS));
        let names = [WGL_RED_BITS_ARB, WGL_GREEN_BITS_ARB, WGL_BLUE_BITS_ARB];
        let mut records = Vec::with_capacity(count);
        for &number in &formats[..count] {
            let mut values = [0_i32; 3];
            // SAFETY: as above. The format is one the driver just gave,
            // layer 0 is the main plane, and the arrays hold the 3 names
            // and room for the 3 values.
            let read = unsafe {
                (self.get_pixel_format_attribiv)(
                    dc,
                    number,
                    0,
                    3,
                    names.as_ptr(),
                    values.as_mut_ptr(),
                )
            };
            if read == FALSE {
                return Err(call_failed("wglGetPixelFormatAttribivARB"));
            }
            let [red, green, blue] = values;
            records.push(FormatRecord {
                number,
                red,
                green,
                blue,
            });
        }
        Ok(pick(&records))
    }

    /// Makes an OpenGL 3.3 core context for `dc`, and makes it current on
    /// this thread.
    ///
    /// # Safety
    ///
    /// As for [`Context::legacy`].
    unsafe fn make_context(&self, dc: HDC) -> Result<Context, PlatformError> {
        let attributes = [
            WGL_CONTEXT_MAJOR_VERSION_ARB,
            GL_REQUIRED.0,
            WGL_CONTEXT_MINOR_VERSION_ARB,
            GL_REQUIRED.1,
            WGL_CONTEXT_PROFILE_MASK_ARB,
            WGL_CONTEXT_CORE_PROFILE_BIT_ARB,
            0,
        ];
        // SAFETY: the device context is as the caller promises, there is no
        // context to share objects with, and the list ends with 0.
        let handle =
            unsafe { (self.create_context_attribs)(dc, ptr::null_mut(), attributes.as_ptr()) };
        if handle.is_null() {
            let error = io::Error::last_os_error();
            if is_version_error(error.raw_os_error()) {
                return Err(PlatformError::GlTooOld { found: None });
            }
            return Err(PlatformError::GpuCallFailed {
                call: "wglCreateContextAttribsARB",
                error: error.to_string(),
            });
        }
        // SAFETY: the context was just made, so it is current on no thread,
        // and only the value deletes it. `dc` is as the caller promises.
        unsafe { Context::adopt(dc, handle) }
    }
}

/// Gives the window of `dc` pixel format `number`.
///
/// # Safety
///
/// `dc` is the device context of a window of this thread that has no pixel
/// format yet.
unsafe fn set_pixel_format(dc: HDC, number: i32) -> Result<(), PlatformError> {
    let mut descriptor = PIXELFORMATDESCRIPTOR::default();
    // SAFETY: the device context is as the caller promises, and the struct
    // is valid for writes of its size, which the call is told.
    let described = unsafe {
        DescribePixelFormat(
            dc,
            number,
            size_of::<PIXELFORMATDESCRIPTOR>() as u32,
            &raw mut descriptor,
        )
    };
    if described == 0 {
        return Err(call_failed("DescribePixelFormat"));
    }
    // SAFETY: as above, and the struct was just filled in.
    if unsafe { SetPixelFormat(dc, number, &raw const descriptor) } == FALSE {
        return Err(call_failed("SetPixelFormat"));
    }
    Ok(())
}

/// Whether `name` is one of the extensions in `list`, which are separated by
/// spaces. A name must match whole: `WGL_ARB_create_context` is not in
/// `WGL_ARB_create_context_profile`.
fn has_extension(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace()
        .any(|extension| extension == name)
}

// ---------------------------------------------------------------------------
// Headless
// ---------------------------------------------------------------------------

/// An offscreen OpenGL context: see [`HeadlessGl`](crate::HeadlessGl).
pub(crate) struct Headless {
    // The fields drop in order: the context, its window, then the claim.
    _context: Context,
    /// The window that the context draws with. Nothing draws into it.
    _window: HiddenWindow,
    claim: Claim,
}

impl Headless {
    /// Makes an offscreen 3.3 core context and makes it current on this
    /// thread.
    pub(crate) fn new() -> Result<Self, PlatformError> {
        let claim = Claim::take()?;
        let extensions = extensions()?;
        let window = HiddenWindow::new()?;
        // SAFETY: the device context is of a window of this thread.
        let format = unsafe { extensions.choose_format(window.dc, false) }?
            .ok_or(PlatformError::NoGlConfig)?;
        // SAFETY: as above, and the window is new, so it has no pixel format
        // yet.
        unsafe { set_pixel_format(window.dc, format) }?;
        // SAFETY: the device context has a pixel format that supports
        // OpenGL. The window outlives the context: `context` drops first,
        // here and in the struct. The claim says this thread has no other
        // context of ours.
        let context = unsafe { extensions.make_context(window.dc) }?;
        let headless = Self {
            _context: context,
            _window: window,
            claim,
        };
        let strings = check_context(proc_address)?;
        debug!(
            "made an offscreen OpenGL context: {} on {}",
            strings.version, strings.renderer
        );
        Ok(headless)
    }

    /// Returns the GL function called `name`, or null.
    pub(crate) fn get_proc_address(&self, name: &CStr) -> *const c_void {
        // The context is current on this thread while the value exists.
        proc_address(name)
    }

    /// The id of the context, current while it exists.
    pub(crate) fn id(&self) -> GlContextId {
        self.claim.id()
    }
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// The functions that set and read the swap interval, for the context
/// current on this thread.
struct SwapControl {
    set: PFNWGLSWAPINTERVALEXTPROC,
    get: PFNWGLGETSWAPINTERVALEXTPROC,
}

impl SwapControl {
    /// Looks the functions up, for the context current on this thread.
    fn load() -> Option<Self> {
        let set = proc_address(c"wglSwapIntervalEXT");
        let get = proc_address(c"wglGetSwapIntervalEXT");
        if set.is_null() || get.is_null() {
            return None;
        }
        Some(Self {
            // SAFETY: the pointer is `wglSwapIntervalEXT`, whose type this
            // is. It is only converted here.
            set: unsafe { transmute::<*const c_void, PFNWGLSWAPINTERVALEXTPROC>(set) },
            // SAFETY: the pointer is `wglGetSwapIntervalEXT`, whose type
            // this is. It is only converted here.
            get: unsafe { transmute::<*const c_void, PFNWGLGETSWAPINTERVALEXTPROC>(get) },
        })
    }
}

/// The OpenGL context of a window. It is current on the window's thread
/// from [`WindowGl::new`] until it is dropped, which must come before the
/// window is destroyed.
pub(super) struct WindowGl {
    /// The window's own device context: the class has `CS_OWNDC`.
    dc: HDC,
    swap: Option<SwapControl>,
    // The fields drop in order: the context, then the claim.
    _context: Context,
    claim: Claim,
}

impl WindowGl {
    /// Takes this thread's claim, gives the window its pixel format, makes
    /// its 3.3 core context current on this thread, checks it, and sets the
    /// swap interval to 1 with `vsync` and to 0 without.
    ///
    /// # Safety
    ///
    /// `hwnd` is a window of this thread whose class has `CS_OWNDC`, which
    /// has no pixel format yet, and which is destroyed only after this value
    /// is dropped.
    pub(super) unsafe fn new(hwnd: HWND, vsync: bool) -> Result<Self, PlatformError> {
        let claim = Claim::take()?;
        let extensions = extensions()?;
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err(PlatformError::CallFailed { call: "GetDC" });
        }
        // ADR-0013: blend in linear space, which needs an sRGB framebuffer.
        let mut colorspace = "linear";
        let mut format = None;
        if extensions.srgb {
            // SAFETY: the device context is of a window of this thread (the
            // caller).
            format = unsafe { extensions.choose_format(dc, true) }?;
            if format.is_some() {
                colorspace = "sRGB";
            } else {
                warn!("the driver has no sRGB pixel format for the window, so it is linear");
            }
        } else {
            warn!("the driver cannot make an sRGB window, so it is linear");
        }
        let format = match format {
            Some(format) => format,
            None => {
                // SAFETY: as above.
                unsafe { extensions.choose_format(dc, false) }?.ok_or(PlatformError::NoGlConfig)?
            }
        };
        // SAFETY: as above, and the window has no pixel format yet (the
        // caller).
        unsafe { set_pixel_format(dc, format) }?;
        // SAFETY: the device context has a pixel format that supports
        // OpenGL, the window outlives the context (the caller), and the claim
        // says this thread has no other context of ours.
        let context = unsafe { extensions.make_context(dc) }?;
        let strings = check_context(proc_address)?;
        let swap = if extensions.swap_control {
            SwapControl::load()
        } else {
            None
        };
        let gl = Self {
            dc,
            swap,
            _context: context,
            claim,
        };
        let interval = i32::from(vsync);
        if !gl.set_swap_interval(interval) {
            warn!("the driver cannot set the swap interval to {interval}");
        }
        info!(
            "OpenGL {} on {}: pixel format {format}, {colorspace} window",
            strings.version, strings.renderer
        );
        Ok(gl)
    }

    /// Returns the GL function called `name`, or null.
    pub(super) fn get_proc_address(&self, name: &CStr) -> *const c_void {
        // The context is current on this thread while the value exists.
        proc_address(name)
    }

    /// The id of the context, current while it exists.
    pub(super) fn id(&self) -> GlContextId {
        self.claim.id()
    }

    /// Shows the back buffer.
    pub(super) fn swap_buffers(&self) -> Result<(), PlatformError> {
        // SAFETY: the device context is the window's, double-buffered, and
        // the window exists while the value does (see `new`), on this
        // thread, which the value never leaves.
        if unsafe { SwapBuffers(self.dc) } == FALSE {
            return Err(call_failed("SwapBuffers"));
        }
        Ok(())
    }

    /// Sets the swap interval: see
    /// [`GlContext::set_swap_interval`](crate::GlContext::set_swap_interval).
    /// A driver that takes the interval but keeps another is given the old
    /// one back.
    pub(super) fn set_swap_interval(&self, interval: i32) -> bool {
        // A negative interval asks for adaptive vsync, which is not offered.
        if interval < 0 {
            return false;
        }
        let Some(swap) = &self.swap else {
            return false;
        };
        // In what follows, the context is current on this thread (see
        // `get_proc_address`), and the functions act on it.
        // SAFETY: as above.
        let previous = unsafe { (swap.get)() };
        // SAFETY: as above.
        if unsafe { (swap.set)(interval) } == FALSE {
            return false;
        }
        // SAFETY: as above.
        if unsafe { (swap.get)() } == interval {
            return true;
        }
        // Nothing is left to do if putting the old one back fails too.
        // SAFETY: as above.
        unsafe { (swap.set)(previous) };
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(number: i32, bits: i32) -> FormatRecord {
        FormatRecord {
            number,
            red: bits,
            green: bits,
            blue: bits,
        }
    }

    #[test]
    fn the_first_8_bit_format_is_picked() {
        assert_eq!(pick(&[record(7, 10), record(3, 8), record(5, 8)]), Some(3));
        let mixed = FormatRecord {
            number: 9,
            red: 8,
            green: 8,
            blue: 10,
        };
        assert_eq!(pick(&[mixed, record(4, 8)]), Some(4));
        assert_eq!(pick(&[record(1, 10), mixed]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn small_addresses_and_minus_one_are_not_functions() {
        for address in [0, 1, 2, 3, usize::MAX] {
            assert!(!is_function(ptr::without_provenance(address)), "{address}");
        }
        assert!(is_function(ptr::without_provenance(4)));
        assert!(is_function(ptr::without_provenance(0x7FF8_1234_5678)));
    }

    #[test]
    fn a_version_or_profile_error_is_told_by_its_low_16_bits() {
        assert!(is_version_error(Some(0x2095)));
        assert!(is_version_error(Some(0x2096)));
        // NVIDIA's codes.
        assert!(is_version_error(Some(0xC007_2095_u32.cast_signed())));
        assert!(is_version_error(Some(0xC007_2096_u32.cast_signed())));
        assert!(!is_version_error(Some(0x2094)));
        assert!(!is_version_error(Some(0)));
        assert!(!is_version_error(None));
    }

    #[test]
    fn an_extension_matches_only_whole() {
        let list = "WGL_ARB_create_context_profile WGL_EXT_swap_control ";
        assert!(has_extension(list, "WGL_ARB_create_context_profile"));
        assert!(has_extension(list, "WGL_EXT_swap_control"));
        assert!(!has_extension(list, "WGL_ARB_create_context"));
        assert!(!has_extension("", "WGL_EXT_swap_control"));
    }
}
