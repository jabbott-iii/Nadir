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

//! The offline asset pipeline of the Nadir engine, as a library: [`cook`]
//! turns a folder of source assets into the files the game loads.
//!
//! It is the cook of [Nadir](https://github.com/jabbott-iii/Nadir). The
//! `nadir-cook` command is its command-line interface,
//! `nadir-cook [--force] [--check | --watch] [--report] SOURCE OUT`, and in
//! Nadir's workspace `cargo xtask cook` runs that on `assets/` and
//! `target/cooked/`. A game
//! does not link this crate: it loads what the cook wrote, from the folder
//! that `nadir_engine`'s `Config::assets` names. Embed the library to cook
//! from a tool, an editor or a build step of your own.
//!
//! # What it cooks
//!
//! So far (roadmap M5.4, M5.5, M5.12, M5.14, M6.8, M17.2,
//! M17.3, M17.4), [`cook`] reads a
//! source folder and writes, into an output folder:
//!
//! - each atlas group's QOI pages, `atlas/<group>_<n>.qoi`, and a KBJ of
//!   where each frame went, `atlas/<group>.kbj`, from its folder's PNG
//!   images (each cut into frames, or made a tile set, by a
//!   `<name>.sprite.jsonc` sidecar, which also names points and shapes on
//!   them, or asks for a shape traced from their pixels), Aseprite exports
//!   (whose tags become clips, and slices named boxes and points) and BMFont
//!   fonts, with a file of each font's glyphs, `atlas/<font>.font.kbj`;
//! - each sound below `audio/`, a WAV, as 16-bit samples, `audio/<path>.kpcm`,
//!   or as QOA, `audio/<path>.qoa`, as its `<name>.sound.jsonc` sidecar says,
//!   or else its folder (QOA below `audio/music/`), resampled to 48 kHz
//!   unless the sidecar gives another rate, with a windowed sinc that
//!   keeps a loop's seam;
//! - each data file below `data/`, JSONC, as KBJ, `data/<path>.kbj`, the
//!   prefabs of `data/prefabs/` checked as prefab files, the files below
//!   `data/particles/` as particle emitter files, and those below
//!   `data/ui/` as UI style files;
//! - each table below `data/`, CSV or JSONC with a `<name>.schema.jsonc`
//!   beside it, as KBJ too, a list of its records, checked by that schema:
//!   its fields' types and ranges, its rows' ids, and its references to
//!   other tables' rows;
//! - each level of each LDtk 1.5.3 project, `.ldtk`, and of its level files,
//!   `.ldtkl`, as a level file, `levels/<name>.klvl`: its tile layers, its
//!   `Collision` grid, its tall tiles and its entities, which spawn the
//!   prefabs of their names;
//! - a pack, [`PACK`], `game.kpak`, of every file above, which release
//!   builds read (ADR-0041): each stored once however many paths have its
//!   bytes, at a multiple of 16, compressed as KLZ where that makes it
//!   smaller, and read back with the game's reader before it is written;
//! - and a cache, [`CACHE`], that lets the next cook skip the jobs whose
//!   files did not change.
//!
//! An image's folder names its atlas group, unless the folder's
//! `atlas.jsonc` names another. Files no pipeline cooks are listed in the
//! [`Report`] and left alone, as is a WAV outside `audio/`. The rules,
//! formats and LDtk conventions (ADR-0038) are in
//! [`docs/subsystems/assets-and-codecs.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/assets-and-codecs.md),
//! "`nadir-cook` (library + CLI)".
//!
//! # The API
//!
//! - [`cook`] takes the source folder, the output folder and the
//!   [`Options`]: whether to [force](Options::force) every job, and the
//!   [cooker](Options::cooker) that the cache records.
//! - It gives a [`Report`]: each job, a [`JobReport`] with its kind, its
//!   [state](JobState), the source files it reads, each with its role, and
//!   what it made ([`Counts`]) when it was cooked; the files not cooked,
//!   with why; and the warnings.
//! - [`check`] takes the same, writes nothing, and gives the [`Report`] of
//!   which jobs a [`cook`] would cook: each [`JobState::Fresh`] or
//!   [`JobState::Stale`].
//! - Or a [`CookError`], saying which file is wrong, or could not be read
//!   or written.
//!
//! # Example
//!
//! A data file cooks to KBJ, the same value, and a second cook of the same
//! files leaves it as it is:
//!
//! ```
//! use std::fs;
//!
//! use nadir_codec::{Limits, json, kbj};
//! use nadir_cook::{CookError, Counts, JobState, Options, cook};
//!
//! let root = std::env::temp_dir().join(format!("nadir-cook-doc-{}", std::process::id()));
//! # let _ = fs::remove_dir_all(&root);
//! let (source, out) = (root.join("assets"), root.join("cooked"));
//! let items = "// What each item does.\n{ \"sword\": { \"damage\": 3 }, }";
//! fs::create_dir_all(source.join("data"))?;
//! fs::write(source.join("data/items.jsonc"), items)?;
//! fs::write(source.join("notes.txt"), "not an asset")?;
//!
//! let options = Options {
//!     force: false,
//!     cooker: "my-tool 1.0".to_string(),
//! };
//! let report = cook(&source, &out, &options)?;
//! assert_eq!(report.jobs[0].name, "data/items");
//! assert_eq!(report.jobs[0].counts, Some(Counts::Data));
//! assert_eq!(report.skipped[0].0, "notes.txt");
//! let cooked = kbj::decode(&fs::read(out.join("data/items.kbj"))?, Limits::default())?;
//! assert_eq!(cooked, json::parse(items, Limits::default())?);
//!
//! // Nothing changed, so nothing is cooked.
//! let again = cook(&source, &out, &options)?;
//! assert_eq!(again.jobs[0].state, JobState::Fresh);
//!
//! // The output folder may not be in the source folder.
//! let error = cook(&source, &source.join("cooked"), &options).unwrap_err();
//! assert!(matches!(error, CookError::Overlap { .. }));
//! # fs::remove_dir_all(&root)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Using it well
//!
//! - **The cooker:** set [`Options::cooker`] to something that changes
//!   whenever your cook does, such as your tool's version. A cache another
//!   cooker wrote is not used, so a new build cooks everything once. The
//!   `nadir-cook` command gives its version and a hash of its executable.
//! - **What it owns:** the cook removes every file below the output's
//!   `atlas/`, `audio/`, `data/` and `levels/` that no job wrote, and writes
//!   [`PACK`] over whatever is there; keep nothing of your own there. The
//!   output folder and the source folder may not hold each other.
//! - **Errors:** [`cook`]'s `# Errors` says what a failure leaves in the
//!   output folder. Each output is written through a `.tmp` beside it and
//!   a rename, so none is left half written, and only when its bytes
//!   change, so a file keeps its time of change unless they do; an atlas
//!   group's pages come before the files that name them. A file not
//!   cooked, or a warning, such as a PNG with color chunks that the cook
//!   ignores, taking it as sRGB, is not an error: show [`Report::skipped`]
//!   and [`Report::warnings`] to whoever made the files.
//! - **Limits:** sources are decoded within nadir-codec's default
//!   `Limits`, but for an image's width and height, which only its decoded
//!   size bounds, since a sheet is cut up, and a WAV's samples, which may
//!   take 512 MiB as `f32`, 23 minutes of 48 kHz stereo. A frame larger
//!   than a page of 4096 pixels, with its edge extrusion, is an error
//!   ([`CookError::TooBig`]), and so is a sound that, resampled, would pass
//!   that limit, or a sound, not music, whose samples the game's `Sound`
//!   could not hold as `f32` within the default 256 MiB, as cooked or once
//!   it converts them to 48 kHz as it loads ([`CookError::Config`]).
//! - **Warnings:** a sound whose samples are clipped to full scale, one
//!   that does not loop and ends loud, so that it clicks when it stops, and
//!   one of 10 s or more stored as PCM16 by default.
//! - **Determinism:** the output depends only on the source files: the
//!   same files cook to the same bytes on every run and every system.
//!   Sources are taken in sorted order, never in the order the system
//!   lists them, and nothing records a time.
//! - **Threads:** [`cook`] runs on the calling thread, and starts none.

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod atlas;
mod cache;
mod config;
mod error;
mod image;
mod kpak;
mod level;
mod pack;
mod places;
mod scan;
mod sound;
mod table;
mod trace;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use nadir_assets::AssetPath;
use nadir_codec::cook_report::{Input, Kind, Role};
use nadir_codec::ldtk::{self, ImageExport};
use nadir_codec::{Limits, aseprite, bmfont, emitter, json, kbj, png, prefab, ui_style};
use nadir_core::hash::fnv1a64;

