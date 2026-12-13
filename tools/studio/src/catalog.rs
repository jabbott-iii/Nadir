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

//! A project's assets, by kind, from a run of the cook's report: each
//! job's source files, by the role the job reads them in, and the files the
//! cook did not cook (ADR-0109). The cook decides what each file is; the
//! studio only sorts what it says, so the cook's rules stay in one place.
//!
//! | Kind | The files, by their role |
//! | :- | :- |
//! | Sprites | `image`, an image made into a sprite; `export`, an Aseprite export, whose `sheet` is its PNG |
//! | Tile sets | an `image` that an LDtk project's levels draw (`tileset`) |
//! | Sounds | `sound` |
//! | Music | `music` |
//! | Fonts | `font`, a BMFont font, whose `page`s are its PNGs |
//! | Prefabs | `prefab` |
//! | Data files | `data` |
//! | LDtk projects | `project`, whose `level` files are its own |
//! | Not cooked | the files the run did not cook, each with why |
//!
//! The settings files (`sidecar`, `group`) are listed under none: they are
//! settings for the files beside them. A tile set's image whose sidecar
//! gives it a tile size, but which no level draws, is a sprite here: the
//! report does not say it is a tile set.

use std::collections::BTreeMap;

use nadir_codec::cook_report::{Kind, Role, State};

use crate::report::RunState;

/// A kind of asset, in the order the studio lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AssetKind {
    Sprite,
    TileSet,
    Sound,
    Music,
    Font,
    Prefab,
    Data,
    Project,
    NotCooked,
}

impl AssetKind {
    /// Every kind, in the order the studio lists them.
    pub(crate) const ALL: [Self; 9] = [
        Self::Sprite,
        Self::TileSet,
        Self::Sound,
        Self::Music,
        Self::Font,
        Self::Prefab,
        Self::Data,
        Self::Project,
        Self::NotCooked,
    ];

    /// What the studio calls the kind's assets.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Sprite => "Sprites",
            Self::TileSet => "Tile sets",
            Self::Sound => "Sounds",
            Self::Music => "Music",
            Self::Font => "Fonts",
            Self::Prefab => "Prefabs",
            Self::Data => "Data files",
            Self::Project => "LDtk projects",
            Self::NotCooked => "Not cooked",
        }
    }

    /// The kind of the asset a file of `role` is, if it is one of its own.
    fn of(role: Role) -> Option<Self> {
        match role {
            Role::Image | Role::Export => Some(Self::Sprite),
            Role::Tileset => Some(Self::TileSet),
            Role::Sound => Some(Self::Sound),
            Role::Music => Some(Self::Music),
            Role::Font => Some(Self::Font),
            Role::Prefab => Some(Self::Prefab),
            Role::Data => Some(Self::Data),
            Role::Project => Some(Self::Project),
            Role::Sheet | Role::Page | Role::Sidecar | Role::Group | Role::Level => None,
            // A role of a later report, which this studio does not know.
            _ => None,
        }
    }
}

/// An asset of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asset {
    /// Its file, below the project's `assets` folder, as the cook found it.
    pub(crate) path: String,
    /// The worst state of the jobs that read it: failed, then stale, then
    /// cooked, then up to date. `None` for a file not cooked.
    pub(crate) state: Option<State>,
    /// Why the cook did not cook it, for a file not cooked.
    pub(crate) reason: Option<String>,
    /// The job whose output its preview shows: for a sprite, a tile set or
    /// a font, the atlas job that packs it; for the rest, the job that
    /// reads it as its own. `None` for a file not cooked.
    pub(crate) job: Option<String>,
}

/// How bad a job's state is, to keep the worst of an asset's jobs.
fn badness(state: State) -> u8 {
    match state {
        State::Fresh => 0,
        State::Cooked => 1,
        State::Stale => 2,
        State::Failed => 3,
        // A state of a later report, which this studio does not know.
        _ => 2,
    }
}

/// A project's assets, by kind, each kind's by path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    groups: Vec<(AssetKind, Vec<Asset>)>,
}

