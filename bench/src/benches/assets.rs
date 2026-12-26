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

//! The asset server's benchmark: a storm of loads (M5.3), whose longest frame
//! has a limit (ADR-0133).

use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use nadir_assets::{
    Asset, AssetError, AssetPath, AssetServer, DecodeCtx, FinalizeCtx, Handle, LoadState,
    OnFailure, Source,
};
use nadir_codec::qoi::{self, Channels, ColorSpace, Header, Image};

use crate::harness::Bencher;

/// The most that a frame may spend on assets on the main thread, in the
/// median storm.
pub(crate) const STALL: Duration = Duration::from_millis(4);

/// How many images a storm asks for in its first frame.
const ASSETS: usize = 1_000;
/// Each image's width and height, in pixels.
const SIDE: u32 = 64;
/// What else a frame does, in the benchmark's place.
const FRAME: Duration = Duration::from_millis(1);

/// An image, made on the main thread by a pass over its decoded pixels, as
/// an upload to the GPU copies them.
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
        let checksum = image.pixels.iter().map(|&byte| u64::from(byte)).sum();
        Ok(Self { checksum })
    }
}

/// The images' files, in memory, so that a run leaves none on the disk. The
/// workers read them, and the main thread never does.
#[derive(Clone)]
struct Files(Arc<HashMap<String, Vec<u8>>>);

impl Files {
    /// [`ASSETS`] images, no two alike.
    fn new() -> Self {
        let header = Header {
            width: SIDE,
            height: SIDE,
            channels: Channels::Rgba,
            color_space: ColorSpace::Srgb,
        };
        let files = (0..ASSETS).map(|index| {
            let pixels: Vec<u8> = (0..SIDE * SIDE)
                .flat_map(|i| {
                    let value = (i as usize * 7 + index) as u8;
                    [value, value ^ 0x55, index as u8, 255]
                })
                .collect();
            let bytes = qoi::encode(&header, &pixels).expect("the pixels fill the image");
            (path(index), bytes)
        });
        Self(Arc::new(files.collect()))
    }
}

impl Source for Files {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        self.0
            .get(path.as_str())
            .cloned()
            .ok_or(AssetError::NotFound)
    }
}

/// The path of image `index`.
fn path(index: usize) -> String {
    format!("images/{index:04}.qoi")
}

/// `asset_storm_1k`: the longest that a frame spends on assets on the main
/// thread, while 1,000 images of 64 × 64 that one frame asks for are loaded
/// over the frames that follow, 1 ms apart.
pub(crate) fn storm(bencher: &mut Bencher) {
    let files = Files::new();
    bencher.iter_reported(|| frames(&files).into_iter().max().unwrap_or_default());
}

/// Runs a storm on a server of its own, and returns what each frame spent on
/// assets. The first asks for every image, then finishes what is ready, as
/// the engine's frame does after its systems.
fn frames(files: &Files) -> Vec<Duration> {
    let mut server = AssetServer::with_source(files.clone(), OnFailure::Nothing);
    let mut ctx = FinalizeCtx::new();
    let started = Instant::now();
    let handles: Vec<Handle<Picture>> =
        (0..ASSETS).map(|index| server.load(&path(index))).collect();
    server.finish_completed_loads(&mut ctx);
    let mut frames = vec![started.elapsed()];
    while server.has_pending() {
        thread::sleep(FRAME);
        let frame = Instant::now();
        server.finish_completed_loads(&mut ctx);
        frames.push(frame.elapsed());
    }
    // A storm whose loads fail would look fast.
    for (index, &handle) in handles.iter().enumerate() {
        assert_eq!(
            server.state(handle),
            Some(LoadState::Loaded),
            "image {index}"
        );
    }
    std::hint::black_box(
        handles
            .iter()
            .filter_map(|&handle| server.get(handle))
            .map(|picture| picture.checksum)
            .sum::<u64>(),
    );
    frames
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storm_times_the_frame_that_asks_and_each_one_until_every_image_is_loaded() {
        let files = Files::new();
        let started = Instant::now();
        let frames = frames(&files);
        let took = started.elapsed();
        // A frame stops making images once its budget of 2 ms is spent, far
        // less than decoding 1,000 of them takes.
        assert!(frames.len() > 1, "{} frames", frames.len());
        assert!(frames.iter().max() > Some(&Duration::ZERO));
        // What is between two frames is not in their time.
        let between = FRAME * (frames.len() as u32 - 1);
        assert!(frames.iter().sum::<Duration>() + between <= took);
    }
}
