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

//! WGL, the Windows API for OpenGL contexts (`opengl32.dll`), and the WGL
//! extensions that make a 3.3 core context.
//!
//! Sources: `wingdi.h` of the Windows SDK for the functions of
//! `opengl32.dll`, and `wglext.h` of the Khronos OpenGL registry (version
//! 20260126) for the extensions, with the extensions' specifications:
//! `WGL_ARB_create_context`, `WGL_ARB_create_context_profile`,
//! `WGL_ARB_pixel_format`, `WGL_ARB_framebuffer_sRGB`,
//! `WGL_ARB_extensions_string` and `WGL_EXT_swap_control`. Each item names
//! its header and quotes the declaration there.
//!
//! # The extensions
//!
//! `opengl32.dll` itself makes only OpenGL 1.1 contexts. A context of a
//! later version, and a pixel format chosen by its attributes, come from
//! the graphics driver's extensions, which are not linked: each one is
//! looked up with [`wglGetProcAddress`] while a context is current, and
//! cast to its type here. The types keep the names of the header's
//! typedefs: `wglCreateContextAttribsARB` is called through a
//! [`PFNWGLCREATECONTEXTATTRIBSARBPROC`].
//!
//! `wglext.h` is not part of the Windows SDK, so the values of its
//! constants were not checked by a C program as `types` describes; they
//! are the header's, as the registry gives them.
//!
//! # Constants
//!
//! An attribute of a list ends with 0, and is an `int`, as the lists that
//! take them are `const int *`.

// The types, constants and functions keep the names their headers give them,
// so that each one can be compared with its header.
#![allow(non_camel_case_types, non_snake_case)]

use core::ffi::c_char;

use super::types::{BOOL, HDC, HGLRC, LPCSTR, PROC};

// ---------------------------------------------------------------------------
// WGL_ARB_create_context and WGL_ARB_create_context_profile
// ---------------------------------------------------------------------------

/// The major version of OpenGL to make a context of.
/// `wglext.h`: `#define WGL_CONTEXT_MAJOR_VERSION_ARB 0x2091`
pub const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;

/// The minor version of OpenGL to make a context of.
/// `wglext.h`: `#define WGL_CONTEXT_MINOR_VERSION_ARB 0x2092`
pub const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;

/// The profile to make a context of: [`WGL_CONTEXT_CORE_PROFILE_BIT_ARB`].
/// `wglext.h`: `#define WGL_CONTEXT_PROFILE_MASK_ARB 0x9126`
pub const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;

/// The core profile, without what OpenGL 3.2 deprecated.
/// `wglext.h`: `#define WGL_CONTEXT_CORE_PROFILE_BIT_ARB 0x00000001`
pub const WGL_CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x0000_0001;

/// The error `wglCreateContextAttribsARB` sets when the driver has no such
/// version. The low 16 bits of `GetLastError`: NVIDIA's drivers set the
/// high ones too. `wglext.h`: `#define ERROR_INVALID_VERSION_ARB 0x2095`
pub const ERROR_INVALID_VERSION_ARB: u32 = 0x2095;

/// The error `wglCreateContextAttribsARB` sets when the driver has no such
/// profile, as [`ERROR_INVALID_VERSION_ARB`] is set.
/// `wglext.h`: `#define ERROR_INVALID_PROFILE_ARB 0x2096`
pub const ERROR_INVALID_PROFILE_ARB: u32 = 0x2096;

/// Makes an OpenGL context of the version and profile that `attribList`
/// asks for, which ends with 0. Returns null on failure, with the reason in
/// `GetLastError`. The context is deleted with [`wglDeleteContext`].
/// `wglext.h`: `typedef HGLRC (WINAPI * PFNWGLCREATECONTEXTATTRIBSARBPROC)
/// (HDC hDC, HGLRC hShareContext, const int *attribList);`
pub type PFNWGLCREATECONTEXTATTRIBSARBPROC =
    unsafe extern "system" fn(hDC: HDC, hShareContext: HGLRC, attribList: *const i32) -> HGLRC;