use crate::cache::{Cache, Hashes, Job};
use crate::config::{Layout, Sprite};
use crate::scan::{Plan, Source};
use crate::sound::Settings;
use crate::table::Tables;

pub use error::CookError;

/// The name of the cache in the output folder.
pub const CACHE: &str = ".cache.kbj";

/// The name of the pack in the output folder, `game.kpak`: every file the
/// cache lists, in one file, which nadir-assets' `PackSource` reads
/// (ADR-0041).
pub const PACK: &str = nadir_assets::PackSource::FILE_NAME;

/// The folder of the output folder that the atlas pipeline owns: a file in
/// it that the cache does not list is removed.
const ATLAS: &str = "atlas";

/// The folder of the output folder that the sound pipeline owns, as the
/// atlas pipeline owns [`ATLAS`].
const AUDIO: &str = "audio";

/// The folder of the output folder that the data pipeline owns, as the
/// atlas pipeline owns [`ATLAS`].
const DATA: &str = "data";

/// The folder of the output folder that the level pipeline owns, as the
/// atlas pipeline owns [`ATLAS`].
const LEVELS: &str = "levels";

/// What the names of the level pipeline's jobs start with: an LDtk
/// project's job is `ldtk/<its path without .ldtk>`.
const LDTK: &str = "ldtk";

/// The folder of the prefabs, below the source folder: each
/// `data/prefabs/<name>.jsonc` is a prefab, checked as a prefab file.
const PREFABS: &str = "data/prefabs/";

/// The folder of the particle emitters, below the source folder: each
/// `.jsonc` below it, in it or in a folder of it, is checked as an emitter
/// file (ADR-0122).
const PARTICLES: &str = "data/particles/";

/// The folder of the UI styles, below the source folder: each `.jsonc`
/// below it, in it or in a folder of it, is checked as a UI style file
/// (ADR-0131).
const UI_STYLES: &str = "data/ui/";

/// What the options that change output say, in the cache. None does yet.
const OPTIONS: &str = "";

/// How to cook.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Cook every job, whatever the cache says.
    pub force: bool,
    /// What did the cooking, such as the cook's version and a hash of its
    /// executable. A cache written by another cooker is not used, so that a
    /// cook built anew cooks everything again.
    pub cooker: String,
}

/// What a job did, or, in a [`check`], would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobReport {
    /// Its name: `atlas/<group>` for an atlas group, `audio/<path>` for a
    /// sound, `data/<path>` for a data file, `ldtk/<path>` for an LDtk
    /// project (each without its extension).
    pub name: String,
    /// What it makes.
    pub kind: Kind,
    /// How the run left it.
    pub state: JobState,
    /// How many files it wrote, or left as they were; none when it is
    /// stale.
    pub files: usize,
    /// What it made, when it was cooked.
    pub counts: Option<Counts>,
    /// The source files it reads, each as found, with what it reads it
    /// as, in the order of their asset paths.
    pub inputs: Vec<Input>,
}

/// How a run left a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JobState {
    /// Up to date: the cache says the same cooker cooked the same source
    /// files into the outputs still there, so they were left as they were.
    Fresh,
    /// Cooked by a [`cook`].
    Cooked,
    /// Not up to date, and found so by a [`check`], which cooks nothing.
    Stale,
}

/// What a cooked job made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Counts {
    /// An atlas group.
    Atlas {
        /// Its sprites.
        sprites: usize,
        /// Its pages.
        pages: usize,
        /// Its Aseprite exports' clips.
        clips: usize,
        /// Its fonts.
        fonts: usize,
    },
    /// A data file.
    Data,
    /// An LDtk project.
    Levels {
        /// Its level files.
        levels: usize,
        /// The entities they spawn.
        entities: usize,
    },
    /// A sound.
    Sound {
        /// How it is stored.
        encoding: SoundEncoding,
        /// Its frames, as cooked, at `sample_rate`.
        frames: usize,
        /// The frames a second it was cooked to.
        sample_rate: u32,
    },
}

/// How a sound is stored, as its sidecar's `format` says, or its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SoundEncoding {
    /// 16-bit samples as they are, `.kpcm`: for short sounds.
    Pcm16,
    /// QOA, `.qoa`, at 3.2 bits a sample: for music and long sounds.
    Qoa,
}

/// What a cook did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Each job, in name order.
    pub jobs: Vec<JobReport>,
    /// The files no pipeline cooks, or that cannot be cooked, and why, by
    /// path as found.
    pub skipped: Vec<(String, String)>,
    /// What the user should know, in the order met.
    pub warnings: Vec<String>,
}

/// A file the cook read, with its hash.
struct Read {
    bytes: Vec<u8>,
    hash: u64,
}

/// The source files a job reads: each by its asset path, with its hash,
/// which the cache keeps, and as the report names it.
#[derive(Default)]
struct Inputs(BTreeMap<String, (u64, Input)>);

impl Inputs {
    /// Adds `file`, of `hash`, which the job reads as `role`.
    fn add(&mut self, file: &Source, hash: u64, role: Role) {
        let input = Input {
            path: file.found.clone(),
            role,
        };
        self.0.insert(file.path.clone(), (hash, input));
    }

    /// Each file's asset path and hash, in path order, as the cache keeps
    /// them.
    fn hashes(&self) -> Hashes {
        self.0
            .iter()
            .map(|(path, &(hash, _))| (path.clone(), hash))
            .collect()
    }

    /// Each file as the report names it, in the order of the asset paths.
    fn report(&self) -> Vec<Input> {
        self.0.values().map(|(_, input)| input.clone()).collect()
    }
}

/// Whether a run cooks, or only checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Cook,
    Check,
}

/// The most bytes the cook reads of a file: as many as a WAV's samples may
/// take as `f32` ([`sound::source_limits`]). A sound's job then holds at
/// most about 1.5 GiB at once: the WAV's bytes, its samples and the
/// resampled ones.
const MAX_FILE_BYTES: u64 = 512 << 20;

/// The bytes of the regular file at `path`, of at most `max_bytes`.
///
/// A path that is not a regular file is refused before it is opened, as
/// [`io::ErrorKind::InvalidInput`]: opening a FIFO (a named pipe) waits for
/// a writer, and a device such as `/dev/zero` never ends. What was opened
/// is checked again, in case another program put something else there in
/// between. A file longer than `max_bytes` is
/// [`io::ErrorKind::FileTooLarge`], before it is read, or as soon as more
/// than `max_bytes` were read of one that grew.
fn read_regular(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
    let regular = |metadata: &fs::Metadata| {
        if metadata.is_file() {
            Ok(())
        } else {
            Err(io::Error::from(io::ErrorKind::InvalidInput))
        }
    };
    let too_large = || io::Error::from(io::ErrorKind::FileTooLarge);
    regular(&fs::metadata(path)?)?;
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    regular(&metadata)?;
    if metadata.len() > max_bytes {
        return Err(too_large());
    }
    // At most `max_bytes`, which the length was checked against.
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    // One byte more than the most it may hold, in case it grew since.
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_bytes {
        return Err(too_large());
    }
    Ok(bytes)
}

/// Reads the source `found`, below `source`: a regular file of at most
/// [`MAX_FILE_BYTES`].
///
/// # Errors
///
/// [`CookError::Config`] for one that is not a regular file, or is larger;
/// [`CookError::Io`] if it cannot be read.
fn read(source: &Path, found: &str) -> Result<Vec<u8>, CookError> {
    let path = source.join(found);
    read_regular(&path, MAX_FILE_BYTES).map_err(|error| {
        let reason = match error.kind() {
            io::ErrorKind::InvalidInput => {
                "it is not a regular file, but a FIFO, a socket or a device, which the cook \
                 does not read"
                    .to_string()
            }
            io::ErrorKind::FileTooLarge => format!(
                "it is larger than the {} MiB the cook reads of a file",
                MAX_FILE_BYTES >> 20
            ),
            _ => return CookError::io(&path, "read", &error),
        };
        CookError::Config {
            path: found.to_string(),
            reason,
        }
    })
}

/// Reads the cook's own output `path`, below `out`: a regular file of at
/// most [`MAX_FILE_BYTES`].
fn read_output(out: &Path, path: &str) -> io::Result<Vec<u8>> {
    read_regular(&out.join(path), MAX_FILE_BYTES)
}

