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

//! A load storm: 1,000 images asked for in one frame, made over the frames
//! that follow (roadmap M5.3). This test checks that each one loads, and
//! times nothing: how long the storm holds a frame up is the benchmark
//! `asset_storm_1k`'s to check (`cargo xtask bench asset_storm`, ADR-0133).

use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use nadir_assets::{
    Asset, AssetError, AssetServer, DecodeCtx, FinalizeCtx, Handle, LoadState, OnFailure,
};
use nadir_codec::qoi::{self, Channels, ColorSpace, Header, Image};

const ASSETS: usize = 1000;
/// Each image's width and height.
const SIDE: u32 = 64;
/// What else a frame does, in the test's place.
const FRAME: Duration = Duration::from_millis(1);

/// An image, made on the main thread from its decoded pixels, as a
/// texture is uploaded.
struct Picture {
    checksum: u64,
}

impl Asset for Picture {
    type Decoded = Image;
    const EXTENSIONS: &'static [&'static str] = &["qoi"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<Image, AssetError> {
        qoi::decode(bytes, ctx.limits()).map_err(AssetError::Decode)
    }

    fn finalize(image: Image, _: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        // A pass over the pixels, as an upload copies them.
        let checksum = image.pixels.iter().map(|&byte| u64::from(byte)).sum();
        Ok(Self { checksum })
    }
}

/// Image `index`'s pixels, different from the others'.
fn pixels(index: usize) -> Vec<u8> {
    (0..SIDE * SIDE)
        .flat_map(|i| {
            let value = (i as usize * 7 + index) as u8;
            [value, value ^ 0x55, index as u8, 255]
        })
        .collect()
}

fn checksum(pixels: &[u8]) -> u64 {
    pixels.iter().map(|&byte| u64::from(byte)).sum()
}

#[test]
fn a_storm_of_1000_loads_makes_every_image() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("nadir-assets-storm-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root).expect("remove an earlier run's directory");
    }
    fs::create_dir_all(root.join("images")).expect("create the test directory");
    let header = Header {
        width: SIDE,
        height: SIDE,
        channels: Channels::Rgba,
        color_space: ColorSpace::Srgb,
    };
    for index in 0..ASSETS {
        let bytes = qoi::encode(&header, &pixels(index)).expect("an image");
        fs::write(root.join(format!("images/{index:04}.qoi")), bytes).expect("write an image");
    }

    let mut server = AssetServer::new(&root, OnFailure::Nothing);
    let mut ctx = FinalizeCtx::new();
    let started = Instant::now();
    // The first frame asks for every image, then finishes what is ready, as
    // the engine's frame does after its systems.
    let handles: Vec<Handle<Picture>> = (0..ASSETS)
        .map(|index| server.load(&format!("images/{index:04}.qoi")))
        .collect();
    server.finish_completed_loads(&mut ctx);
    while server.has_pending() {
        // So that a storm that never ends fails, and does not hang.
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the storm did not finish in a minute"
        );
        thread::sleep(FRAME);
        server.finish_completed_loads(&mut ctx);
    }

    for (index, &handle) in handles.iter().enumerate() {
        assert_eq!(
            server.state(handle),
            Some(LoadState::Loaded),
            "image {index}"
        );
        let picture = server.get(handle).expect("loaded");
        assert_eq!(picture.checksum, checksum(&pixels(index)), "image {index}");
    }
    fs::remove_dir_all(&root).expect("remove the test directory");
}
