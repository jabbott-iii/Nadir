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

//! The offscreen device of the unit tests that draw, which skip or fail as
//! the headless tests in `tests/headless` do (ADR-0091): one helper, so that
//! no test module decides it differently.

use std::env;

use nadir_gfx::{Device, GfxError};

/// Names a part of the renderer, such as `llvmpipe`, that the context must
/// have. Unset or empty, any renderer will do.
const EXPECT_RENDERER: &str = "NADIR_EXPECT_GL_RENDERER";

/// Whether `error` says that the driver has no OpenGL 3.3 core context, as
/// on CI's Windows runners, whose driver gives OpenGL 1.1. Render cannot
/// name `nadir_platform::PlatformError`, as `cargo xtask layers` keeps
/// `nadir-platform` out of its dependencies, dev ones included, so the
/// variant is told by its name.
fn no_gl_3_3(error: &GfxError) -> bool {
    matches!(
        error,
        GfxError::OffscreenContext(platform) if format!("{platform:?}").starts_with("GlTooOld")
    )
}

/// A device on an offscreen context, or `None` where there is none, because
/// the system cannot make one yet or the driver has no OpenGL 3.3 core, and
/// no renderer is asked for. Any other failure fails the test.
pub(crate) fn device() -> Option<Device> {
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    match Device::new_headless() {
        Ok(device) => {
            let renderer = &device.caps().renderer;
            assert!(
                renderer.contains(&expected),
                "the renderer is `{renderer}`, not `{expected}`"
            );
            Some(device)
        }
        Err(GfxError::NoOffscreenContext) if expected.is_empty() => None,
        Err(error) if no_gl_3_3(&error) && expected.is_empty() => None,
        Err(error) => panic!("no headless device: {error}"),
    }
}