/// Writes `bytes` as `path` below `out`, through a file beside it that is
/// then renamed, so that a cook stopped halfway leaves no file half
/// written under the output's name. A file that holds `bytes` already is
/// left as it is, keeping its time of change, which is what a game that
/// reloads changed files watches (ADR-0042).
fn write(out: &Path, path: &str, bytes: &[u8]) -> Result<(), CookError> {
    let target = out.join(path);
    let same = fs::metadata(&target)
        .is_ok_and(|file| file.is_file() && file.len() == bytes.len() as u64)
        && read_output(out, path).is_ok_and(|old| old == bytes)
        && named_as(&target);
    if same {
        return Ok(());
    }
    if let Some(folder) = target.parent() {
        fs::create_dir_all(folder).map_err(|error| CookError::io(folder, "create", &error))?;
    }
    let temporary = out.join(format!("{path}.tmp"));
    fs::write(&temporary, bytes).map_err(|error| CookError::io(&temporary, "write", &error))?;
    fs::rename(&temporary, &target).map_err(|error| CookError::io(&target, "write", &error))
}

/// Whether the file at `path` has that name in its folder, byte for byte.
/// A system that ignores case, or a Unicode form, opens a file of another
/// spelling under `path`; writing then stores the name the cook gives it,
/// which the cook's removal of files no job wrote compares byte for byte.
fn named_as(path: &Path) -> bool {
    path.parent()
        .zip(path.file_name())
        .is_some_and(|(folder, name)| {
            fs::read_dir(folder).is_ok_and(|mut entries| {
                entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() == name))
            })
        })
}

/// An Aseprite export, read, with the sheet it takes and its sidecar's
/// settings.
struct ExportFile<'p> {
    file: &'p Source,
    sidecar: Option<&'p Source>,
    sheet: &'p Source,
    export: aseprite::Export,
    sprite: Sprite,
}

/// A BMFont font, read, with the pages it takes, by id.
struct FontFile<'p> {
    file: &'p Source,
    pages: Vec<&'p Source>,
    font: bmfont::Font,
}

/// One atlas group's files: its images that no export or font takes, with
/// their sidecars, its exports and fonts (indices), and its folders'
/// settings.
#[derive(Default)]
struct Group<'p> {
    images: Vec<(&'p Source, Option<&'p Source>)>,
    exports: Vec<usize>,
    fonts: Vec<usize>,
    configs: Vec<Source>,
}

/// An LDtk project, read, with its levels and the tile sets they draw.
struct ProjectFile<'p> {
    file: &'p Source,
    /// Its tile sets, as it defines them.
    tilesets: Vec<ldtk::TilesetDef>,
    /// Its levels, each with its layers, from the project or its level file.
    levels: Vec<level::LevelSource>,
    /// The tile sets its levels draw.
    images: Vec<TileImage<'p>>,
    /// Their images' bytes, by path, each read once for its hash and its
    /// size, however many tile sets take it.
    pngs: BTreeMap<String, Vec<u8>>,
    /// Every file its job reads.
    inputs: Inputs,
}

/// A tile set that a project's levels draw, and its image.
struct TileImage<'p> {
    uid: i64,
    /// Its place in its project's tile sets.
    def: usize,
    image: &'p Source,
    /// The atlas file and the sprite the image cooks to.
    atlas: String,
    sprite: String,
    /// Its sidecar's tiles.
    tiles: (u32, u32),
}

/// What the cook found that the LDtk projects' levels draw from or spawn,
/// by asset path.
struct Found<'a, 'p> {
    source: &'a Path,
    images: &'a BTreeMap<&'p str, &'p (Source, Option<Source>)>,
    /// The images an export or a font takes, and which.
    claims: &'a BTreeMap<String, String>,
    sprites: &'a BTreeMap<String, Sprite>,
    /// Which group each folder's images join, if not its own.
    joins: &'a BTreeMap<String, String>,
    /// Each folder's `atlas.jsonc`.
    configs: &'a BTreeMap<String, Source>,
    /// The prefabs, by name.
    prefabs: &'a BTreeMap<String, &'p Source>,
}

/// A sound's job: its name, which its output's path is made of, its WAV and
/// sidecar, and how to cook it.
struct SoundJob<'p> {
    job: String,
    file: &'p Source,
    sidecar: Option<&'p Source>,
    settings: Settings,
}

/// The job of the sound `file`, its path without `.wav`, cooked with
/// `settings`: an asset path, as the cache keeps it, and so is its output.
fn sound_job(file: &Source, settings: &Settings) -> Result<String, CookError> {
    let job = stem(&file.path).to_string();
    if !AssetPath::new(&job).is_ok_and(|checked| checked.as_str() == job) {
        return Err(CookError::BadPath {
            path: file.found.clone(),
            reason: "its name without `.wav` ends in a dot or a space",
        });
    }
    // `.kpcm` is a byte longer than `.wav`.
    if AssetPath::new(&sound::output(&job, settings.encoding)).is_err() {
        return Err(CookError::BadPath {
            path: file.found.clone(),
            reason: "its output, with `.kpcm` for `.wav`, would be longer than 1024 bytes",
        });
    }
    Ok(job)
}

/// What a file of a folder makes: a sprite of an image, an export or a font.
#[derive(Clone, Copy)]
enum Made<'p> {
    Image(&'p (Source, Option<Source>)),
    Export(usize),
    Font(usize),
}

/// Cooks the files below `source` into `out`, which it makes if needed.
///
/// Each atlas group is a job, and so is each sound, each data file, tables
/// too, and each LDtk project. A job is skipped when the cache in `out`
/// says the same cooker cooked the same files (by their hashes) into files
/// still there as it wrote them, unless [`Options::force`] says to cook
/// everything. Then every file below `out/atlas`, `out/audio`, `out/data`
/// or `out/levels` that no job wrote is removed, then the pack, [`PACK`], is made of the files the jobs
/// wrote, and the cache last. Each file, as every output, is written only
/// when its bytes change, so a cook that changes nothing writes no file
/// (ADR-0042).
///
/// # Errors
///
/// A [`CookError`] saying which file is wrong, or could not be read or
/// written. An error before the jobs are cooked leaves `out` as it was, and
/// makes no folder. One while they are leaves the files of the jobs cooked
/// before it written, and the cache as it was. One while stale files are
/// removed, or the pack is made or written, can leave some of the stale
/// files there, and the pack and the cache as they were; one while the
/// cache is written leaves the new pack beside the old cache, which the
/// next cook writes anew. Two paths of one hash in the pack are a
/// [`CookError::OutputCollision`].
pub fn cook(source: &Path, out: &Path, options: &Options) -> Result<Report, CookError> {
    run(source, out, options, Mode::Cook)
}

/// Checks which jobs a [`cook`] of the files below `source` into `out`
/// would cook, and writes nothing: each job of the [`Report`] is
/// [`JobState::Fresh`], when the cook would leave it as it is, or
/// [`JobState::Stale`]. With [`Options::force`], every job is stale. It
/// reads every source file, and each fresh job's outputs, as a cook does,
/// and runs the same checks of what they say before the jobs, but cooks
/// nothing: so a file that only its job's cooking refuses, such as a data
/// file that is not JSON, makes its job stale, not an error.
///
/// An output folder that is not there makes every job stale, and is not
/// made.
///
/// # Errors
///
/// A [`CookError`], as [`cook`] gives it before it cooks the jobs.
pub fn check(source: &Path, out: &Path, options: &Options) -> Result<Report, CookError> {
    run(source, out, options, Mode::Check)
}

