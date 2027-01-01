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

//! The `diagnostics` feature: the checks the engine runs on a demo build of
//! the game, the metrics it samples each second, and the channel that sends
//! them, with the log's records, to the studio that runs it (roadmap M12.8,
//! ADR-0113; `docs/01-architecture.md`, "Demo builds: the `diagnostics`
//! feature").
//!
//! A demo build is a release build with this feature. [`App::run`] then
//! writes the records of nadir-codec's diagnostics format
//! ([`Record`]) to the game's standard output, one line each, and reads
//! the studio's settings ([`Control`]) from its standard input. Without a
//! channel, the checks do not run: a test, a benchmark or a tool that wants
//! the records takes them with [`App::connect_diagnostics`].
//!
//! # The checks
//!
//! Each check has a name, a [`Category`] and a [`Severity`]. The engine's
//! run after each tick or each frame, over the whole world:
//!
//! | Check | Category | Severity | Runs | Finds |
//! | :- | :- | :- | :- | :- |
//! | `transform_not_finite` | runtime | error | tick | a [`Transform`](crate::Transform) whose position or rotation is not a finite number |
//! | `velocity_not_finite` | runtime | error | tick | a [`Velocity`](crate::Velocity) that is not finite |
//! | `outside_level` | runtime | warn | tick | an entity whose position is outside the [`CurrentLevel`](crate::CurrentLevel), from (0, 0) to its size, or outside the level of its [`Group`](crate::Group) |
//! | `parent_dead` | hierarchy | error | tick | a [`Parent`](crate::Parent) that names an entity no longer alive |
//! | `parent_loop` | hierarchy | error | tick | an entity whose chain of parents comes back to an entity already in it |
//! | `parent_chain_too_long` | hierarchy | error | tick | an entity with more than 8 parents above it, which the engine leaves where it is |
//! | `placeholder_shown` | assets | error | frame | a [`Sprite`](crate::Sprite) whose texture failed to load, which shows its placeholder |
//! | `sprite_without_texture` | assets | error | frame | a sprite whose texture is neither loaded nor loading, so it is not drawn |
//! | `clip_missing` | assets | error | frame | an [`Animator`](crate::Animator) whose clip is not in [`Clips`](crate::Clips) |
//! | `tick_over_budget` | timing | warn | tick | a tick that took longer than 4 ms, the engine's budget for one |
//! | `frame_hitch` | timing | warn | frame | a frame longer than 20 ms, or one and a half times the frame-rate limit's interval where that is longer |
//! | `audio_underrun` | audio | warn | frame | an underrun of the audio output: the device ran out of sound |
//! | `voice_stolen` | audio | info | frame | a sounding voice the mixer stopped for a new sound |
//! | `path_not_found` | paths | warn | tick | an entity whose last path [`Navigation`](crate::Navigation) did not find |
//!
//! A game adds checks of its own, in the category `game`, with
//! [`App::add_diagnostic`].
//!
//! A check that finds a fault finds it again each time it runs, for as long
//! as the fault lasts. So each check sends at most one record a second
//! ([`Finding`]): the first fault it found that second, with its entity and
//! message, and how many it found. It keeps no state for each entity, and
//! allocates nothing while it finds nothing.
//!
//! # The assets
//!
//! A demo build reads its assets from the folder that the environment
//! variable `NADIR_ASSETS` names, when it is set and not empty, in place of
//! [`Config::assets`]: the studio sets it to the cooked files of the
//! project it runs the demo on (ADR-0114). [`App::new`] reads it, as it
//! opens the asset server, which the game's setup loads from before
//! [`App::run`].
//!
//! # What the game prints
//!
//! A game may print on the standard output too. The channel locks it for
//! one line at a time, so what `println!` writes goes out between two
//! records. The studio passes over each such line, and says how many there
//! were. Two habits would cost more than that:
//!
//! - **Printing before [`App::run`]**, which writes the channel's first
//!   line. The studio stops a demo whose output starts with anything else.
//! - **Printing part of a line**, as `print!` can. The next record goes out
//!   on the same line, and is lost with it.
//!
//! To see a message in the studio, log it with `nadir::log`, which works
//! before [`App::run`] too, or write it to the standard error with
//! `eprintln!`. The studio shows the log, and the last 200 lines of the
//! standard error. When it reads too slowly, a print waits for it, where a
//! record is dropped.
//!
//! The game must not read its standard input. The channel's reader holds
//! it, and the studio leaves it open for as long as the game runs, so a
//! read of the game's own would never return.
//!
//! [`App::new`]: crate::App::new
//! [`App::run`]: crate::App::run
//! [`Config::assets`]: crate::Config::assets
//! [`App::connect_diagnostics`]: crate::App::connect_diagnostics
//! [`App::add_diagnostic`]: crate::App::add_diagnostic