// ---------------------------------------------------------------------------
// WGL_ARB_pixel_format and WGL_ARB_framebuffer_sRGB
// ---------------------------------------------------------------------------

/// An attribute of a pixel format: it can draw into a window.
/// `wglext.h`: `#define WGL_DRAW_TO_WINDOW_ARB 0x2001`
pub const WGL_DRAW_TO_WINDOW_ARB: i32 = 0x2001;

/// An attribute of a pixel format: whether the GPU draws it,
/// [`WGL_FULL_ACCELERATION_ARB`], or the processor.
/// `wglext.h`: `#define WGL_ACCELERATION_ARB 0x2003`
pub const WGL_ACCELERATION_ARB: i32 = 0x2003;

/// An attribute of a pixel format: OpenGL can draw with it.
/// `wglext.h`: `#define WGL_SUPPORT_OPENGL_ARB 0x2010`
pub const WGL_SUPPORT_OPENGL_ARB: i32 = 0x2010;

/// An attribute of a pixel format: it has a front and a back buffer.
/// `wglext.h`: `#define WGL_DOUBLE_BUFFER_ARB 0x2011`
pub const WGL_DOUBLE_BUFFER_ARB: i32 = 0x2011;

/// An attribute of a pixel format: [`WGL_TYPE_RGBA_ARB`], or a color index.
/// `wglext.h`: `#define WGL_PIXEL_TYPE_ARB 0x2013`
pub const WGL_PIXEL_TYPE_ARB: i32 = 0x2013;

/// An attribute of a pixel format: its bits of red.
/// `wglext.h`: `#define WGL_RED_BITS_ARB 0x2015`
pub const WGL_RED_BITS_ARB: i32 = 0x2015;

/// An attribute of a pixel format: its bits of green.
/// `wglext.h`: `#define WGL_GREEN_BITS_ARB 0x2017`
pub const WGL_GREEN_BITS_ARB: i32 = 0x2017;

/// An attribute of a pixel format: its bits of blue.
/// `wglext.h`: `#define WGL_BLUE_BITS_ARB 0x2019`
pub const WGL_BLUE_BITS_ARB: i32 = 0x2019;

/// The value of [`WGL_ACCELERATION_ARB`] for a format that the GPU draws.
/// `wglext.h`: `#define WGL_FULL_ACCELERATION_ARB 0x2027`
pub const WGL_FULL_ACCELERATION_ARB: i32 = 0x2027;

/// The value of [`WGL_PIXEL_TYPE_ARB`] for red, green, blue and alpha.
/// `wglext.h`: `#define WGL_TYPE_RGBA_ARB 0x202B`
pub const WGL_TYPE_RGBA_ARB: i32 = 0x202B;

/// An attribute of a pixel format: OpenGL can convert what it writes to
/// sRGB, with `GL_FRAMEBUFFER_SRGB` on.
/// `wglext.h`: `#define WGL_FRAMEBUFFER_SRGB_CAPABLE_ARB 0x20A9`
pub const WGL_FRAMEBUFFER_SRGB_CAPABLE_ARB: i32 = 0x20A9;

/// Writes the numbers of the pixel formats of the device context that have
/// the attributes asked for, best first, to `piFormats`, at most
/// `nMaxFormats` of them, and how many it wrote to `nNumFormats`. Each list
/// of attributes is pairs of a name and a value, and ends with 0; either
/// may be null. Returns `FALSE` on failure.
/// `wglext.h`: `typedef BOOL (WINAPI * PFNWGLCHOOSEPIXELFORMATARBPROC) (HDC
/// hdc, const int *piAttribIList, const FLOAT *pfAttribFList, UINT
/// nMaxFormats, int *piFormats, UINT *nNumFormats);`
pub type PFNWGLCHOOSEPIXELFORMATARBPROC = unsafe extern "system" fn(
    hdc: HDC,
    piAttribIList: *const i32,
    pfAttribFList: *const f32,
    nMaxFormats: u32,
    piFormats: *mut i32,
    nNumFormats: *mut u32,
) -> BOOL;