/// Cooks, or checks, the files below `source` into `out`, as [`cook`] and
/// [`check`] say.
fn run(source: &Path, out: &Path, options: &Options, mode: Mode) -> Result<Report, CookError> {
    let source = fs::canonicalize(source).map_err(|error| CookError::io(source, "open", &error))?;
    let resolved = resolve(out)?;
    if resolved.starts_with(&source) || source.starts_with(&resolved) {
        return Err(CookError::Overlap {
            source,
            out: resolved,
        });
    }

    let plan = scan::plan(&scan::walk(&source)?)?;
    let mut report = Report {
        skipped: plan.skipped.clone(),
        ..Report::default()
    };
    let mut reads: BTreeMap<String, Read> = BTreeMap::new();

    // The exports and the fonts, read, and the images they take as their
    // sheets and pages, which are then sprites of no one's.
    let images: BTreeMap<&str, &(Source, Option<Source>)> = plan
        .images
        .iter()
        .map(|entry| (entry.0.path.as_str(), entry))
        .collect();
    let mut claims: BTreeMap<String, String> = BTreeMap::new();
    let mut exports = Vec::with_capacity(plan.exports.len());
    for (file, sidecar) in &plan.exports {
        let bytes = &take(&source, &mut reads, file)?.bytes;
        let export = aseprite::parse(utf8(bytes, file)?, Limits::default()).map_err(|error| {
            CookError::Decode {
                path: file.path.clone(),
                error,
            }
        })?;
        let sheet = claim(&images, &mut claims, file, &export.image, "sheet")?;
        let sprite = match sidecar {
            Some(sidecar) => {
                let bytes = &take(&source, &mut reads, sidecar)?.bytes;
                let config = |reason| CookError::Config {
                    path: sidecar.found.clone(),
                    reason,
                };
                let sprite = config::sprite(bytes).map_err(config)?;
                if sprite.layout != Layout::Whole {
                    return Err(config(
                        "an Aseprite export's frames come from its JSON: its sidecar takes no `frames` or `tiles`"
                            .to_string(),
                    ));
                }
                sprite
            }
            None => Sprite::default(),
        };
        exports.push(ExportFile {
            file,
            sidecar: sidecar.as_ref(),
            sheet,
            export,
            sprite,
        });
    }
    let mut fonts = Vec::with_capacity(plan.fonts.len());
    for file in &plan.fonts {
        let bytes = &take(&source, &mut reads, file)?.bytes;
        let font = bmfont::parse(utf8(bytes, file)?, Limits::default()).map_err(|error| {
            CookError::Decode {
                path: file.path.clone(),
                error,
            }
        })?;
        let pages = font
            .pages
            .iter()
            .map(|page| claim(&images, &mut claims, file, page, "page"))
            .collect::<Result<Vec<_>, _>>()?;
        fonts.push(FontFile { file, pages, font });
    }

    // What each folder makes, by the folder of the file that makes it.
    let mut made: Vec<(&str, &str, &Source, Made<'_>)> = Vec::new();
    for entry in &plan.images {
        if !claims.contains_key(&entry.0.path) {
            let file = &entry.0;
            made.push((
                folder(&file.path),
                stem(&file.path),
                file,
                Made::Image(entry),
            ));
        }
    }
    for (index, export) in exports.iter().enumerate() {
        let file = export.file;
        made.push((
            folder(&file.path),
            stem(&file.path),
            file,
            Made::Export(index),
        ));
    }
    for (index, font) in fonts.iter().enumerate() {
        let file = font.file;
        made.push((
            folder(&file.path),
            stem(&file.path),
            file,
            Made::Font(index),
        ));
    }

    // Which group each folder's files join.
    let mut joins: BTreeMap<String, String> = BTreeMap::new();
    let folders: BTreeSet<&str> = made.iter().map(|&(here, ..)| here).collect();
    let mut configs: BTreeMap<String, Source> = BTreeMap::new();
    for config in &plan.configs {
        let here = folder(&config.path);
        if !folders.contains(here) {
            report.warnings.push(format!(
                "`{}` is in a folder with no image, export or font, so it does nothing",
                config.found
            ));
            continue;
        }
        let bytes = &take(&source, &mut reads, config)?.bytes;
        let group = config::folder(bytes).map_err(|reason| CookError::Config {
            path: config.found.clone(),
            reason,
        })?;
        joins.insert(here.to_string(), group.unwrap_or_else(|| here.to_string()));
        configs.insert(here.to_string(), config.clone());
    }

    let mut groups: BTreeMap<String, Group<'_>> = BTreeMap::new();
    let mut sprites: BTreeMap<String, Sprite> = BTreeMap::new();
    let mut names: BTreeMap<&str, &Source> = BTreeMap::new();
    for &(here, name, file, what) in &made {
        if let Some(first) = names.insert(name, file) {
            return Err(CookError::SpriteNameTaken {
                name: name.to_string(),
                first: first.found.clone(),
                second: file.found.clone(),
            });
        }
        let group_name = joins.get(here).cloned().unwrap_or_else(|| here.to_string());
        let group = groups.entry(group_name).or_default();
        if let Some(config) = configs.get(here)
            && !group.configs.contains(config)
        {
            group.configs.push(config.clone());
        }
        match what {
            Made::Image((image, sidecar)) => {
                let sprite = match sidecar {
                    Some(sidecar) => {
                        let bytes = &take(&source, &mut reads, sidecar)?.bytes;
                        config::sprite(bytes).map_err(|reason| CookError::Config {
                            path: sidecar.found.clone(),
                            reason,
                        })?
                    }
                    None => Sprite::default(),
                };
                sprites.insert(image.path.clone(), sprite);
                group.images.push((image, sidecar.as_ref()));
            }
            Made::Export(index) => group.exports.push(index),
            Made::Font(index) => group.fonts.push(index),
        }
    }
    // The data files, tables too, by their jobs' names, which are their
    // outputs'.
    let mut tables = Tables::of(&plan, &source, &mut reads)?;
    let mut data: Vec<(String, &Source)> = plan
        .data
        .iter()
        .map(|file| (stem(&file.path).to_string(), file))
        .chain(tables.files().map(|(job, file)| (job.to_string(), file)))
        .collect();
    data.sort();
    // The sounds, by their jobs' names, which are their outputs' too, each
    // with how its sidecar, or its folder, says to cook it.
    let mut sounds: Vec<SoundJob<'_>> = Vec::new();
    for (file, sidecar) in &plan.sounds {
        let given = match sidecar {
            Some(sidecar) => {
                let bytes = &take(&source, &mut reads, sidecar)?.bytes;
                config::sound(bytes).map_err(|reason| CookError::Config {
                    path: sidecar.found.clone(),
                    reason,
                })?
            }
            None => config::Sound::default(),
        };
        let settings = Settings::of(&file.path, &given);
        sounds.push(SoundJob {
            job: sound_job(file, &settings)?,
            settings,
            file,
            sidecar: sidecar.as_ref(),
        });
    }
    sounds.sort_by(|a, b| a.job.cmp(&b.job));
    let font_names: Vec<&str> = fonts.iter().map(|font| stem(&font.file.path)).collect();
    let mut outputs: Vec<String> = data.iter().map(|(job, _)| format!("{job}.kbj")).collect();
    outputs.extend(
        sounds
            .iter()
            .map(|sound| sound::output(&sound.job, sound.settings.encoding)),
    );
    check_names(&groups, &sprites, &font_names, &outputs)?;

    // The LDtk projects, their level files, and what their levels draw and
    // spawn.
    let prefabs: BTreeMap<String, &Source> = plan
        .data
        .iter()
        .filter_map(|file| prefab_name(&file.path).map(|name| (name.to_string(), file)))
        .collect();
    let found = Found {
        source: &source,
        images: &images,
        claims: &claims,
        sprites: &sprites,
        joins: &joins,
        configs: &configs,
        prefabs: &prefabs,
    };
    let mut projects = projects(&found, &plan, &mut reads)?;
    // In name order, as the other jobs are; the scan refused names that
    // differ only in case, so no two are one.
    projects.sort_by(|a, b| stem(&a.file.path).cmp(stem(&b.file.path)));
    let prefab_names: BTreeSet<String> = prefabs.keys().cloned().collect();

    let out = match mode {
        Mode::Cook => {
            fs::create_dir_all(&resolved)
                .map_err(|error| CookError::io(&resolved, "create", &error))?;
            fs::canonicalize(&resolved).map_err(|error| CookError::io(&resolved, "open", &error))?
        }
        // An output folder that is not there holds no cache, and is not
        // made: every job is stale.
        Mode::Check => match fs::canonicalize(&resolved) {
            Ok(out) => out,
            Err(error) if error.kind() == io::ErrorKind::NotFound => resolved.clone(),
            Err(error) => return Err(CookError::io(&resolved, "open", &error)),
        },
    };
    let previous = match read_output(&out, CACHE) {
        Ok(bytes) => Cache::read(&bytes).unwrap_or_else(|why| {
            let then = match mode {
                Mode::Cook => "every job is cooked again",
                Mode::Check => "every job is stale",
            };
            report.warnings.push(format!(
                "the cache `{CACHE}` cannot be used, so {then}: {why}"
            ));
            Cache::default()
        }),
        Err(_) => Cache::default(),
    };
    let fresh = !options.force && previous.cooker == options.cooker && previous.options == OPTIONS;
    let mut cache = Cache {
        cooker: options.cooker.clone(),
        options: OPTIONS.to_string(),
        jobs: BTreeMap::new(),
    };

    for (name, group) in &groups {
        let job = format!("{ATLAS}/{name}");
        // Each file is read once: its hash and what is cooked come from the
        // same bytes. The PNGs: its images, its exports' sheets and its
        // fonts' pages, each taken by one at most.
        let mut inputs = Inputs::default();
        let mut pngs: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        let read_pngs = group
            .images
            .iter()
            .map(|&(image, _)| (image, Role::Image))
            .chain(
                group
                    .exports
                    .iter()
                    .map(|&index| (exports[index].sheet, Role::Sheet)),
            )
            .chain(
                group
                    .fonts
                    .iter()
                    .flat_map(|&index| fonts[index].pages.iter().map(|&page| (page, Role::Page))),
            );
        for (image, role) in read_pngs {
            let bytes = read(&source, &image.found)?;
            inputs.add(image, fnv1a64(&bytes), role);
            pngs.insert(&image.path, bytes);
        }
        // The files read before: sidecars, exports, fonts, settings.
        let others = group
            .images
            .iter()
            .filter_map(|&(_, sidecar)| Some((sidecar?, Role::Sidecar)))
            .chain(group.exports.iter().flat_map(|&index| {
                let export = &exports[index];
                std::iter::once((export.file, Role::Export))
                    .chain(export.sidecar.map(|sidecar| (sidecar, Role::Sidecar)))
            }))
            .chain(
                group
                    .fonts
                    .iter()
                    .map(|&index| (fonts[index].file, Role::Font)),
            )
            .chain(group.configs.iter().map(|config| (config, Role::Group)));
        for (file, role) in others {
            inputs.add(file, reads[&file.path].hash, role);
        }
        let hashes = inputs.hashes();
        if let Some(kept) = kept(&previous, &job, &hashes, &out, fresh) {
            report.jobs.push(JobReport {
                name: job.clone(),
                kind: Kind::Atlas,
                state: JobState::Fresh,
                files: kept.outputs.len(),
                counts: None,
                inputs: inputs.report(),
            });
            cache.jobs.insert(job, kept.clone());
            continue;
        }
        if mode == Mode::Check {
            report.jobs.push(stale(job, Kind::Atlas, &inputs));
            continue;
        }

        // What a font's sprite has: no sidecar.
        let plain = Sprite::default();
        let mut members: Vec<atlas::Member<'_>> = Vec::new();
        for &(image, _) in &group.images {
            members.push(atlas::Member {
                name: stem(&image.path),
                kind: atlas::Kind::Image {
                    png: (&image.path, &pngs[image.path.as_str()]),
                },
                sprite: &sprites[&image.path],
            });
        }
        for &index in &group.exports {
            let export = &exports[index];
            members.push(atlas::Member {
                name: stem(&export.file.path),
                kind: atlas::Kind::Export {
                    path: &export.file.path,
                    export: &export.export,
                    sheet: (&export.sheet.path, &pngs[export.sheet.path.as_str()]),
                },
                sprite: &export.sprite,
            });
        }
        for &index in &group.fonts {
            let font = &fonts[index];
            members.push(atlas::Member {
                name: stem(&font.file.path),
                kind: atlas::Kind::Font {
                    path: &font.file.path,
                    font: &font.font,
                    pages: font
                        .pages
                        .iter()
                        .map(|page| (page.path.as_str(), pngs[page.path.as_str()].as_slice()))
                        .collect(),
                },
                sprite: &plain,
            });
        }
        let cooked = atlas::cook(name, &members)?;
        report.warnings.extend(cooked.warnings);
        for (path, bytes) in pages_first(name, &cooked.files) {
            write(&out, path, bytes)?;
        }
        let outputs: Vec<(String, u64)> = cooked
            .files
            .iter()
            .map(|(path, bytes)| (path.clone(), fnv1a64(bytes)))
            .collect();
        report.jobs.push(JobReport {
            name: job.clone(),
            kind: Kind::Atlas,
            state: JobState::Cooked,
            files: outputs.len(),
            counts: Some(Counts::Atlas {
                sprites: cooked.sprites,
                pages: cooked.pages,
                clips: cooked.clips,
                fonts: cooked.fonts,
            }),
            inputs: inputs.report(),
        });
        cache.jobs.insert(
            job,
            Job {
                inputs: hashes,
                outputs,
            },
        );
    }

    // Each sound: a WAV below `audio/`, written as PCM16 or QOA at its path.
    for SoundJob {
        job,
        file,
        sidecar,
        settings,
    } in sounds
    {
        let output = sound::output(&job, settings.encoding);
        let bytes = read(&source, &file.found)?;
        let mut inputs = Inputs::default();
        let role = if sound::is_music(&file.path, settings.encoding) {
            Role::Music
        } else {
            Role::Sound
        };
        inputs.add(file, fnv1a64(&bytes), role);
        if let Some(sidecar) = sidecar {
            // Read with the sidecars, before the jobs.
            let hash = reads
                .get(&sidecar.path)
                .expect("a sound's sidecar is read before the jobs")
                .hash;
            inputs.add(sidecar, hash, Role::Sidecar);
        }
        let hashes = inputs.hashes();
        if let Some(kept) = kept(&previous, &job, &hashes, &out, fresh) {
            report.jobs.push(JobReport {
                name: job.clone(),
                kind: Kind::Sound,
                state: JobState::Fresh,
                files: kept.outputs.len(),
                counts: None,
                inputs: inputs.report(),
            });
            cache.jobs.insert(job, kept.clone());
            continue;
        }
        if mode == Mode::Check {
            report.jobs.push(stale(job, Kind::Sound, &inputs));
            continue;
        }
        let cooked = sound::cook(&file.path, &file.found, &bytes, &settings, &output)?;
        drop(bytes);
        write(&out, &output, &cooked.file)?;
        report.warnings.extend(cooked.warnings);
        report.jobs.push(JobReport {
            name: job.clone(),
            kind: Kind::Sound,
            state: JobState::Cooked,
            files: 1,
            counts: Some(Counts::Sound {
                encoding: settings.encoding,
                frames: cooked.frames,
                sample_rate: settings.rate,
            }),
            inputs: inputs.report(),
        });
        cache.jobs.insert(
            job,
            Job {
                inputs: hashes,
                outputs: vec![(output, fnv1a64(&cooked.file))],
            },
        );
    }

    // Each data file: JSONC, or a table, written as KBJ below `data/`, at
    // its path.
    for (job, file) in data {
        let output = format!("{job}.kbj");
        // A table's bytes, and those of the tables it refers to, were read
        // before the jobs.
        let (bytes, inputs) = if tables.has(&job) {
            (None, tables.inputs(&job, &reads))
        } else {
            let bytes = read(&source, &file.found)?;
            let mut inputs = Inputs::default();
            let role = if prefab_name(&file.path).is_some() {
                Role::Prefab
            } else {
                Role::Data
            };
            inputs.add(file, fnv1a64(&bytes), role);
            (Some(bytes), inputs)
        };
        let hashes = inputs.hashes();
        if let Some(kept) = kept(&previous, &job, &hashes, &out, fresh) {
            report.jobs.push(JobReport {
                name: job.clone(),
                kind: Kind::Data,
                state: JobState::Fresh,
                files: kept.outputs.len(),
                counts: None,
                inputs: inputs.report(),
            });
            cache.jobs.insert(job, kept.clone());
            continue;
        }
        if mode == Mode::Check {
            report.jobs.push(stale(job, Kind::Data, &inputs));
            continue;
        }
        let value = match &bytes {
            Some(bytes) => data_value(file, bytes)?,
            None => tables.cook(&job, &reads)?,
        };
        let encoded =
            kbj::encode(&value, Limits::default()).map_err(|error| CookError::Encode {
                path: output.clone(),
                error,
            })?;
        write(&out, &output, &encoded)?;
        report.jobs.push(JobReport {
            name: job.clone(),
            kind: Kind::Data,
            state: JobState::Cooked,
            files: 1,
            counts: Some(Counts::Data),
            inputs: inputs.report(),
        });
        cache.jobs.insert(
            job,
            Job {
                inputs: hashes,
                outputs: vec![(output, fnv1a64(&encoded))],
            },
        );
    }

    // Each LDtk project: its levels, each written as a level file.
    for project in &projects {
        let job = format!("{LDTK}/{}", stem(&project.file.path));
        let hashes = project.inputs.hashes();
        if let Some(kept) = kept(&previous, &job, &hashes, &out, fresh) {
            report.jobs.push(JobReport {
                name: job.clone(),
                kind: Kind::Levels,
                state: JobState::Fresh,
                files: kept.outputs.len(),
                counts: None,
                inputs: project.inputs.report(),
            });
            cache.jobs.insert(job, kept.clone());
            continue;
        }
        if mode == Mode::Check {
            report.jobs.push(stale(job, Kind::Levels, &project.inputs));
            continue;
        }
        let mut sizes: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
        for (path, bytes) in &project.pngs {
            let pixels =
                png::decode(bytes, atlas::source_limits()).map_err(|error| CookError::Decode {
                    path: path.clone(),
                    error,
                })?;
            sizes.insert(path, (pixels.width, pixels.height));
        }
        let mut tilesets = BTreeMap::new();
        for image in &project.images {
            let set = level::tileset(
                &project.file.found,
                image.def,
                &project.tilesets[image.def],
                (image.atlas.clone(), image.sprite.clone()),
                sizes[image.image.path.as_str()],
                image.tiles,
            )?;
            tilesets.insert(image.uid, set);
        }
        let cooked = level::cook(&project.levels, &tilesets, &prefab_names)?;
        report.warnings.extend(cooked.warnings);
        let mut outputs = Vec::with_capacity(cooked.files.len());
        for (path, bytes) in &cooked.files {
            write(&out, path, bytes)?;
            outputs.push((path.clone(), fnv1a64(bytes)));
        }
        report.jobs.push(JobReport {
            name: job.clone(),
            kind: Kind::Levels,
            state: JobState::Cooked,
            files: outputs.len(),
            counts: Some(Counts::Levels {
                levels: cooked.files.len(),
                entities: cooked.entities,
            }),
            inputs: project.inputs.report(),
        });
        cache.jobs.insert(
            job,
            Job {
                inputs: hashes,
                outputs,
            },
        );
    }
    if mode == Mode::Check {
        return Ok(report);
    }

    let written: BTreeSet<String> = cache
        .jobs
        .values()
        .flat_map(|job| job.outputs.iter().map(|(path, _)| path.clone()))
        .collect();
    for owned in [ATLAS, AUDIO, DATA, LEVELS] {
        remove_others(&out, owned, &written)?;
    }
    // The pack of what the cache lists, as the jobs left it: written only
    // when its bytes change, as every output is, so that a cook that
    // changes nothing leaves it as it was.
    let mut packed = Vec::with_capacity(written.len());
    for path in &written {
        packed.push((
            path.clone(),
            read_output(&out, path)
                .map_err(|error| CookError::io(out.join(path), "read", &error))?,
        ));
    }
    write(&out, PACK, &kpak::write(&packed)?)?;
    let bytes = cache.write().map_err(|error| CookError::Encode {
        path: CACHE.to_string(),
        error,
    })?;
    write(&out, CACHE, &bytes)?;
    Ok(report)
}

/// The value of the data file `file`, whose `bytes` are JSONC, checked as
/// the files of its folder are: as a prefab, a particle emitter or a UI
/// style.
fn data_value(file: &Source, bytes: &[u8]) -> Result<json::Value, CookError> {
    let value =
        json::parse(utf8(bytes, file)?, Limits::default()).map_err(|error| CookError::Decode {
            path: file.path.clone(),
            error,
        })?;
    if let Some(name) = prefab_name(&file.path) {
        let read = prefab::read(&value).map_err(|error| CookError::Decode {
            path: file.path.clone(),
            error,
        })?;
        if read.name != name {
            return Err(CookError::Config {
                path: file.found.clone(),
                reason: format!(
                    "the prefab `{}` is in the file of the prefab `{name}`: a prefab's file is named for it",
                    read.name
                ),
            });
        }
    }
    if file.path.starts_with(PARTICLES) {
        emitter::read(&value).map_err(|error| CookError::Decode {
            path: file.path.clone(),
            error,
        })?;
    }
    if file.path.starts_with(UI_STYLES) {
        ui_style::read(&value).map_err(|error| CookError::Decode {
            path: file.path.clone(),
            error,
        })?;
    }
    Ok(value)
}

/// The cache's entry for `job`, if it may be kept: `fresh` (not forced, and
/// the same cooker and options), the same inputs, and its outputs still
/// there as it wrote them.
fn kept<'c>(
    previous: &'c Cache,
    job: &str,
    inputs: &Hashes,
    out: &Path,
    fresh: bool,
) -> Option<&'c Job> {
    previous.jobs.get(job).filter(|kept| {
        fresh
            && kept.inputs == *inputs
            && kept.outputs.iter().all(|(path, hash)| {
                read_output(out, path).is_ok_and(|bytes| fnv1a64(&bytes) == *hash)
            })
    })
}

