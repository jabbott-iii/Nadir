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

//! The diagnostics' benchmarks: the facade's tick of 5,000 colliding
//! entities and frame of 10,000 animated sprites again, in a demo build
//! whose checks are all at work, connected as the studio connects
//! (ADR-0113). Each against its facade benchmark in the same run gives what
//! the checks cost.

use std::hint::black_box;
use std::sync::mpsc::Receiver;

use nadir::assets::AssetServer;
use nadir::diagnostics::Record;
use nadir::{App, Config};
use nadir_render::Texture;

use super::facade::{QUARTER_TICK, SETTLE_FRAMES, SETTLE_TICKS, TICK, animated, crowd};
use crate::harness::Bencher;

/// How many records the channel holds before the game drops what it
/// sends: as many as `App::run`'s.
const RECORDS: usize = 1_024;

/// Connects `app` to a channel, as `App::run` connects it to the studio.
/// No setting comes: every check is on.
fn connect(app: &mut App) -> Receiver<Record> {
    let (_, records) = app.connect_diagnostics(RECORDS);
    records
}

/// `diagnostics_tick_5k`: `facade_tick_5k` with every check at work. Each
/// tick, they read the 5,000 entities' transforms and velocities, and the
/// game's paths; each frame, its time, the sprites and the audio's counts.
/// They find nothing, so they write nothing; each second sends its
/// metrics, which the benchmark takes as the studio would.
pub(crate) fn tick(bencher: &mut Bencher) {
    let mut app = crowd(nadir::Workers::Count(0), nadir::ScheduleMode::Serial);
    let records = connect(&mut app);
    for _ in 0..SETTLE_TICKS {
        app.update(TICK, &[]);
    }
    bencher.iter(|| {
        app.update(black_box(TICK), &[]);
        records.try_iter().count()
    });
}

/// `diagnostics_frame_10k`: `facade_frame_10k` with every check at work.
/// Its sheet is a texture still loading, as no headless frame finishes a
/// texture, so that the asset checks read 10,000 sprites and animators and
/// find nothing wrong.
pub(crate) fn frame(bencher: &mut Bencher) {
    let app = App::new(Config::default());
    let sheet = app
        .world()
        .resource_mut::<AssetServer>()
        .load::<Texture>("sprites/sheet.qoi");
    let mut app = animated(app, sheet);
    let records = connect(&mut app);
    for _ in 0..SETTLE_FRAMES {
        app.update(QUARTER_TICK, &[]);
    }
    bencher.iter(|| {
        app.update(black_box(QUARTER_TICK), &[]);
        records.try_iter().count()
    });
}

#[cfg(test)]
mod tests {
    use nadir::diagnostics::Finding;

    use super::*;

    /// The findings among `records`, but those of the check that times
    /// the ticks, which a busy machine can make slow.
    fn findings(records: &[Record]) -> Vec<&Finding> {
        records
            .iter()
            .filter_map(|record| match record {
                Record::Finding(finding) if finding.check != "tick_over_budget" => Some(finding),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_crowd_s_checks_find_nothing_and_send_its_metrics() {
        let mut app = crowd(nadir::Workers::Count(0), nadir::ScheduleMode::Serial);
        let records = connect(&mut app);
        for _ in 0..60 {
            app.update(TICK, &[]);
        }
        let sent: Vec<Record> = records.try_iter().collect();
        assert!(
            matches!(sent.first(), Some(Record::Diagnostics { .. })),
            "{sent:?}"
        );
        let metrics: Vec<_> = sent
            .iter()
            .filter_map(|record| match record {
                Record::Metrics(metrics) => Some(metrics),
                _ => None,
            })
            .collect();
        let &[metrics] = metrics.as_slice() else {
            panic!("a second's metrics: {sent:?}");
        };
        assert_eq!((metrics.ticks, metrics.entities), (60, 5_000));
        assert_eq!(findings(&sent), Vec::<&Finding>::new());
    }

    #[test]
    fn the_animated_sprites_checks_find_nothing() {
        let app = App::new(Config::default());
        let sheet = app
            .world()
            .resource_mut::<AssetServer>()
            .load::<Texture>("sprites/sheet.qoi");
        let mut app = animated(app, sheet);
        let records = connect(&mut app);
        for _ in 0..240 {
            app.update(QUARTER_TICK, &[]);
        }
        let sent: Vec<Record> = records.try_iter().collect();
        assert_eq!(findings(&sent), Vec::<&Finding>::new());
        assert!(
            sent.iter()
                .any(|record| matches!(record, Record::Metrics(_))),
            "{sent:?}"
        );
    }
}
