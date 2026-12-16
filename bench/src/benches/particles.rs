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

//! The particle pools' benchmark (M15.2): 20,000 particles, the most alive
//! at once (ADR-0122), moved and packed for a frame.

use std::hint::black_box;
use std::num::NonZeroU32;
use std::time::Duration;

use nadir_codec::emitter::{self, EmitterDef};
use nadir_codec::{Limits, json};
use nadir_core::{GenIndex, Handle, Pcg32, Rect, Vec2};
use nadir_render::{EmitterPlace, MAX_PARTICLES, ParticleClip, ParticlePool, SortMode, Texture};

use crate::harness::Bencher;

/// The emitters: as many as fill [`MAX_PARTICLES`] at [`CAPACITY`] each.
const EMITTERS: u32 = 40;

/// Each emitter's pool.
const CAPACITY: u32 = MAX_PARTICLES / EMITTERS;

/// A frame of the game, as the facade's 60 Hz tick takes it.
const FRAME: Duration = Duration::from_nanos(16_666_667);

/// Each emitter: 1,200 particles a second of 0.4 to 0.6 s each, about 600
/// alive at once, so that its pool of 500 stays full; flying off all round
/// at 10 to 60 units a second, slowed by drag and pulled down; growing,
/// then shrinking, as they fade from yellow to clear red.
const EMITTER: &str = r##"{ "capacity": 500, "rate": 1200,
    "lifetime": [0.4, 0.6], "speed": [10, 60], "spread": [-3.14159, 3.14159],
    "drag": 1, "acceleration": [0, 20],
    "scale": [[0, 0.5], [0.2, 1], [1, 0]],
    "color": [[0, "#ffd040"], [0.5, "#ff8020c0"], [1, "#ff400000"]],
    "clip": "effects/spark", "blend": "additive", "layer": 4 }"##;

/// `particles_20k`: a frame of 40 emitters' pools, each full with 500
/// particles: each pool updated by a frame, its emitter moved a little,
/// and every particle packed into a sprite instance, as the facade will do
/// each frame (M15.3). It leaves out culling and the upload.
pub(crate) fn update_pack(bencher: &mut Bencher) {
    let def = definition();
    assert_eq!(def.capacity, CAPACITY, "the pools fill the cap");
    let mut pools: Vec<ParticlePool> = (0..EMITTERS)
        .map(|index| ParticlePool::new(&def, Pcg32::new(0x7061_7274, u64::from(index))))
        .collect();
    let texture = Handle::<Texture>::new(GenIndex::new(1, NonZeroU32::MIN));
    let uv = Rect::new(Vec2::ZERO, Vec2::splat(0.0625));
    let clip = ParticleClip::still(texture, uv, Vec2::splat(4.0), Vec2::splat(0.5));
    let (mut instances, mut runs) = (Vec::new(), Vec::new());
    let mut frames = 0_u32;
    let mut frame = |pools: &mut [ParticlePool]| {
        frames = frames.wrapping_add(1);
        instances.clear();
        runs.clear();
        for (index, pool) in pools.iter_mut().enumerate() {
            let place = EmitterPlace {
                position: Vec2::new(
                    (index % 8) as f32 * 60.0 + (frames % 120) as f32,
                    (index / 8) as f32 * 50.0,
                ),
                direction: 0.0,
            };
            pool.update(black_box(FRAME), Some(place));
            pool.pack(&clip, SortMode::YSort, &mut instances, &mut runs);
        }
        instances.len()
    };
    // A second to fill them, and to warm the lists.
    for _ in 0..60 {
        frame(&mut pools);
    }
    let alive: usize = pools.iter().map(ParticlePool::len).sum();
    assert_eq!(alive, MAX_PARTICLES as usize, "every pool full");
    bencher.iter(|| frame(&mut pools));
}

/// The benchmark's emitter.
fn definition() -> EmitterDef {
    let value = json::parse(EMITTER, Limits::default()).expect("the benchmark's JSON");
    emitter::read(&value).expect("the benchmark's emitter")
}