impl Catalog {
    /// The assets of `run`.
    pub(crate) fn of(run: &RunState) -> Self {
        let mut found: BTreeMap<&str, (AssetKind, State, &str)> = BTreeMap::new();
        for job in &run.jobs {
            for input in &job.inputs {
                let Some(kind) = AssetKind::of(input.role) else {
                    continue;
                };
                let entry = found.entry(input.path.as_str()).or_insert((
                    kind,
                    job.state,
                    job.name.as_str(),
                ));
                // A file that is an image of one job and a tile set of
                // another is a tile set.
                if kind == AssetKind::TileSet {
                    entry.0 = kind;
                }
                if badness(job.state) > badness(entry.1) {
                    entry.1 = job.state;
                }
                // The atlas job's output holds a tile set's image.
                if job.kind == Kind::Atlas {
                    entry.2 = job.name.as_str();
                }
            }
        }
        let mut groups: Vec<(AssetKind, Vec<Asset>)> = Vec::new();
        for kind in AssetKind::ALL {
            let assets: Vec<Asset> = if kind == AssetKind::NotCooked {
                let mut skipped: Vec<Asset> = run
                    .skipped
                    .iter()
                    .map(|(path, reason)| Asset {
                        path: path.clone(),
                        state: None,
                        reason: Some(reason.clone()),
                        job: None,
                    })
                    .collect();
                skipped.sort_by(|a, b| a.path.cmp(&b.path));
                skipped
            } else {
                found
                    .iter()
                    .filter(|(_, (of, _, _))| *of == kind)
                    .map(|(path, &(_, state, job))| Asset {
                        path: (*path).to_string(),
                        state: Some(state),
                        reason: None,
                        job: Some(job.to_string()),
                    })
                    .collect()
            };
            if !assets.is_empty() {
                groups.push((kind, assets));
            }
        }
        Self { groups }
    }

    /// The kinds that have assets, in the order of [`AssetKind::ALL`], each
    /// with its assets in byte order of their paths.
    pub(crate) fn groups(&self) -> &[(AssetKind, Vec<Asset>)] {
        &self.groups
    }

    /// Whether it lists nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The asset of `kind` at `path`, if it is listed.
    pub(crate) fn find(&self, kind: AssetKind, path: &str) -> Option<&Asset> {
        self.groups
            .iter()
            .find(|(of, _)| *of == kind)
            .and_then(|(_, assets)| assets.iter().find(|asset| asset.path == path))
    }