mod channel;
mod checks;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fmt::{self, Write as _};
use std::num::{NonZeroU32, NonZeroU64};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::time::Duration;

use nadir_codec::diagnostics as format;
use nadir_core::log::{self, error, warn};
use nadir_ecs::{Entity, World};
use nadir_platform::AllocCounts;
use nadir_render::FrameStats;

use crate::SaveId;
pub(crate) use channel::Stdio;
use checks::{ENGINE_CHECKS, EngineCheck};

pub use format::{Category, Control, EntityId, Finding, Log, Metrics, Record, Severity};

/// A check of the game's, added with
/// [`App::add_diagnostic`](crate::App::add_diagnostic): a function of the
/// world that tells [`Faults`] of each fault it finds. It runs after each
/// tick, after the engine's checks, while the studio wants its findings.
///
/// ```
/// use nadir::diagnostics::{Faults, Severity};
/// use nadir::prelude::*;
///
/// struct Health(i32);
///
/// impl Component for Health {}
///
/// fn health_not_negative(world: &World, faults: &mut Faults<'_>) {
///     for (entity, health) in world.read::<Health>().iter() {
///         if health.0 < 0 {
///             faults.found(Some(entity), format_args!("its health is {}", health.0));
///         }
///     }
/// }
///
/// let mut app = App::new(Config::default()).add_diagnostic(
///     "health_not_negative",
///     Severity::Error,
///     health_not_negative,
/// );
/// app.world_mut().register::<Health>();
/// ```
pub type Diagnostic = fn(&World, &mut Faults<'_>);

/// Where a check tells of the faults it finds. A [`Diagnostic`] gets one.
pub struct Faults<'a> {
    check: &'a mut Check,
    tick: u64,
}

impl Faults<'_> {
    /// Tells of a fault: of `entity`, if it is one entity's, and what is
    /// wrong, written as `message` says. Only the first fault of each
    /// second is written out, so `message` is formatted only for it, and
    /// cut to 8 KiB ([`format::MAX_MESSAGE_BYTES`]) at a character's
    /// boundary; the rest are counted.
    pub fn found(&mut self, entity: Option<Entity>, message: fmt::Arguments<'_>) {
        self.check.found(self.tick, entity, 1, message);
    }

    /// How many faults the check has found in this second so far.
    pub fn count(&self) -> u32 {
        self.check.count
    }
}

impl fmt::Debug for Faults<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Faults")
            .field("check", &self.check.name)
            .field("tick", &self.tick)
            .field("count", &self.check.count)
            .finish()
    }
}

/// The environment variable that names the folder a demo build reads its
/// assets from, over [`Config::assets`](crate::Config::assets)
/// (ADR-0114).
pub(crate) const ASSETS_VARIABLE: &str = "NADIR_ASSETS";

/// The folder a demo build reads its assets from: the one that `variable`,
/// the value of [`ASSETS_VARIABLE`], names, if it is set and not empty, or
/// else `configured`, [`Config::assets`](crate::Config::assets).
pub(crate) fn assets_folder(configured: PathBuf, variable: Option<OsString>) -> PathBuf {
    match variable {
        Some(folder) if !folder.is_empty() => {
            let folder = PathBuf::from(folder);
            log::info!(
                "the assets are {}, from {ASSETS_VARIABLE}, in place of {}",
                folder.display(),
                configured.display()
            );
            folder
        }
        _ => configured,
    }
}

/// How many records the channel to the studio holds before the game drops
/// what it sends: about four seconds of a busy game's log.
pub(crate) const RECORDS: usize = 1_024;

/// How many of the studio's settings wait for the next frame before the
/// thread that reads them waits too.
const CONTROLS: usize = 64;

/// The engine named in the channel's first line.
const ENGINE: &str = concat!("nadir ", env!("CARGO_PKG_VERSION"));

/// How long a second is, for the metrics and the findings.
const SECOND: Duration = Duration::from_secs(1);

/// The bytes a check's message holds before it must grow: most messages
/// fit.
const MESSAGE_CAPACITY: usize = 256;

