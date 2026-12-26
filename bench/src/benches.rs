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

//! The benchmarks. Each one is a name and a function that sets up its
//! input and hands the work to the [`Bencher`].

mod assets;
mod collision;
#[cfg(feature = "diagnostics")]
mod diagnostics;
mod ecs;
mod facade;
mod inflate;
mod jobs;
mod json;
mod mixer;
mod particles;
mod qoi;
mod sprite;
mod steering;
mod tiles;
mod timers;
mod ui;

use std::time::Duration;

use crate::harness::Bencher;

/// A benchmark's work: it sets up and calls [`Bencher::iter`] once.
pub(crate) type Run = fn(&mut Bencher);

/// One benchmark.
pub(crate) struct Benchmark {
    /// The name that filters match and that reports use. It should not
    /// change once a baseline holds it.
    pub(crate) name: &'static str,
    /// Its work, in the build of the harness that runs the benchmark, and
    /// `None` in the other: the `diagnostics_*` benchmarks need
    /// nadir-bench's `diagnostics` feature, and the others run without it,
    /// as its counting allocator would slow them (`docs/04-quality.md`).
    pub(crate) run: Option<Run>,
    /// The most its median may be: over it, the run fails (ADR-0133).
    pub(crate) limit: Option<Duration>,
}

impl Benchmark {
    /// A benchmark of the build without the `diagnostics` feature.
    const fn plain(name: &'static str, run: Run) -> Self {
        Self {
            name,
            run: if cfg!(feature = "diagnostics") {
                None
            } else {
                Some(run)
            },
            limit: None,
        }
    }

    /// The same benchmark, whose median may be `limit` at most.
    const fn held_to(self, limit: Duration) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }
}

/// Every benchmark, in the order they run, each in one build of the two.
/// `docs/04-quality.md` lists the ones the engine must have by the end.
pub(crate) const ALL: &[Benchmark] = &[
    Benchmark::plain("json_parse", json::parse),
    Benchmark::plain("qoi_decode_2048", qoi::decode),
    Benchmark::plain("inflate_10mb", inflate::zlib),
    Benchmark::plain("asset_storm_1k", assets::storm).held_to(assets::STALL),
    Benchmark::plain("sprite_sort_batch", sprite::sort_batch),
    Benchmark::plain("tile_chunk_rebuild", tiles::chunk_rebuild),
    Benchmark::plain("ecs_join2_5k", ecs::join2),
    Benchmark::plain("ecs_join3_5k", ecs::join3),
    Benchmark::plain("ecs_spawn_despawn", ecs::spawn_despawn),
    Benchmark::plain("collision_hash_5k", collision::hash),
    Benchmark::plain("collision_polygons_5k", collision::polygon_hash),
    Benchmark::plain("collision_slide_5k", collision::slide),
    Benchmark::plain("astar_256", collision::astar),
    Benchmark::plain("jobs_map_5k", jobs::map),
    Benchmark::plain("jobs_map_5k_alone", jobs::map_alone),
    Benchmark::plain("steering_1k", steering::steer),
    Benchmark::plain("facade_tick_5k", facade::tick),
    Benchmark::plain("facade_tick_5k_pool", facade::tick_pool),
    Benchmark::plain("facade_tick_5k_parallel", facade::tick_parallel),
    Benchmark::plain("facade_tick_5k_search", facade::tick_search),
    Benchmark::plain("facade_steer_5k", facade::steer),
    Benchmark::plain("facade_steer_5k_pool", facade::steer_pool),
    Benchmark::plain("facade_frame_10k", facade::frame),
    Benchmark::plain("facade_cull_50k", facade::cull),
    Benchmark::plain("timers_tick_100k", timers::tick),
    Benchmark::plain("timers_cancel_100k", timers::cancel),
    Benchmark::plain("particles_20k", particles::update_pack),
    Benchmark::plain("mixer_32_voices", mixer::voices),
    Benchmark::plain("ui_500", ui::screen),
    Benchmark {
        name: "diagnostics_tick_5k",
        #[cfg(feature = "diagnostics")]
        run: Some(diagnostics::tick),
        #[cfg(not(feature = "diagnostics"))]
        run: None,
        limit: None,
    },
    Benchmark {
        name: "diagnostics_frame_10k",
        #[cfg(feature = "diagnostics")]
        run: Some(diagnostics::frame),
        #[cfg(not(feature = "diagnostics"))]
        run: None,
        limit: None,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_distinct_and_easy_to_type() {
        for (index, benchmark) in ALL.iter().enumerate() {
            let name = benchmark.name;
            assert!(
                !name.is_empty()
                    && name.bytes().all(|byte| byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'_'),
                "{name:?}"
            );
            assert!(
                ALL[..index].iter().all(|earlier| earlier.name != name),
                "{name} is listed twice"
            );
        }
    }

    #[test]
    fn the_storm_of_loads_alone_has_a_limit_of_4_ms() {
        let limits: Vec<(&str, Duration)> = ALL
            .iter()
            .filter_map(|benchmark| Some((benchmark.name, benchmark.limit?)))
            .collect();
        assert_eq!(limits, [("asset_storm_1k", Duration::from_millis(4))]);
    }

    #[test]
    fn each_benchmark_runs_in_one_build_the_demo_s_with_the_feature() {
        let runs: Vec<(&str, bool)> = ALL
            .iter()
            .map(|benchmark| (benchmark.name, benchmark.run.is_some()))
            .collect();
        let with = cfg!(feature = "diagnostics");
        assert_eq!(
            runs,
            [
                ("json_parse", !with),
                ("qoi_decode_2048", !with),
                ("inflate_10mb", !with),
                ("asset_storm_1k", !with),
                ("sprite_sort_batch", !with),
                ("tile_chunk_rebuild", !with),
                ("ecs_join2_5k", !with),
                ("ecs_join3_5k", !with),
                ("ecs_spawn_despawn", !with),
                ("collision_hash_5k", !with),
                ("collision_polygons_5k", !with),
                ("collision_slide_5k", !with),
                ("astar_256", !with),
                ("jobs_map_5k", !with),
                ("jobs_map_5k_alone", !with),
                ("steering_1k", !with),
                ("facade_tick_5k", !with),
                ("facade_tick_5k_pool", !with),
                ("facade_tick_5k_parallel", !with),
                ("facade_tick_5k_search", !with),
                ("facade_steer_5k", !with),
                ("facade_steer_5k_pool", !with),
                ("facade_frame_10k", !with),
                ("facade_cull_50k", !with),
                ("timers_tick_100k", !with),
                ("timers_cancel_100k", !with),
                ("particles_20k", !with),
                ("mixer_32_voices", !with),
                ("ui_500", !with),
                ("diagnostics_tick_5k", with),
                ("diagnostics_frame_10k", with),
            ]
        );
    }
}