    /// The assets of `kind`.
    #[cfg(test)]
    pub(crate) fn of_kind(&self, kind: AssetKind) -> Vec<&str> {
        self.groups
            .iter()
            .filter(|(of, _)| *of == kind)
            .flat_map(|(_, assets)| assets.iter().map(|asset| asset.path.as_str()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use nadir_codec::cook_report::{Input, Job, Run};

    use super::*;

    fn job(name: &str, kind: Kind, state: State, inputs: &[(&str, Role)]) -> Job {
        Job {
            name: name.to_string(),
            kind,
            state,
            inputs: inputs
                .iter()
                .map(|&(path, role)| Input {
                    path: path.to_string(),
                    role,
                })
                .collect(),
        }
    }

    /// A run of the sandbox's kinds of jobs.
    fn run() -> RunState {
        RunState {
            run: Run::Cook,
            jobs: vec![
                job(
                    "atlas/sprites",
                    Kind::Atlas,
                    State::Fresh,
                    &[
                        ("sprites/gem.json", Role::Export),
                        ("sprites/gem.png", Role::Sheet),
                        ("sprites/rock.png", Role::Image),
                        ("sprites/tiles.png", Role::Image),
                        ("sprites/tiles.sprite.jsonc", Role::Sidecar),
                        ("sprites/atlas.jsonc", Role::Group),
                    ],
                ),
                job(
                    "atlas/fonts",
                    Kind::Atlas,
                    State::Cooked,
                    &[
                        ("fonts/menu.fnt", Role::Font),
                        ("fonts/menu_0.png", Role::Page),
                        ("fonts/white.png", Role::Image),
                    ],
                ),
                job(
                    "audio/sfx/gem",
                    Kind::Sound,
                    State::Fresh,
                    &[("audio/sfx/gem.wav", Role::Sound)],
                ),
                job(
                    "audio/music/field",
                    Kind::Sound,
                    State::Fresh,
                    &[("audio/music/field.wav", Role::Music)],
                ),
                job(
                    "data/prefabs/gem",
                    Kind::Data,
                    State::Failed,
                    &[("data/prefabs/gem.jsonc", Role::Prefab)],
                ),
                job(
                    "data/input/prompts",
                    Kind::Data,
                    State::Stale,
                    &[("data/input/prompts.jsonc", Role::Data)],
                ),
                job(
                    "ldtk/levels/field",
                    Kind::Levels,
                    State::Stale,
                    &[
                        ("levels/field.ldtk", Role::Project),
                        ("levels/field/level_0.ldtkl", Role::Level),
                        ("sprites/tiles.png", Role::Tileset),
                    ],
                ),
            ],
            skipped: vec![
                ("readme.txt".to_string(), "no pipeline cooks it".to_string()),
                ("notes.md".to_string(), "no pipeline cooks it".to_string()),
            ],
            warnings: Vec::new(),
            failure: None,
            left_out: 0,
            ok: false,
        }
    }

    #[test]
    fn every_asset_is_listed_by_its_kind() {
        let catalog = Catalog::of(&run());
        let kinds: Vec<AssetKind> = catalog.groups().iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, AssetKind::ALL);
        assert_eq!(
            catalog.of_kind(AssetKind::Sprite),
            ["fonts/white.png", "sprites/gem.json", "sprites/rock.png"]
        );
        assert_eq!(catalog.of_kind(AssetKind::TileSet), ["sprites/tiles.png"]);
        assert_eq!(catalog.of_kind(AssetKind::Sound), ["audio/sfx/gem.wav"]);
        assert_eq!(catalog.of_kind(AssetKind::Music), ["audio/music/field.wav"]);
        assert_eq!(catalog.of_kind(AssetKind::Font), ["fonts/menu.fnt"]);
        assert_eq!(
            catalog.of_kind(AssetKind::Prefab),
            ["data/prefabs/gem.jsonc"]
        );
        assert_eq!(
            catalog.of_kind(AssetKind::Data),
            ["data/input/prompts.jsonc"]
        );
        assert_eq!(catalog.of_kind(AssetKind::Project), ["levels/field.ldtk"]);
        // In byte order of their paths.
        assert_eq!(
            catalog.of_kind(AssetKind::NotCooked),
            ["notes.md", "readme.txt"]
        );
    }

    #[test]
    fn an_asset_has_the_worst_state_of_its_jobs_and_a_skipped_file_its_reason() {
        let catalog = Catalog::of(&run());
        let find = |path: &str| {
            catalog
                .groups()
                .iter()
                .flat_map(|(_, assets)| assets)
                .find(|asset| asset.path == path)
                .cloned()
                .expect("listed")
        };
        // Up to date in the atlas, stale in the levels' job.
        assert_eq!(find("sprites/tiles.png").state, Some(State::Stale));
        assert_eq!(find("sprites/rock.png").state, Some(State::Fresh));
        assert_eq!(find("fonts/menu.fnt").state, Some(State::Cooked));
        assert_eq!(find("data/prefabs/gem.jsonc").state, Some(State::Failed));
        assert_eq!(
            find("notes.md"),
            Asset {
                path: "notes.md".to_string(),
                state: None,
                reason: Some("no pipeline cooks it".to_string()),
                job: None,
            }
        );
    }

    #[test]
    fn an_asset_keeps_the_job_its_preview_reads() {
        let catalog = Catalog::of(&run());
        let job = |kind, path| {
            catalog
                .find(kind, path)
                .and_then(|asset| asset.job.as_deref())
        };
        assert_eq!(
            job(AssetKind::Sprite, "sprites/gem.json"),
            Some("atlas/sprites")
        );
        assert_eq!(
            job(AssetKind::Sprite, "fonts/white.png"),
            Some("atlas/fonts")
        );
        assert_eq!(job(AssetKind::Font, "fonts/menu.fnt"), Some("atlas/fonts"));
        assert_eq!(
            job(AssetKind::Sound, "audio/sfx/gem.wav"),
            Some("audio/sfx/gem")
        );
        assert_eq!(
            job(AssetKind::Music, "audio/music/field.wav"),
            Some("audio/music/field")
        );
        assert_eq!(
            job(AssetKind::Prefab, "data/prefabs/gem.jsonc"),
            Some("data/prefabs/gem")
        );
        assert_eq!(
            job(AssetKind::Data, "data/input/prompts.jsonc"),
            Some("data/input/prompts")
        );
        assert_eq!(
            job(AssetKind::Project, "levels/field.ldtk"),
            Some("ldtk/levels/field")
        );
        // A tile set's image is the atlas job's, whichever job came first.
        assert_eq!(
            job(AssetKind::TileSet, "sprites/tiles.png"),
            Some("atlas/sprites")
        );
        let mut levels_first = run();
        levels_first.jobs.reverse();
        let catalog = Catalog::of(&levels_first);
        assert_eq!(
            catalog
                .find(AssetKind::TileSet, "sprites/tiles.png")
                .and_then(|asset| asset.job.as_deref()),
            Some("atlas/sprites")
        );
        assert_eq!(catalog.find(AssetKind::Sprite, "sprites/tiles.png"), None);
        assert_eq!(
            catalog
                .find(AssetKind::NotCooked, "notes.md")
                .map(|a| &a.job),
            Some(&None)
        );
    }

    #[test]
    fn a_run_of_nothing_lists_nothing() {
        let mut empty = run();
        empty.jobs.clear();
        empty.skipped.clear();
        let catalog = Catalog::of(&empty);
        assert!(catalog.is_empty());
        assert_eq!(catalog, Catalog::default());
    }

    #[test]
    fn the_worst_state_wins_whatever_the_order_of_the_jobs() {
        for states in [
            [State::Failed, State::Fresh],
            [State::Fresh, State::Failed],
            [State::Cooked, State::Stale],
            [State::Stale, State::Cooked],
        ] {
            let mut run = run();
            run.jobs = states
                .iter()
                .map(|&state| job("j", Kind::Atlas, state, &[("a.png", Role::Image)]))
                .collect();
            let worst = states
                .into_iter()
                .max_by_key(|&state| badness(state))
                .expect("two states");
            let catalog = Catalog::of(&run);
            assert_eq!(catalog.groups()[0].1[0].state, Some(worst), "{states:?}");
        }
    }
}