/// One check, the engine's or the game's: its settings, and the faults it
/// found in this second.
pub(crate) struct Check {
    name: &'static str,
    category: Category,
    level: Severity,
    /// Whether it runs, while its category's checks run.
    on: bool,
    /// The faults found in this second: 0 when none.
    count: u32,
    /// The first's tick, entity, the entity's `SaveId` and message.
    tick: u64,
    entity: Option<Entity>,
    save_id: Option<u64>,
    /// Whether `save_id` was looked up for `entity`.
    resolved: bool,
    message: String,
}

impl Check {
    fn new(name: &'static str, category: Category, level: Severity) -> Self {
        Self {
            name,
            category,
            level,
            on: true,
            count: 0,
            tick: 0,
            entity: None,
            save_id: None,
            resolved: true,
            message: String::with_capacity(MESSAGE_CAPACITY),
        }
    }

    /// Counts `faults` found at `tick`, and keeps the first of the second.
    fn found(&mut self, tick: u64, entity: Option<Entity>, faults: u32, message: fmt::Arguments) {
        if faults == 0 {
            return;
        }
        if self.count == 0 {
            self.tick = tick;
            self.entity = entity;
            self.save_id = None;
            self.resolved = entity.is_none();
            self.message.clear();
            // Writing to a `String` fails only if a `Display` impl does;
            // what was written up to then is kept.
            let _ = self.message.write_fmt(message);
            cut(&mut self.message, format::MAX_MESSAGE_BYTES);
        }
        self.count = self.count.saturating_add(faults);
    }

    /// The finding of the second, if it found any.
    fn finding(&self) -> Option<Finding> {
        let count = NonZeroU32::new(self.count)?;
        Some(Finding {
            tick: self.tick.min(format::MAX_WHOLE),
            category: self.category,
            check: self.name.to_string(),
            level: self.level,
            entity: self.entity.map(|entity| EntityId {
                index: entity.index(),
                generation: entity.generation(),
                save_id: self.save_id.filter(|&id| id <= format::MAX_WHOLE),
            }),
            count,
            message: self.message.clone(),
        })
    }
}

/// Whether a category's checks run, and the least severe finding sent.
#[derive(Clone, Copy)]
struct Setting {
    on: bool,
    level: Severity,
}

/// The ends of the channel on the game's side.
struct Link {
    records: SyncSender<Record>,
    controls: Receiver<Control>,
}

/// Where the records go, and how many were dropped on the way.
#[derive(Default)]
struct Out {
    link: Option<Link>,
    /// The records dropped since the game started, because the channel was
    /// full.
    dropped: u64,
    /// The last `dropped` sent in a `dropped` record.
    dropped_sent: u64,
    /// Whether the channel closed since the last frame, which the log has
    /// yet to say.
    lost: bool,
}

impl Out {
    /// Sends `record`, or counts it as dropped if the channel is full. A
    /// channel whose other end is gone is let go of.
    fn send(&mut self, record: Record) {
        let Some(link) = &self.link else {
            return;
        };
        match link.records.try_send(record) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => self.dropped = self.dropped.saturating_add(1),
            Err(TrySendError::Disconnected(_)) => {
                self.link = None;
                self.lost = true;
            }
        }
    }

    /// Sends how many records were dropped, if more were since the last
    /// time it was sent.
    fn send_dropped(&mut self) {
        if self.dropped > self.dropped_sent
            && let Some(total) = NonZeroU64::new(self.dropped.min(format::MAX_WHOLE))
        {
            self.dropped_sent = self.dropped;
            self.send(Record::Dropped { total });
        }
    }

    /// Sends a record of the log's, as `nadir_core::log::since` gives it,
    /// at `tick`. It runs with the log's lock held: it must not log.
    fn send_log(&mut self, line: &str, tick: u64) {
        if self.link.is_none() {
            return;
        }
        let Some((level, target, message)) = channel::parse_log_line(line) else {
            return;
        };
        let target = if nadir_codec::settings::is_module_path(target) {
            target
        } else {
            channel::UNKNOWN_TARGET
        };
        let mut message = message.to_string();
        cut(&mut message, format::MAX_MESSAGE_BYTES);
        self.send(Record::Log(Log {
            tick: tick.min(format::MAX_WHOLE),
            level,
            target: target.to_string(),
            message,
        }));
    }
}

/// What a second of the game added up to, for its metrics.
#[derive(Clone, Copy, Default)]
struct Second {
    /// How long the second has run: frames' time.
    elapsed: Duration,
    frames: u32,
    frame_time: Duration,
    frame_max: Duration,
    ticks: u32,
    tick_time: Duration,
    tick_max: Duration,
    allocations: u64,
    allocations_max: u64,
}

