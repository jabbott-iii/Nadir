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

//! `--capture DIR`: draws the scene offscreen, with no window and no
//! sound, one tick a frame, and writes its frames and what they showed into
//! `DIR`, for the demo page (ADR-0029). `cargo xtask site` runs it for each scene and
//! makes videos of the frames.
//!
//! - `frames.rgba`: [`FRAMES`] frames, one after another, each [`SIZE`]
//!   pixels of RGBA8, sRGB-encoded, from the top row, 4 bytes a pixel. A
//!   frame is a tick, so they play at [`TICK_HZ`] frames a second.
//! - `capture.json`: the scene, the frames' size, rate and count, the
//!   ticks, the world's hash after them, what the frames drew, how long
//!   the ticks took, and the renderer.
//!
//! In the field, the person walks [`TOUR`], unless `--replay` plays a
//! replay in place of the keys: no enemy catches them, and they find the
//! gem on the path of row 12. In the other scenes the people walk by
//! themselves.

use std::error::Error;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use nadir::log::info;
use nadir::prelude::*;
use nadir::{Event, TICK_HZ};

use crate::{Report, Scene};

/// One tick's length, as a frame: it runs one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The frames, one a tick: 10 seconds.
pub(crate) const FRAMES: u32 = 600;

/// The most frames with no tick run before the capture, for the field's
/// loading: it takes three offscreen.
const LOADING_FRAMES: u32 = 10;

/// The frames' size: the virtual resolution, so each pixel of the game is
/// one of the frames'.
pub(crate) const SIZE: UVec2 = UVec2::new(480, 270);

/// The person's walk in the field, from the start, two pixels a tick:
/// each step holds its keys down for its ticks, and they fill the
/// capture. Down to the path and along it to the east, past the pond, to
/// where it turns down, in column 50; down it, past the flowers and
/// through the gap in the tall walls of row 36; then up and west, sliding
/// along the wall's face until it ends.
const TOUR: &[(u32, &[Key])] = &[
    (20, &[]),
    (28, &[Key::S, Key::D]),
    (264, &[Key::D]),
    (200, &[Key::S]),
    (88, &[Key::A, Key::W]),
];

