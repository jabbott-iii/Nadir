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

//! The graphics device interface: the system's brushes, and the pixel
//! formats and buffer swaps of OpenGL windows (`gdi32.dll`).
//!
//! Source: `wingdi.h` of the Windows SDK. Each item names its header and
//! quotes the declaration there.
//!
//! # Layouts
//!
//! The struct's size, alignment and offsets are those the header gives on
//! every Windows target: `WORD` is 2 bytes, `DWORD` 4 and `BYTE` 1. They
//! were checked against SDK 10.0.26100.0 with MSVC, as `types` says.

// The types, fields and functions keep the names their headers give them, so
// that each one can be compared with its header.
#![allow(non_camel_case_types, non_snake_case)]

use core::mem::offset_of;

use super::types::{BOOL, HDC, HGDIOBJ};

/// A stock brush that paints black, for [`GetStockObject`].
/// `wingdi.h`: `#define BLACK_BRUSH 4`
pub const BLACK_BRUSH: i32 = 4;

// ---------------------------------------------------------------------------
// Pixel formats
// ---------------------------------------------------------------------------

/// What a pixel format of a device context holds: its color, depth and
/// stencil bits, and whether OpenGL can draw with it. [`ChoosePixelFormat`]
/// takes one as a request, and [`DescribePixelFormat`] fills one in.
/// `wingdi.h`: `typedef struct tagPIXELFORMATDESCRIPTOR { WORD nSize; WORD
/// nVersion; DWORD dwFlags; BYTE iPixelType; BYTE cColorBits; BYTE
/// cRedBits; BYTE cRedShift; BYTE cGreenBits; BYTE cGreenShift; BYTE
/// cBlueBits; BYTE cBlueShift; BYTE cAlphaBits; BYTE cAlphaShift; BYTE
/// cAccumBits; BYTE cAccumRedBits; BYTE cAccumGreenBits; BYTE
/// cAccumBlueBits; BYTE cAccumAlphaBits; BYTE cDepthBits; BYTE
/// cStencilBits; BYTE cAuxBuffers; BYTE iLayerType; BYTE bReserved; DWORD
/// dwLayerMask; DWORD dwVisibleMask; DWORD dwDamageMask; }
/// PIXELFORMATDESCRIPTOR;`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PIXELFORMATDESCRIPTOR {
    /// The size of this struct, in bytes: 40.
    pub nSize: u16,
    /// The version of this struct: 1.
    pub nVersion: u16,
    /// The `PFD_*` flags.
    pub dwFlags: u32,
    /// [`PFD_TYPE_RGBA`], or a color index.
    pub iPixelType: u8,
    /// Bits of color in a pixel, without alpha.
    pub cColorBits: u8,
    /// Bits of red.
    pub cRedBits: u8,
    /// Where the red bits start.
    pub cRedShift: u8,
    /// Bits of green.
    pub cGreenBits: u8,
    /// Where the green bits start.
    pub cGreenShift: u8,
    /// Bits of blue.
    pub cBlueBits: u8,
    /// Where the blue bits start.
    pub cBlueShift: u8,
    /// Bits of alpha.
    pub cAlphaBits: u8,
    /// Where the alpha bits start.
    pub cAlphaShift: u8,
    /// Bits of the accumulation buffer.
    pub cAccumBits: u8,
    /// Bits of red in the accumulation buffer.
    pub cAccumRedBits: u8,
    /// Bits of green in the accumulation buffer.
    pub cAccumGreenBits: u8,
    /// Bits of blue in the accumulation buffer.
    pub cAccumBlueBits: u8,
    /// Bits of alpha in the accumulation buffer.
    pub cAccumAlphaBits: u8,
    /// Bits of the depth buffer.
    pub cDepthBits: u8,
    /// Bits of the stencil buffer.
    pub cStencilBits: u8,
    /// How many auxiliary buffers there are.
    pub cAuxBuffers: u8,
    /// No longer used: [`PFD_MAIN_PLANE`].
    pub iLayerType: u8,
    /// How many overlay and underlay planes there are.
    pub bReserved: u8,
    /// No longer used.
    pub dwLayerMask: u32,
    /// The color of an underlay plane that is transparent.
    pub dwVisibleMask: u32,
    /// No longer used.
    pub dwDamageMask: u32,
}