/// The audio's counters as the checks last saw them.
#[derive(Clone, Copy)]
struct AudioSeen {
    underruns: u64,
    stolen: u64,
}

/// The diagnostics of an [`App`](crate::App): its checks and their
/// settings, the second's metrics, and the channel.
pub(crate) struct Diagnostics {
    /// The game's title, for the channel's first line.
    game: String,
    /// The longest a frame may take before it is a hitch.
    hitch: Duration,
    /// The engine's checks, in the order of [`ENGINE_CHECKS`], then the
    /// game's.
    checks: Vec<Check>,
    /// The game's checks' functions, the check at `ENGINE_CHECKS.len() + i`
    /// for the `i`-th.
    game_checks: Vec<Diagnostic>,
    /// Each category's setting, in the order of [`Category::ALL`].
    categories: [Setting; Category::ALL.len()],
    out: Out,
    /// The ticks run since the game started.
    ticks: u64,
    second: Second,
    /// The log's cursor: how many records it had when last read.
    log_read: u64,
    audio: Option<AudioSeen>,
    /// The main thread's heap use when the last frame started.
    allocs_at: AllocCounts,
}

impl Diagnostics {
    /// No channel yet: every check on, sending every finding. `title` is the
    /// game's, and `frame_rate_limit` its [`Config`](crate::Config)'s.
    pub(crate) fn new(title: &str, frame_rate_limit: Option<u32>) -> Self {
        let mut game = title.to_string();
        cut(&mut game, format::MAX_LABEL_BYTES);
        let checks = ENGINE_CHECKS
            .iter()
            .map(|&(_, name, category, level)| Check::new(name, category, level))
            .collect();
        Self {
            game,
            hitch: hitch(frame_rate_limit),
            checks,
            game_checks: Vec::new(),
            categories: [Setting {
                on: true,
                level: Severity::Info,
            }; Category::ALL.len()],
            out: Out::default(),
            ticks: 0,
            second: Second::default(),
            log_read: 0,
            audio: None,
            allocs_at: nadir_platform::thread_alloc_counts(),
        }
    }

    /// Adds the game's check `check`, as
    /// [`App::add_diagnostic`](crate::App::add_diagnostic) says.
    pub(crate) fn add(&mut self, name: &'static str, level: Severity, check: Diagnostic) {
        if !format::is_name(name) {
            error!(
                "the diagnostic `{}` is not added: a check's name is 1 to {} ASCII lowercase \
                 letters, digits and `_`, the first a letter",
                crate::quote::quoted(name),
                format::MAX_NAME_BYTES
            );
            return;
        }
        if self.checks.iter().any(|known| known.name == name) {
            error!("the diagnostic `{name}` is not added: a check of that name is there already");
            return;
        }
        self.checks.push(Check::new(name, Category::Game, level));
        self.game_checks.push(check);
    }

    /// Opens a channel of `capacity` records, at least one, in place of any
    /// before, and sends its first line. Returns where the settings go in,
    /// and where the records come out.
    pub(crate) fn connect(&mut self, capacity: usize) -> (SyncSender<Control>, Receiver<Record>) {
        let (records, out) = sync_channel(capacity.max(1));
        let (controls_in, controls) = sync_channel(CONTROLS);
        self.out.link = Some(Link { records, controls });
        self.out.lost = false;
        // The log's records from the first the ring still holds.
        self.log_read = 0;
        self.second = Second::default();
        self.audio = None;
        self.allocs_at = nadir_platform::thread_alloc_counts();
        for check in &mut self.checks {
            check.count = 0;
        }
        self.out.send(Record::Diagnostics {
            version: format::VERSION,
            game: self.game.clone(),
            engine: ENGINE.to_string(),
        });
        (controls_in, out)
    }

    /// Sends the findings of the second so far and how many records were
    /// dropped, then closes the channel.
    pub(crate) fn disconnect(&mut self) {
        self.send_findings();
        self.out.send_dropped();
        self.out.link = None;
    }

    /// Starts the channel on the standard output and input, for
    /// [`App::run`](crate::App::run). `None`, after a warning, where its
    /// threads do not start.
    pub(crate) fn start_stdio(&mut self) -> Option<Stdio> {
        let (controls, records) = self.connect(RECORDS);
        match channel::start(controls, records) {
            Ok(stdio) => Some(stdio),
            Err(cause) => {
                warn!("the diagnostics are not sent: their threads did not start: {cause}");
                self.out.link = None;
                None
            }
        }
    }

