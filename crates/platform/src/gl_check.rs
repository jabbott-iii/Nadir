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

//! Checks that a new OpenGL context is what the engine needs: version 3.3
//! or later, with the core profile. Every backend that makes contexts, EGL
//! on Linux and WGL on Windows, runs this check before it hands one out.

use core::ffi::{CStr, c_char, c_void};

use nadir_sys::gl::{
    GL_CONTEXT_CORE_PROFILE_BIT, GL_CONTEXT_PROFILE_MASK, GL_MAJOR_VERSION, GL_MINOR_VERSION,
    GL_RENDERER, GL_VERSION, GLenum, GLint, PFNGLGETINTEGERVPROC, PFNGLGETSTRINGPROC,
};

use crate::PlatformError;

/// The OpenGL version we ask for, with the core profile.
pub(crate) const GL_REQUIRED: (GLint, GLint) = (3, 3);

/// What a new context says it is.
pub(crate) struct GlStrings {
    pub(crate) version: String,
    pub(crate) renderer: String,
}

/// Checks that the context current on this thread is OpenGL 3.3 or later
/// with the core profile, and returns its version and renderer.
pub(crate) fn check_context(
    lookup: impl Fn(&CStr) -> *const c_void,
) -> Result<GlStrings, PlatformError> {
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

#[cfg(test)]
pub(crate) mod gl_test {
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
    pub(crate) fn check_context_and_draw(gl: &dyn GlContext) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}

/// The tests of every system's offscreen context.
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
    use crate::{GlContext, HeadlessGl, PlatformError, create_headless_gl};

    /// Names a part of the renderer, such as `llvmpipe`, that the context
    /// must have. Unset or empty, any renderer will do.
    const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

    /// An offscreen context, or `None` where the driver has no OpenGL 3.3
    /// core and no renderer is asked for, as on the hosted Windows runners
    /// of CI, whose only OpenGL is GDI Generic 1.1. The test then has
    /// nothing to check, and passes. Any other failure fails it.
    fn headless() -> Option<HeadlessGl> {
        let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
        match create_headless_gl() {
            Ok(gl) => Some(gl),
            Err(PlatformError::GlTooOld { found }) if expected.is_empty() => {
                info!("no OpenGL 3.3 core context, so the test checks nothing: {found:?}");
                None
            }
            Err(error) => panic!("no offscreen OpenGL context: {error}"),
        }
    }

    #[test]
    fn a_headless_context_is_opengl_3_3_core_and_draws() {
        let Some(gl) = headless() else { return };
        let renderer = check_context_and_draw(&gl);
        info!("the headless OpenGL renderer is {renderer}");
        let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
        assert!(
            renderer.contains(&expected),
            "the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`. On \
             Linux with libglvnd, Mesa can be chosen with \
             __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json"
        );
    }

    #[test]
    fn a_headless_context_has_no_default_framebuffer() {
        let Some(gl) = headless() else { return };
        assert_eq!(gl.swap_buffers(), Ok(()));
        assert!(!gl.set_swap_interval(0));
        assert!(!gl.set_swap_interval(1));
        assert_eq!(gl.drawable_size(), UVec2::ZERO);
    }

    #[test]
    fn a_headless_context_waits_for_its_work() {
        let Some(gl) = headless() else { return };
        // With nothing sent yet, and after a drawing.
        assert_eq!(gl.finish(), Ok(()));
        check_context_and_draw(&gl);
        assert_eq!(gl.finish(), Ok(()));
    }

    #[test]
    fn a_headless_context_finds_gl_functions_only() {
        let Some(gl) = headless() else { return };
        assert!(!gl.get_proc_address(c"glGetString").is_null());
        // libglvnd gives a stub for any name that starts with `gl`, so the
        // name that is missing is not one.
        assert!(gl.get_proc_address(c"nadirNoSuchFunction").is_null());
    }

    #[test]
    fn a_headless_context_has_an_id_that_is_current_while_it_exists() {
        let Some(gl) = headless() else { return };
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
        let Some(first) = headless() else { return };
        assert_eq!(
            create_headless_gl().err(),
            Some(PlatformError::GlContextExists)
        );
        drop(first);
        let second = create_headless_gl().unwrap();
        check_context_and_draw(&second);
    }

    /// Whether the log shows that a context could not be released or
    /// destroyed. On Linux, that happens to the other contexts if a drop
    /// ends the EGL display they share.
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
    fn dropping_a_headless_context_leaves_the_others_working() {
        if headless().is_none() {
            return;
        }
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
        if headless().is_none() {
            return;
        }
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