/// The report of the job `name`, of `kind`, which a check found stale.
fn stale(name: String, kind: Kind, inputs: &Inputs) -> JobReport {
    JobReport {
        name,
        kind,
        state: JobState::Stale,
        files: 0,
        counts: None,
        inputs: inputs.report(),
    }
}

/// The files of the atlas group `group`'s job in the order they are
/// written: the pages, then the atlas file, which names them, then the
/// fonts' files, which name the atlas file's sprites, each kind in path
/// order. A game that reloads what changed never reads a file naming one
/// not written yet (ADR-0042).
fn pages_first<'f>(group: &str, files: &'f [(String, Vec<u8>)]) -> Vec<&'f (String, Vec<u8>)> {
    let atlas = format!("{ATLAS}/{group}.kbj");
    let rank = |path: &str| {
        if path.ends_with(".qoi") {
            0
        } else if path == atlas {
            1
        } else {
            2
        }
    };
    let mut order: Vec<&(String, Vec<u8>)> = files.iter().collect();
    order.sort_by_key(|(path, _)| rank(path));
    order
}

/// `bytes` as text, or an error naming `file`.
fn utf8<'b>(bytes: &'b [u8], file: &Source) -> Result<&'b str, CookError> {
    std::str::from_utf8(bytes).map_err(|_| CookError::Config {
        path: file.found.clone(),
        reason: "it is not UTF-8".to_string(),
    })
}