    /// As each frame starts: counts the last frame's allocations, and takes
    /// the studio's settings that came since.
    pub(crate) fn start_frame(&mut self) {
        let now = nadir_platform::thread_alloc_counts();
        let made = now.since(self.allocs_at).allocations;
        self.allocs_at = now;
        self.second.allocations = self.second.allocations.saturating_add(made);
        self.second.allocations_max = self.second.allocations_max.max(made);
        loop {
            let control = match &self.out.link {
                Some(link) => link.controls.try_recv(),
                None => Err(TryRecvError::Disconnected),
            };
            match control {
                Ok(control) => self.apply(control),
                Err(_) => break,
            }
        }
    }

    /// After each tick, which took `took`: the log, then its checks.
    pub(crate) fn after_tick(&mut self, world: &World, took: Duration) {
        // The log's records written in the tick, before it counts: a
        // record's `tick` is the ticks run when it was written.
        if self.out.link.is_some() {
            self.read_log();
        }
        self.ticks = self.ticks.saturating_add(1);
        self.second.ticks = self.second.ticks.saturating_add(1);
        self.second.tick_time = self.second.tick_time.saturating_add(took);
        self.second.tick_max = self.second.tick_max.max(took);
        if self.out.link.is_none() {
            return;
        }
        let tick = self.ticks;
        self.tick_checks(world, tick, took);
        for (index, &check) in self.game_checks.iter().enumerate() {
            let slot = ENGINE_CHECKS.len() + index;
            if self.runs(slot) {
                check(
                    world,
                    &mut Faults {
                        check: &mut self.checks[slot],
                        tick,
                    },
                );
            }
        }
        self.resolve_save_ids(world);
    }

    /// After each frame's stages, of a frame `elapsed` after the last: its
    /// checks, the log, and at the end of each second the findings and the
    /// metrics.
    pub(crate) fn after_frame(&mut self, world: &World, elapsed: Duration) {
        self.second.frames = self.second.frames.saturating_add(1);
        self.second.frame_time = self.second.frame_time.saturating_add(elapsed);
        self.second.frame_max = self.second.frame_max.max(elapsed);
        self.second.elapsed = self.second.elapsed.saturating_add(elapsed);
        if self.out.link.is_some() {
            self.frame_checks(world, elapsed);
            self.resolve_save_ids(world);
            self.read_log();
        }
        if self.second.elapsed >= SECOND {
            self.end_second(world);
        }
        if self.out.lost {
            self.out.lost = false;
            warn!("the diagnostics channel closed: the checks stop");
        }
    }

    /// Whether the check at `index` runs: while there is a channel, it is
    /// on, its category is on, and the category sends findings as severe as
    /// its.
    fn runs(&self, index: usize) -> bool {
        let check = &self.checks[index];
        let setting = self.categories[category_index(check.category)];
        self.out.link.is_some() && check.on && setting.on && check.level <= setting.level
    }

    /// Whether the engine's check `check` runs.
    fn engine_runs(&self, check: EngineCheck) -> bool {
        self.runs(check as usize)
    }

    /// Counts `faults` of the engine's check `check`.
    fn found(
        &mut self,
        check: EngineCheck,
        tick: u64,
        entity: Option<Entity>,
        faults: u32,
        message: fmt::Arguments,
    ) {
        self.checks[check as usize].found(tick, entity, faults, message);
    }

    /// Looks up the `SaveId` of each check's first fault's entity, once.
    fn resolve_save_ids(&mut self, world: &World) {
        if self.checks.iter().all(|check| check.resolved) {
            return;
        }
        let ids = world.read::<SaveId>();
        for check in &mut self.checks {
            if !check.resolved {
                check.save_id = check
                    .entity
                    .and_then(|entity| ids.get(entity))
                    .map(|id| id.0);
                check.resolved = true;
            }
        }
    }

    /// Sends the log's records since the last read.
    fn read_log(&mut self) {
        let tick = self.ticks;
        let out = &mut self.out;
        self.log_read = log::since(self.log_read, |line| out.send_log(line, tick));
    }