/// Writes the values of `nAttributes` attributes of pixel format
/// `iPixelFormat`, named in `piAttributes`, to `piValues`. Returns `FALSE`
/// on failure.
/// `wglext.h`: `typedef BOOL (WINAPI * PFNWGLGETPIXELFORMATATTRIBIVARBPROC)
/// (HDC hdc, int iPixelFormat, int iLayerPlane, UINT nAttributes, const int
/// *piAttributes, int *piValues);`
pub type PFNWGLGETPIXELFORMATATTRIBIVARBPROC = unsafe extern "system" fn(
    hdc: HDC,
    iPixelFormat: i32,
    iLayerPlane: i32,
    nAttributes: u32,
    piAttributes: *const i32,
    piValues: *mut i32,
) -> BOOL;

// ---------------------------------------------------------------------------
// WGL_ARB_extensions_string and WGL_EXT_swap_control
// ---------------------------------------------------------------------------

/// Returns the WGL extensions of the device context's driver, separated by
/// spaces and ending with a NUL, or null on failure. The driver owns the
/// string.
/// `wglext.h`: `typedef const char *(WINAPI *
/// PFNWGLGETEXTENSIONSSTRINGARBPROC) (HDC hdc);`
pub type PFNWGLGETEXTENSIONSSTRINGARBPROC = unsafe extern "system" fn(hdc: HDC) -> *const c_char;

/// Sets how many refreshes of the display a swap of the current context's
/// window waits for. Returns `FALSE` on failure.
/// `wglext.h`: `typedef BOOL (WINAPI * PFNWGLSWAPINTERVALEXTPROC) (int
/// interval);`
pub type PFNWGLSWAPINTERVALEXTPROC = unsafe extern "system" fn(interval: i32) -> BOOL;

/// Returns the swap interval of the current context's window.
/// `wglext.h`: `typedef int (WINAPI * PFNWGLGETSWAPINTERVALEXTPROC)
/// (void);`
pub type PFNWGLGETSWAPINTERVALEXTPROC = unsafe extern "system" fn() -> i32;

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

#[link(name = "opengl32")]
unsafe extern "system" {
    /// Makes an OpenGL context for a device context, of the version that
    /// `opengl32.dll` or the driver chooses, often a compatibility profile.
    /// Returns null on failure. The context is deleted with
    /// [`wglDeleteContext`]. `wingdi.h`: `HGLRC wglCreateContext(HDC);`
    ///
    /// # Safety
    ///
    /// `hdc` is a device context with a pixel format that supports OpenGL,
    /// used from the thread that owns its window.
    pub fn wglCreateContext(hdc: HDC) -> HGLRC;

    /// Deletes an OpenGL context. Returns `FALSE` on failure.
    /// `wingdi.h`: `BOOL wglDeleteContext(HGLRC);`
    ///
    /// # Safety
    ///
    /// The context is not current on any thread, and nothing uses it again.
    pub fn wglDeleteContext(context: HGLRC) -> BOOL;

    /// Returns the address of the OpenGL or WGL function called `name`, for
    /// the context current on this thread, or null. Some drivers return 1,
    /// 2, 3 or -1 for a function they lack, and none of the functions of
    /// OpenGL 1.1 come from here: they are exports of `opengl32.dll`.
    /// `wingdi.h`: `PROC wglGetProcAddress(LPCSTR);`
    ///
    /// # Safety
    ///
    /// `name` ends with a NUL.
    pub fn wglGetProcAddress(name: LPCSTR) -> PROC;

    /// Makes `context` current on this thread, drawing into `hdc`, and
    /// releases the context that was current here. Null for both releases
    /// the current context only. Returns `FALSE` on failure.
    /// `wingdi.h`: `BOOL wglMakeCurrent(HDC, HGLRC);`
    ///
    /// # Safety
    ///
    /// Both are null, or `context` is a live context that is current on no
    /// other thread and `hdc` a device context of its pixel format, used
    /// from the thread that owns its window.
    pub fn wglMakeCurrent(hdc: HDC, context: HGLRC) -> BOOL;
}