/// The image `name` beside `by`, an export or a font that names it as its
/// `what` (sheet or page), taken for `by`: it must be a file name, of a PNG
/// the scan found, with no sidecar, that nothing else takes. Names are
/// matched as asset paths, so that a name's case does not matter.
fn claim<'p>(
    images: &BTreeMap<&str, &'p (Source, Option<Source>)>,
    claims: &mut BTreeMap<String, String>,
    by: &Source,
    name: &str,
    what: &str,
) -> Result<&'p Source, CookError> {
    let config = |reason| CookError::Config {
        path: by.found.clone(),
        reason,
    };
    if name.contains(['/', '\\']) {
        return Err(config(format!(
            "its {what} `{name}` must be a file name, of a PNG beside it"
        )));
    }
    let joined = format!("{}/{name}", folder(&by.path));
    let path = AssetPath::new(&joined)
        .map_err(|error| config(format!("its {what} `{name}` cannot be an asset: {error}")))?;
    let Some((image, sidecar)) = images.get(path.as_str()).map(|entry| (&entry.0, &entry.1)) else {
        return Err(config(format!(
            "its {what} `{name}` is not a PNG the cook found beside it"
        )));
    };
    if let Some(sidecar) = sidecar {
        return Err(CookError::Config {
            path: sidecar.found.clone(),
            reason: format!(
                "`{}` is the {what} of `{}`, so it takes no sidecar of its own",
                image.found, by.found
            ),
        });
    }
    if let Some(first) = claims.insert(image.path.clone(), by.found.clone()) {
        return Err(CookError::Claimed {
            path: image.found.clone(),
            first,
            second: by.found.clone(),
        });
    }
    Ok(image)
}

/// The name of the prefab of the data file `path`, an asset path: its stem,
/// if it is directly in `data/prefabs/`.
fn prefab_name(path: &str) -> Option<&str> {
    path.strip_prefix(PREFABS)
        .and_then(|name| name.strip_suffix(scan::DATA))
        .filter(|name| !name.contains('/'))
}

/// An error at the member `at` of `file`'s.
fn fault(file: &Source, at: &str, reason: impl std::fmt::Display) -> CookError {
    level::fault(&file.found, at, reason)
}