    /// Applies a setting of the studio's.
    fn apply(&mut self, control: Control) {
        match control {
            Control::Category {
                category,
                on,
                level,
            } => self.categories[category_index(category)] = Setting { on, level },
            Control::Check { name, on } => {
                match self.checks.iter_mut().find(|check| check.name == name) {
                    Some(check) => check.on = on,
                    None => warn!(
                        "the studio turns {} the check `{name}`, which the game does not have",
                        if on { "on" } else { "off" }
                    ),
                }
            }
            Control::LogLevel(level) => log::set_level(level),
            Control::TargetLevel { target, level } => log::set_target_level(&target, level),
            // The studio's first line, which the reading thread takes, and
            // settings of a newer format, which it refuses.
            _ => {}
        }
        // A check turned off sends nothing more, not even what it found
        // earlier in the second.
        for index in 0..self.checks.len() {
            if !self.runs(index) {
                self.checks[index].count = 0;
            }
        }
    }

    /// Sends each check's finding of the second, and starts the next.
    fn send_findings(&mut self) {
        for index in 0..self.checks.len() {
            if let Some(finding) = self.checks[index].finding() {
                self.out.send(Record::Finding(finding));
            }
            self.checks[index].count = 0;
        }
    }

    /// At the end of a second: its findings, how many records were dropped
    /// if more were, and its metrics. Then the next second starts.
    fn end_second(&mut self, world: &World) {
        if self.out.link.is_some() {
            self.send_findings();
            self.out.send_dropped();
            let metrics = self.metrics(world);
            self.out.send(Record::Metrics(metrics));
        }
        // A long frame does not make the next seconds short.
        let carried = self.second.elapsed.saturating_sub(SECOND).min(SECOND / 2);
        self.second = Second {
            elapsed: carried,
            ..Second::default()
        };
    }

    /// The metrics of the second that ends.
    fn metrics(&self, world: &World) -> Metrics {
        let second = &self.second;
        let drawn = *world.resource::<FrameStats>();
        let audio = world.resource::<nadir_audio::Audio>().stats();
        let mut metrics = Metrics::default();
        metrics.tick = self.ticks.min(format::MAX_WHOLE);
        metrics.frames = second.frames;
        metrics.ticks = second.ticks;
        metrics.frame_us_mean = mean_us(second.frame_time, second.frames);
        metrics.frame_us_max = micros(second.frame_max);
        metrics.tick_us_mean = mean_us(second.tick_time, second.ticks);
        metrics.tick_us_max = micros(second.tick_max);
        metrics.entities = u32::try_from(world.entity_count()).unwrap_or(u32::MAX);
        metrics.draw_calls = drawn
            .batches
            .saturating_add(drawn.chunks)
            .saturating_add(drawn.view_draws)
            .saturating_add(drawn.ui_batches);
        metrics.sprites = drawn.sprites;
        metrics.voices = audio.active_voices;
        metrics.allocations = second.allocations.min(format::MAX_WHOLE);
        metrics.allocations_max = second.allocations_max.min(format::MAX_WHOLE);
        metrics
    }
}

impl Drop for Diagnostics {
    /// The findings of the last second are sent, if there is a channel.
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl fmt::Debug for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Diagnostics")
            .field("checks", &self.checks.len())
            .field("connected", &self.out.link.is_some())
            .field("ticks", &self.ticks)
            .field("dropped", &self.out.dropped)
            .finish_non_exhaustive()
    }
}

/// The index of `category` in [`Category::ALL`].
fn category_index(category: Category) -> usize {
    Category::ALL
        .iter()
        .position(|&known| known == category)
        .expect("`Category::ALL` holds every category")
}

/// The longest a frame may take before it is a hitch: 20 ms, the budget for
/// frame-time spikes (`docs/00-overview.md`), or one and a half times the
/// interval of `frame_rate_limit` where that is longer.
fn hitch(frame_rate_limit: Option<u32>) -> Duration {
    const SPIKE: Duration = Duration::from_millis(20);
    match frame_rate_limit {
        Some(limit) if limit > 0 => SPIKE.max(Duration::from_secs_f64(1.5 / f64::from(limit))),
        _ => SPIKE,
    }
}

/// `time` in whole microseconds, at most [`format::MAX_WHOLE`].
fn micros(time: Duration) -> u64 {
    u64::try_from(time.as_micros())
        .unwrap_or(u64::MAX)
        .min(format::MAX_WHOLE)
}

/// The mean of `count` spans that add up to `total`, in microseconds: 0
/// for none.
fn mean_us(total: Duration, count: u32) -> u64 {
    if count == 0 {
        return 0;
    }
    micros(total / count)
}

/// Cuts `text` to at most `max` bytes, at a character's boundary.
fn cut(text: &mut String, max: usize) {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
}