/// Captures `app`, which shows `scene`, into the directory `dir`, which it
/// makes. `tour` walks the person [`TOUR`] in the field.
///
/// # Errors
///
/// If the frames cannot be drawn offscreen, as on a system with no
/// offscreen OpenGL context, or the files cannot be written.
pub(crate) fn capture(
    app: App,
    scene: Scene,
    dir: &Path,
    tour: bool,
) -> Result<(), Box<dyn Error>> {
    let cannot = |error| format!("cannot write the capture into {}: {error}", dir.display());
    fs::create_dir_all(dir).map_err(cannot)?;
    // The once-a-second report goes by the wall clock, which this run does
    // not keep to.
    app.world().resource_mut::<Report>().rate.reported_at = Duration::MAX;
    let mut offscreen = app.offscreen(SIZE)?;
    info!(
        "capturing {FRAMES} frames of {} × {} of the scene {} on {}",
        SIZE.x,
        SIZE.y,
        scene.name(),
        offscreen.renderer()
    );
    // Frames with no tick, which make the textures, so that the first
    // captured frame shows them: one for a stress scene, which is in the
    // game from the start, and in the field those of its loading, which
    // loads the level, waits for its assets, and enters the game (ADR-0067).
    // So every captured frame is a tick of play.
    for _ in 0..LOADING_FRAMES {
        offscreen.frame(Duration::ZERO, &[])?;
        if offscreen
            .app()
            .world()
            .resource::<StateMachine>()
            .is(StateKind::InGame)
        {
            break;
        }
    }

    let mut frames = BufWriter::new(File::create(dir.join("frames.rgba")).map_err(cannot)?);
    let mut seen = Seen::default();
    let mut held: &[Key] = &[];
    let mut events = Vec::new();
    let started = Instant::now();
    for frame in 0..FRAMES {
        events.clear();
        if tour && scene == Scene::Field {
            let keys = keys_at(frame);
            key_changes(held, keys, &mut events);
            held = keys;
        }
        let pixels = offscreen.frame(TICK, &events)?;
        frames.write_all(&pixels).map_err(cannot)?;
        let world = offscreen.app().world();
        seen.add(
            *world.resource::<FrameStats>(),
            *world.resource::<TickStats>(),
        );
    }
    frames.flush().map_err(cannot)?;
    let hash = offscreen.app().world_hash();
    let json = seen.json(scene, hash, offscreen.renderer());
    fs::write(dir.join("capture.json"), json).map_err(cannot)?;
    info!(
        "captured {FRAMES} frames, {} ticks, in {:.1} s; world hash {hash:016x}",
        seen.ticks,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The keys [`TOUR`] holds down in tick `tick`, from 0: none after its
/// end.
fn keys_at(tick: u32) -> &'static [Key] {
    let mut start = 0;
    for &(ticks, keys) in TOUR {
        start += ticks;
        if tick < start {
            return keys;
        }
    }
    &[]
}

/// Adds to `out` the key events that take the keys held down from
/// `before` to `now`: releases, then presses.
fn key_changes(before: &[Key], now: &[Key], out: &mut Vec<Event>) {
    let event = |key, pressed| Event::Key {
        key,
        pressed,
        repeat: false,
    };
    let released = before.iter().filter(|key| !now.contains(key));
    out.extend(released.map(|&key| event(key, false)));
    let pressed = now.iter().filter(|key| !before.contains(key));
    out.extend(pressed.map(|&key| event(key, true)));
}

/// What the captured frames drew, and how long their ticks took.
#[derive(Default)]
struct Seen {
    frames: u64,
    ticks: u64,
    sprites: u64,
    most_sprites: u32,
    batches: u64,
    tiles: u64,
    tick_time: Duration,
    longest_tick: Duration,
}

impl Seen {
    /// Adds a frame's.
    fn add(&mut self, frame: FrameStats, ticks: TickStats) {
        self.frames += 1;
        self.ticks += u64::from(ticks.ticks);
        self.sprites += u64::from(frame.sprites);
        self.most_sprites = self.most_sprites.max(frame.sprites);
        self.batches += u64::from(frame.batches);
        self.tiles += u64::from(frame.tiles);
        self.tick_time += ticks.time;
        self.longest_tick = self.longest_tick.max(ticks.longest);
    }

    /// `capture.json`: the means are a frame's, or a tick's, and the times
    /// are in milliseconds.
    fn json(&self, scene: Scene, hash: u64, renderer: &str) -> String {
        let frames = self.frames.max(1) as f64;
        let ticks = self.ticks.max(1) as f64;
        let mut json = String::from("{\n");
        let mut field = |name: &str, value: String| {
            // Writing to a `String` cannot fail.
            let _ = writeln!(json, "  \"{name}\": {value},");
        };
        field("scene", quoted(scene.name()));
        field("width", SIZE.x.to_string());
        field("height", SIZE.y.to_string());
        field("fps", TICK_HZ.to_string());
        field("frames", self.frames.to_string());
        field("ticks", self.ticks.to_string());
        field("world_hash", quoted(&format!("{hash:016x}")));
        field(
            "mean_sprites",
            format!("{:.1}", self.sprites as f64 / frames),
        );
        field("most_sprites", self.most_sprites.to_string());
        field(
            "mean_batches",
            format!("{:.1}", self.batches as f64 / frames),
        );
        field("mean_tiles", format!("{:.1}", self.tiles as f64 / frames));
        field(
            "mean_tick_ms",
            format!("{:.3}", self.tick_time.as_secs_f64() * 1000.0 / ticks),
        );
        field(
            "longest_tick_ms",
            format!("{:.3}", self.longest_tick.as_secs_f64() * 1000.0),
        );
        let _ = writeln!(json, "  \"renderer\": {}\n}}", quoted(renderer));
        json
    }
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use nadir::audio::AudioConfig;

    use super::*;
    use crate::tests::{BLOCK, RATE, hear, listening};

    #[test]
    fn the_tour_holds_each_steps_keys_for_its_ticks_and_then_none() {
        assert_eq!(keys_at(0), &[] as &[Key]);
        assert_eq!(keys_at(19), &[] as &[Key]);
        assert_eq!(keys_at(20), &[Key::S, Key::D]);
        assert_eq!(keys_at(47), &[Key::S, Key::D]);
        assert_eq!(keys_at(48), &[Key::D]);
        let length: u32 = TOUR.iter().map(|&(ticks, _)| ticks).sum();
        assert!(length <= FRAMES, "the tour outlasts the capture");
        assert_eq!(keys_at(length - 1), TOUR[TOUR.len() - 1].1);
        assert_eq!(keys_at(length), &[] as &[Key]);
        assert_eq!(keys_at(u32::MAX), &[] as &[Key]);
    }

    #[test]
    fn the_tour_walks_down_the_path_through_the_gap_and_slides_along_the_wall() {
        // As `capture` runs it: a frame with no tick, then a tick a frame.
        let mut app = crate::tests::scene(Scene::Field);
        let player = crate::tests::player(&app);
        app.update(Duration::ZERO, &[]);
        let mut held: &[Key] = &[];
        let mut events = Vec::new();
        let mut at = Vec::new();
        for frame in 0..FRAMES {
            events.clear();
            let keys = keys_at(frame);
            key_changes(held, keys, &mut events);
            held = keys;
            app.update(TICK, &events);
            let caught = app.world().resource::<crate::level::Play>().is_caught();
            assert!(!caught, "caught in frame {frame}");
            at.push(crate::tests::position(&app, player));
        }
        // On the way, it finds the gem on the path of row 12, in the cell
        // (40, 12).
        assert_eq!(app.world().read::<crate::level::Gem>().len(), 7);
        let cell = |p: Vec2| ((p.x / 16.0).floor() as i32, (p.y / 16.0).floor() as i32);
        // The frame at the end of step `step`.
        let end = |step: usize| {
            TOUR[..=step]
                .iter()
                .map(|&(ticks, _)| ticks as usize)
                .sum::<usize>()
                - 1
        };
        assert_eq!(
            cell(at[end(2)]),
            (50, 12),
            "on the path where it turns down"
        );
        assert_eq!(
            cell(at[end(3)]),
            (50, 37),
            "down it, through the gap in row 36"
        );
        // Held against the wall's face while they go west.
        let slide = &at[end(3) + 10..end(3) + 50];
        assert!(
            slide
                .windows(2)
                .all(|pair| pair[1].y == pair[0].y && pair[1].x < pair[0].x),
            "{slide:?}"
        );
        assert_eq!(cell(slide[0]).1, 37);
        // Then past its end, at column 44, up and west.
        let last = at[at.len() - 1];
        assert!(last.x < 44.0 * 16.0 && last.y < slide[0].y, "{last:?}");
    }

    /// `track` alone, `ticks` ticks of it, as the mixer plays it when it is
    /// sent before tick `from`, fading in over `fade_ms`.
    fn alone(track: &Music, fade_ms: u32, from: usize, ticks: usize) -> Vec<f32> {
        let (audio, mut mixer) =
            nadir::audio::new(AudioConfig::default()).expect("the default config is valid");
        let mut out = vec![0.0; ticks * BLOCK * 2];
        for (tick, sound) in out.chunks_mut(BLOCK * 2).enumerate() {
            if tick == from {
                audio.play_track(track, fade_ms);
            }
            mixer.render(sound, 2, RATE);
            audio.update();
        }
        out
    }

    /// How far `heard` is from `expected`, over `ticks`: the root mean
    /// square of their difference, as a part of `expected`'s.
    fn off(heard: &[f32], expected: &[f32], ticks: Range<usize>) -> f32 {
        let samples = ticks.start * BLOCK * 2..ticks.end * BLOCK * 2;
        let (mut difference, mut energy) = (0.0f64, 0.0f64);
        for (&a, &b) in heard[samples.clone()].iter().zip(&expected[samples]) {
            difference += f64::from(a - b).powi(2);
            energy += f64::from(b).powi(2);
        }
        (difference / energy).sqrt() as f32
    }

    #[test]
    fn on_the_tour_the_north_s_music_crossfades_to_the_south_s() {
        // The music alone: the steps and the pond at 0.
        let volumes = Volumes {
            sfx: 0,
            ambience: 0,
            ..Volumes::default()
        };
        let (mut app, mut mixer) = listening(Scene::Field, volumes);
        let areas: Vec<(Entity, MusicArea)> = {
            let areas = app.world().read::<MusicArea>();
            areas.iter().map(|(entity, &area)| (entity, area)).collect()
        };
        let [(north, north_area), (south, south_area)] = areas[..] else {
            panic!("two areas: {areas:?}");
        };
        let track = |area: MusicArea| {
            let server = app.world().resource::<AssetServer>();
            server.get(area.music).cloned().expect("loaded")
        };
        let (north_track, south_track) = (track(north_area), track(south_area));
        let playing = |app: &App| app.world().resource::<AudioState>().music_area();
        // As `capture` runs it, hearing each tick, and a second more,
        // standing.
        app.update(Duration::ZERO, &[]);
        assert_eq!(playing(&app), Some(north));
        let mut held: &[Key] = &[];
        let mut events = Vec::new();
        let mut out = Vec::new();
        let mut changes = Vec::new();
        let ticks = FRAMES as usize + 60;
        for frame in 0..ticks {
            events.clear();
            let keys = keys_at(frame as u32);
            key_changes(held, keys, &mut events);
            held = keys;
            let before = playing(&app);
            hear(&mut app, &mut mixer, &events, &mut out);
            if playing(&app) != before {
                changes.push((frame, playing(&app)));
            }
        }
        // Once, through the gap in the tall walls of row 36.
        let [(crossed, Some(now))] = changes[..] else {
            panic!("{changes:?}");
        };
        assert_eq!(now, south);
        assert!(crossed < FRAMES as usize, "{crossed}");
        // The north's tune alone until then, both while it crossfades, and
        // the south's alone after.
        let north_alone = alone(&north_track, north_area.crossfade_ms, 0, ticks);
        let south_alone = alone(&south_track, south_area.crossfade_ms, crossed, ticks);
        let fade = (south_area.crossfade_ms * TICK_HZ / 1_000) as usize;
        assert!(off(&out, &north_alone, crossed - 60..crossed) < 1e-4);
        let during = crossed + fade / 2 - 5..crossed + fade / 2 + 5;
        assert!(off(&out, &north_alone, during.clone()) > 0.3);
        assert!(off(&out, &south_alone, during) > 0.3);
        assert!(off(&out, &south_alone, crossed + fade..ticks) < 1e-4);
    }

    #[test]
    fn key_changes_release_what_was_let_go_and_press_what_is_new() {
        let mut out = Vec::new();
        key_changes(&[Key::D], &[Key::D, Key::W], &mut out);
        assert_eq!(
            out,
            [Event::Key {
                key: Key::W,
                pressed: true,
                repeat: false
            }]
        );
        out.clear();
        key_changes(&[Key::D, Key::W], &[Key::S], &mut out);
        let changes: Vec<(Key, bool)> = out
            .iter()
            .map(|event| match *event {
                Event::Key { key, pressed, .. } => (key, pressed),
                ref other => panic!("not a key event: {other:?}"),
            })
            .collect();
        assert_eq!(changes, [(Key::D, false), (Key::W, false), (Key::S, true)]);
        out.clear();
        key_changes(&[Key::S], &[Key::S], &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn the_json_names_every_number_and_quotes_the_strings() {
        let mut seen = Seen::default();
        let frame = FrameStats {
            sprites: 10,
            batches: 2,
            tiles: 600,
            ..FrameStats::default()
        };
        let ticks = TickStats {
            ticks: 1,
            time: Duration::from_micros(250),
            longest: Duration::from_micros(250),
        };
        seen.add(frame, ticks);
        seen.add(
            FrameStats {
                sprites: 20,
                ..frame
            },
            ticks,
        );
        let json = seen.json(Scene::Field, 0xabc, "llvmpipe \"x\\y\"");
        assert_eq!(
            json,
            "{\n  \"scene\": \"field\",\n  \"width\": 480,\n  \"height\": 270,\n  \
             \"fps\": 60,\n  \"frames\": 2,\n  \"ticks\": 2,\n  \
             \"world_hash\": \"0000000000000abc\",\n  \"mean_sprites\": 15.0,\n  \
             \"most_sprites\": 20,\n  \"mean_batches\": 2.0,\n  \"mean_tiles\": 600.0,\n  \
             \"mean_tick_ms\": 0.250,\n  \"longest_tick_ms\": 0.250,\n  \
             \"renderer\": \"llvmpipe \\\"x\\\\y\\\"\"\n}\n"
        );
        assert_eq!(quoted("a\u{1}"), "\"a\\u0001\"");
    }
}
