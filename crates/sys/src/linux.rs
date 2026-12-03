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

//! Declarations for Linux: the C library and the libraries we load while the
//! program runs.

pub mod alsa;
pub mod egl;
pub mod evdev;
pub mod libc;
pub mod x11;

/// The system libraries that the tables' tests open, to check each table
/// against the library installed on this machine.
#[cfg(test)]
mod installed {
    use core::ffi::{CStr, c_void};

    use super::libc::{RTLD_LOCAL, RTLD_NOW, dlopen, dlsym};
    use crate::dynlib::Library;

    /// A system library whose table the tests check, each one sound to load
    /// into any process.
    #[derive(Clone, Copy, Debug)]
    pub(super) enum System {
        /// Xlib.
        Xlib,
        /// The EGL loader.
        Egl,
        /// alsa-lib.
        Asound,
    }

    impl System {
        /// The name `dlopen` looks for, with the major version of the
        /// library's binary interface, as the platform loads it.
        const fn file_name(self) -> &'static CStr {
            match self {
                Self::Xlib => c"libX11.so.6",
                Self::Egl => c"libEGL.so.1",
                Self::Asound => c"libasound.so.2",
            }
        }
    }

    /// A system library opened with `dlopen`, and never closed.
    pub(super) struct Opened(*mut c_void);

    impl Opened {
        /// Opens `library`, or returns `None` if this machine does not have
        /// it.
        pub(super) fn system(library: System) -> Option<Self> {
            // SAFETY: the name is a C string, and every `System` library is
            // sound to load into any process.
            let handle = unsafe { dlopen(library.file_name().as_ptr(), RTLD_NOW | RTLD_LOCAL) };
            (!handle.is_null()).then_some(Self(handle))
        }
    }

    impl Library for Opened {
        fn symbol(&self, name: &CStr) -> *const c_void {
            // SAFETY: the handle came from `dlopen` and is never closed, and
            // the name is a C string.
            unsafe { dlsym(self.0, name.as_ptr()) }
        }
    }
}