/// Reads the LDtk projects of `plan` and the level files they save their
/// levels in, checks what the cook refuses before it cooks, and finds what
/// each project's job reads: its level files, the images, sidecars and
/// folders' settings of the tile sets its levels draw, and the prefabs its
/// entities spawn.
///
/// # Errors
///
/// [`CookError::Decode`] for a project or level file the LDtk reader
/// refuses; [`CookError::Config`] for a project that saves files beside
/// itself, a level whose name cannot name its file or names another's, a
/// path that leaves the source folder or names a file the cook did not
/// find, a tile set that a level draws whose image is not a tile set, a
/// level file of the wrong level, of two levels, or of none.
fn projects<'p>(
    found: &Found<'_, 'p>,
    plan: &'p Plan,
    reads: &mut BTreeMap<String, Read>,
) -> Result<Vec<ProjectFile<'p>>, CookError> {
    let apart: BTreeMap<&str, &Source> = plan
        .ldtk_levels
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    // Each level file's project, as found, and each level file's level.
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    let mut outputs: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut projects = Vec::with_capacity(plan.projects.len());
    for file in &plan.projects {
        // Its job's name is an asset path, as the cache keeps it.
        let job = format!("{LDTK}/{}", stem(&file.path));
        if !AssetPath::new(&job).is_ok_and(|checked| checked.as_str() == job) {
            return Err(CookError::BadPath {
                path: file.found.clone(),
                reason: "its name without `.ldtk` ends in a dot or a space",
            });
        }
        let mut project = {
            let bytes = &take(found.source, reads, file)?.bytes;
            ldtk::parse_project(utf8(bytes, file)?, Limits::default()).map_err(|error| {
                CookError::Decode {
                    path: file.path.clone(),
                    error,
                }
            })?
        };
        // What LDtk would save beside the project, the cook would find.
        for (on, member, what, fix) in [
            (
                project.backup_on_save,
                "backupOnSave",
                "backups",
                "turn it off",
            ),
            (
                project.simplified_export,
                "simplifiedExport",
                "a simplified export",
                "turn it off",
            ),
            (
                project.image_export != ImageExport::None,
                "imageExportMode",
                "images of its layers or levels",
                "set it to `None`",
            ),
            (
                project.export_tiled,
                "exportTiled",
                "a Tiled export",
                "turn it off",
            ),
        ] {
            if on {
                return Err(fault(
                    file,
                    member,
                    format!(
                        "it saves {what} beside itself, which the cook would find among the sources: {fix}"
                    ),
                ));
            }
        }
        let mut inputs = Inputs::default();
        inputs.add(file, reads[&file.path].hash, Role::Project);

        // The project's definitions indexed once, for all its level files.
        let reader = ldtk::LevelReader::new(&project);
        let mut levels = Vec::with_capacity(project.levels.len());
        for (index, known) in project.levels.iter().enumerate() {
            let identifier = &known.identifier;
            let Some(output) = level::file_name(identifier) else {
                return Err(fault(
                    file,
                    &format!("levels[{index}].identifier"),
                    format!(
                        "the level `{identifier}` would be `levels/{}.klvl`: a level's name in snake_case is lowercase letters, digits and `_`, and names a file",
                        level::snake_case(identifier)
                    ),
                ));
            };
            if let Some((other, theirs)) =
                outputs.insert(output.clone(), (file.found.clone(), identifier.clone()))
            {
                return Err(fault(
                    file,
                    &format!("levels[{index}].identifier"),
                    format!(
                        "the level `{identifier}` would be `{output}`, as the level `{theirs}` of `{other}` would"
                    ),
                ));
            }
            let source = match &known.external_path {
                None => level::LevelSource {
                    found: file.found.clone(),
                    at: format!("levels[{index}]."),
                    output,
                    level: known.clone(),
                },
                Some(relative) => {
                    let at = format!("levels[{index}].externalRelPath");
                    let path = level::resolve(folder(&file.path), relative)
                        .map_err(|why| fault(file, &at, why))?;
                    let Some(&level_file) = apart.get(path.as_str()) else {
                        return Err(fault(
                            file,
                            &at,
                            format!(
                                "the level `{identifier}` is saved in `{relative}`, which is not a level file the cook found"
                            ),
                        ));
                    };
                    if let Some(first) = owners.insert(level_file.path.clone(), file.found.clone())
                    {
                        let reason = if first == file.found {
                            format!(
                                "two levels of `{first}` are saved here: a level file holds one level"
                            )
                        } else {
                            format!(
                                "`{first}` saves a level here, and so does `{}`: a level file holds one level",
                                file.found
                            )
                        };
                        return Err(fault(level_file, "", reason));
                    }
                    let read = take(found.source, reads, level_file)?;
                    inputs.add(level_file, read.hash, Role::Level);
                    let level = reader
                        .parse(utf8(&read.bytes, level_file)?, Limits::default())
                        .map_err(|error| CookError::Decode {
                            path: level_file.path.clone(),
                            error,
                        })?;
                    if level.iid != known.iid {
                        return Err(fault(
                            level_file,
                            "iid",
                            format!(
                                "it is the level of iid {:?}, and `{}` saves its level `{identifier}`, of iid {:?}, here",
                                level.iid, file.found, known.iid
                            ),
                        ));
                    }
                    level::LevelSource {
                        found: level_file.found.clone(),
                        at: String::new(),
                        output,
                        level,
                    }
                }
            };
            levels.push(source);
        }

        // The tile sets the levels draw, and their images.
        let places: BTreeMap<i64, usize> = project
            .tilesets
            .iter()
            .enumerate()
            .map(|(index, tileset)| (tileset.uid, index))
            .collect();
        let drawn: BTreeSet<i64> = levels
            .iter()
            .flat_map(|source| source.level.layers.iter().flatten())
            .filter(|layer| level::drawn(layer))
            .filter_map(|layer| layer.tileset)
            .collect();
        let mut images = Vec::with_capacity(drawn.len());
        let mut pngs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for uid in drawn {
            // The reader checked that each layer's tile set is defined.
            let Some(&def) = places.get(&uid) else {
                continue;
            };
            let tileset = &project.tilesets[def];
            let named = &tileset.identifier;
            let at = format!("defs.tilesets[{def}].relPath");
            let relative = match &tileset.rel_path {
                Some(relative) if !tileset.embedded => relative,
                _ => {
                    return Err(fault(
                        file,
                        &at,
                        format!(
                            "the tile set `{named}` has no image of the project's, and a layer the cook draws takes tiles of it"
                        ),
                    ));
                }
            };
            let path = level::resolve(folder(&file.path), relative)
                .map_err(|why| fault(file, &at, why))?;
            let Some((image, sidecar)) = found.images.get(path.as_str()).map(|e| (&e.0, &e.1))
            else {
                return Err(fault(
                    file,
                    &at,
                    format!(
                        "the image `{relative}` of the tile set `{named}` is not a PNG the cook found"
                    ),
                ));
            };
            if let Some(by) = found.claims.get(&image.path) {
                return Err(fault(
                    file,
                    &at,
                    format!(
                        "the image `{}` of the tile set `{named}` is the sheet or page of `{by}`, not a tile set",
                        image.found
                    ),
                ));
            }
            let tiles = match found.sprites.get(&image.path).map(|sprite| sprite.layout) {
                Some(Layout::Tiles(w, h)) => (w, h),
                _ => {
                    return Err(fault(
                        file,
                        &at,
                        format!(
                            "the image `{}` of the tile set `{named}` is not cooked as a tile set: give it a sidecar, `{}.sprite.jsonc`, of `{{ \"tiles\": [{size}, {size}] }}`",
                            image.found,
                            stem(&image.found),
                            size = tileset.tile_size
                        ),
                    ));
                }
            };
            let here = folder(&image.path);
            let group = found
                .joins
                .get(here)
                .cloned()
                .unwrap_or_else(|| here.to_string());
            if !pngs.contains_key(&image.path) {
                let png = read(found.source, &image.found)?;
                inputs.add(image, fnv1a64(&png), Role::Tileset);
                pngs.insert(image.path.clone(), png);
            }
            let settings = sidecar
                .iter()
                .map(|sidecar| (sidecar, Role::Sidecar))
                .chain(found.configs.get(here).map(|config| (config, Role::Group)));
            for (file, role) in settings {
                inputs.add(file, reads[&file.path].hash, role);
            }
            images.push(TileImage {
                uid,
                def,
                image,
                atlas: format!("{ATLAS}/{group}.kbj"),
                sprite: stem(&image.path).to_string(),
                tiles,
            });
        }

        // The prefabs the entities spawn, so that the level is cooked again
        // when one goes; the cook says which is missing.
        let spawned: BTreeSet<String> = levels
            .iter()
            .flat_map(|source| source.level.layers.iter().flatten())
            .flat_map(|layer| &layer.entities)
            .map(|entity| level::snake_case(&entity.identifier))
            .collect();
        for name in &spawned {
            if let Some(prefab) = found.prefabs.get(name) {
                let hash = take(found.source, reads, prefab)?.hash;
                inputs.add(prefab, hash, Role::Prefab);
            }
        }

        projects.push(ProjectFile {
            file,
            tilesets: std::mem::take(&mut project.tilesets),
            levels,
            images,
            pngs,
            inputs,
        });
    }
    for level_file in &plan.ldtk_levels {
        if !owners.contains_key(&level_file.path) {
            return Err(fault(
                level_file,
                "",
                "no LDtk project the cook found saves a level here: a level file is cooked with its project",
            ));
        }
    }
    Ok(projects)
}

/// A file's path without its extension: the name of the sprite it makes.
fn stem(path: &str) -> &str {
    path.rsplit_once('.').map_or(path, |(stem, _)| stem)
}

/// `path` made absolute, with the links in the part of it that exists
/// resolved, as `fs::canonicalize` would give it once it all exists.
fn resolve(path: &Path) -> Result<PathBuf, CookError> {
    let absolute =
        std::path::absolute(path).map_err(|error| CookError::io(path, "open", &error))?;
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => break,
        }
    }
    let mut resolved =
        fs::canonicalize(existing).map_err(|error| CookError::io(existing, "open", &error))?;
    resolved.extend(rest.iter().rev());
    Ok(resolved)
}