const _: () = assert!(size_of::<PIXELFORMATDESCRIPTOR>() == 40);
const _: () = assert!(align_of::<PIXELFORMATDESCRIPTOR>() == 4);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, dwFlags) == 4);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, iPixelType) == 8);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, cColorBits) == 9);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, cDepthBits) == 23);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, iLayerType) == 26);
const _: () = assert!(offset_of!(PIXELFORMATDESCRIPTOR, dwLayerMask) == 28);

/// A pixel of red, green, blue and alpha, not an index into a palette.
/// `wingdi.h`: `#define PFD_TYPE_RGBA 0`
pub const PFD_TYPE_RGBA: u8 = 0;

/// The main plane, for the no longer used `iLayerType`.
/// `wingdi.h`: `#define PFD_MAIN_PLANE 0`
pub const PFD_MAIN_PLANE: u8 = 0;

/// A flag: a front and a back buffer, which [`SwapBuffers`] exchanges.
/// `wingdi.h`: `#define PFD_DOUBLEBUFFER 0x00000001`
pub const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;

/// A flag: can draw into a window. `wingdi.h`: `#define PFD_DRAW_TO_WINDOW
/// 0x00000004`
pub const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;

/// A flag: OpenGL can draw with it. `wingdi.h`: `#define PFD_SUPPORT_OPENGL
/// 0x00000020`
pub const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

#[link(name = "gdi32")]
unsafe extern "system" {
    /// Returns one of the system's stock pens, brushes or fonts, or null on
    /// failure. The system owns it: nobody frees it.
    /// `wingdi.h`: `HGDIOBJ GetStockObject(int i)`
    pub safe fn GetStockObject(i: i32) -> HGDIOBJ;

    /// Returns the number, from 1, of the pixel format of the device context
    /// that comes closest to the request, or 0 on failure.
    /// `wingdi.h`: `int ChoosePixelFormat(HDC hdc, CONST
    /// PIXELFORMATDESCRIPTOR *ppfd)`
    ///
    /// # Safety
    ///
    /// `ppfd` points to a filled-in struct. `hdc` is a device context, used
    /// from the thread that owns its window.
    pub fn ChoosePixelFormat(hdc: HDC, ppfd: *const PIXELFORMATDESCRIPTOR) -> i32;

    /// Fills in `ppfd` with what pixel format `iPixelFormat` of the device
    /// context holds. Returns the number of pixel formats the context has,
    /// or 0 on failure.
    /// `wingdi.h`: `int DescribePixelFormat(HDC hdc, int iPixelFormat, UINT
    /// nBytes, LPPIXELFORMATDESCRIPTOR ppfd)`
    ///
    /// # Safety
    ///
    /// `ppfd` is null, or valid for writes of `nBytes` bytes. `hdc` is a
    /// device context, used from the thread that owns its window.
    pub fn DescribePixelFormat(
        hdc: HDC,
        iPixelFormat: i32,
        nBytes: u32,
        ppfd: *mut PIXELFORMATDESCRIPTOR,
    ) -> i32;

    /// Gives the window of a device context its pixel format, which it then
    /// keeps until it is destroyed: a second call for the same window
    /// fails. Returns `FALSE` on failure.
    /// `wingdi.h`: `BOOL SetPixelFormat(HDC hdc, int format, CONST
    /// PIXELFORMATDESCRIPTOR *ppfd)`
    ///
    /// # Safety
    ///
    /// `ppfd` points to a filled-in struct, which only a metafile records.
    /// `hdc` is a device context, used from the thread that owns its window.
    pub fn SetPixelFormat(hdc: HDC, format: i32, ppfd: *const PIXELFORMATDESCRIPTOR) -> BOOL;

    /// Shows the back buffer of a double-buffered device context, through
    /// the OpenGL context current on this thread. Returns `FALSE` on
    /// failure. `wingdi.h`: `BOOL SwapBuffers(HDC)`
    ///
    /// # Safety
    ///
    /// `hdc` is a device context with a double-buffered pixel format, whose
    /// window still exists, used from the thread that owns the window.
    pub fn SwapBuffers(hdc: HDC) -> BOOL;
}