/// Reads `file` below `source` into `reads`, and gives it back.
fn take<'a>(
    source: &Path,
    reads: &'a mut BTreeMap<String, Read>,
    file: &Source,
) -> Result<&'a Read, CookError> {
    let bytes = read(source, &file.found)?;
    let hash = fnv1a64(&bytes);
    Ok(reads
        .entry(file.path.clone())
        .or_insert(Read { bytes, hash }))
}

/// The folder a normalized path is in.
fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Checks that no two of the groups' atlas files, the tile sets' pages, the
/// fonts' files (of the sprites `fonts`) and the data files' and the
/// sounds' outputs (`files`), nor the folders they are in, are one, or
/// would be on a system that ignores case.
fn check_names(
    groups: &BTreeMap<String, Group<'_>>,
    sprites: &BTreeMap<String, Sprite>,
    fonts: &[&str],
    files: &[String],
) -> Result<(), CookError> {
    let groups = groups.keys().map(|group| format!("{ATLAS}/{group}.kbj"));
    let tile_sets = sprites
        .iter()
        .filter(|(_, sprite)| matches!(sprite.layout, Layout::Tiles(..)))
        .map(|(path, _)| format!("{ATLAS}/{}.tiles.qoi", stem(path)));
    let fonts = fonts.iter().map(|name| atlas::font_file(name));
    // Each name and each folder it is in, by its folded form, with whether
    // it is a file: a folder may be named twice, but a file only once.
    let mut seen: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for name in groups
        .chain(tile_sets)
        .chain(fonts)
        .chain(files.iter().cloned())
    {
        let folders = name
            .match_indices('/')
            .map(|(end, _)| (name[..end].to_string(), false));
        for (part, file) in folders.chain([(name.clone(), true)]) {
            match seen.get(&scan::fold(&part)) {
                Some((first, first_file)) if *first != part || file || *first_file => {
                    return Err(CookError::OutputCollision {
                        first: first.clone(),
                        second: part,
                    });
                }
                Some(_) => {}
                None => {
                    seen.insert(scan::fold(&part), (part, file));
                }
            }
        }
    }
    Ok(())
}

/// Removes every file below `out/<owned>` that `written` does not list, and
/// the folders left empty.
fn remove_others(out: &Path, owned: &str, written: &BTreeSet<String>) -> Result<(), CookError> {
    let root = out.join(owned);
    if !root.exists() {
        return Ok(());
    }
    let mut folders: Vec<PathBuf> = vec![root.clone()];
    let mut seen: Vec<PathBuf> = Vec::new();
    while let Some(dir) = folders.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| CookError::io(&dir, "read", &error))?;
        for entry in entries {
            let entry = entry.map_err(|error| CookError::io(&dir, "read", &error))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| CookError::io(&path, "read", &error))?;
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path
                .strip_prefix(out)
                .ok()
                .and_then(Path::to_str)
                .map(|name| name.replace('\\', "/"));
            if name.is_none_or(|name| !written.contains(&name)) {
                fs::remove_file(&path).map_err(|error| CookError::io(&path, "remove", &error))?;
            }
        }
        seen.push(dir);
    }
    // The deepest first: a folder is seen after the one that holds it.
    for dir in seen.iter().rev() {
        if fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none()) {
            fs::remove_dir(dir).map_err(|error| CookError::io(dir, "remove", &error))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_the_most_bytes_is_read_and_one_byte_more_refused() {
        let dir = std::env::temp_dir().join(format!("nadir-cook-read-{}", std::process::id()));
        fs::create_dir_all(dir.join("folder")).expect("create the test folder");
        let file = |name: &str, len: usize| {
            let file = dir.join(name);
            fs::write(&file, vec![7; len]).expect("write a file");
            file
        };
        let read_at_most =
            |path: &Path, most| read_regular(path, most).map_err(|error| error.kind());
        assert_eq!(read_at_most(&file("16", 16), 16), Ok(vec![7; 16]));
        assert_eq!(
            read_at_most(&file("17", 17), 16),
            Err(io::ErrorKind::FileTooLarge)
        );
        assert_eq!(read_at_most(&file("empty", 0), 0), Ok(Vec::new()));
        assert_eq!(
            read_at_most(&file("one", 1), 0),
            Err(io::ErrorKind::FileTooLarge)
        );
        assert_eq!(
            read_at_most(&dir.join("folder"), 16),
            Err(io::ErrorKind::InvalidInput)
        );
        assert_eq!(
            read_at_most(&dir.join("missing"), 16),
            Err(io::ErrorKind::NotFound)
        );
        // As the cook names them: a source that is not a file is the
        // source's fault, and one it cannot read the system's.
        assert_eq!(
            read(&dir, "folder"),
            Err(CookError::Config {
                path: "folder".to_string(),
                reason: "it is not a regular file, but a FIFO, a socket or a device, which the \
                         cook does not read"
                    .to_string()
            })
        );
        assert_eq!(
            read(&dir, "missing"),
            Err(CookError::io(
                dir.join("missing"),
                "read",
                &io::Error::from(io::ErrorKind::NotFound)
            ))
        );
        assert_eq!(read(&dir, "16"), Ok(vec![7; 16]));
        // As many as a WAV's samples may take as `f32`.
        assert_eq!(MAX_FILE_BYTES, 512 << 20);
        assert_eq!(
            MAX_FILE_BYTES,
            u64::try_from(sound::source_limits().max_decoded_bytes).expect("a u64")
        );
        fs::remove_dir_all(&dir).expect("remove the test folder");
    }

    #[test]
    fn a_sound_jobs_output_is_an_asset_path_too() {
        // 1,024 bytes, as long as an asset path may be, which no test can
        // write as a file: macOS refuses paths that long whole.
        let path = format!("audio/{}.wav", "a".repeat(1014));
        let file = Source {
            found: path.to_uppercase(),
            path,
        };
        let settings = |encoding| Settings {
            encoding,
            chosen: true,
            rate: 48_000,
            looped: false,
        };
        // As QOA, its output is as long as the WAV's path.
        let qoa = sound_job(&file, &settings(SoundEncoding::Qoa));
        assert_eq!(qoa.map(|job| job.len()), Ok(1020));
        assert_eq!(
            sound_job(&file, &settings(SoundEncoding::Pcm16)),
            Err(CookError::BadPath {
                path: file.found.clone(),
                reason: "its output, with `.kpcm` for `.wav`, would be longer than 1024 bytes",
            })
        );
        let dotted = Source {
            found: "audio/Beep..wav".to_string(),
            path: "audio/beep..wav".to_string(),
        };
        assert_eq!(
            sound_job(&dotted, &settings(SoundEncoding::Qoa)),
            Err(CookError::BadPath {
                path: "audio/Beep..wav".to_string(),
                reason: "its name without `.wav` ends in a dot or a space",
            })
        );
    }

    #[test]
    fn an_atlas_job_writes_its_pages_before_the_files_that_name_them() {
        // As the atlas job gives them: in path order.
        let files: Vec<(String, Vec<u8>)> = [
            "atlas/big.font.kbj",
            "atlas/chars.kbj",
            "atlas/chars/hero.tiles.qoi",
            "atlas/chars_0.qoi",
            "atlas/chars_1.qoi",
            "atlas/small.font.kbj",
        ]
        .into_iter()
        .map(|path| (path.to_string(), Vec::new()))
        .collect();
        let order = |group, files: &[(String, Vec<u8>)]| -> Vec<String> {
            pages_first(group, files)
                .into_iter()
                .map(|(path, _)| path.clone())
                .collect()
        };
        assert_eq!(
            order("chars", &files),
            [
                "atlas/chars/hero.tiles.qoi",
                "atlas/chars_0.qoi",
                "atlas/chars_1.qoi",
                "atlas/chars.kbj",
                "atlas/big.font.kbj",
                "atlas/small.font.kbj",
            ]
        );
        // A group whose name ends as a font's file does: its atlas file
        // still comes before the fonts' files, which name its sprites.
        let files: Vec<(String, Vec<u8>)> = [
            "atlas/fonts/pixel.font.kbj",
            "atlas/ui.font.kbj",
            "atlas/ui.font_0.qoi",
        ]
        .into_iter()
        .map(|path| (path.to_string(), Vec::new()))
        .collect();
        assert_eq!(
            order("ui.font", &files),
            [
                "atlas/ui.font_0.qoi",
                "atlas/ui.font.kbj",
                "atlas/fonts/pixel.font.kbj",
            ]
        );
    }
}
