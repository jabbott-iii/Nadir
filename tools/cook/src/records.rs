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

//! What `nadir-cook --report` writes for each run (ADR-0109): its records,
//! as lines of nadir-codec's [`cook_report`], which the studio reads.
//!
//! A run that fails is followed by a check, whose jobs its records give:
//! the cook stops at its first error, and the check says which of the
//! other jobs are up to date without cooking them. The job that reads the
//! failure's file is marked failed.

use std::path::{Component, Path};

use nadir_codec::cook_report::{self, Job, Kind, Record, Run, State};
use nadir_cook::{CookError, JobReport, JobState, Report};

/// A run's failure: the file it is about, if it names one below the
/// source folder, and what went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    /// The file, below the source folder, as the error names it: as
    /// found, or lowercased.
    pub(crate) path: Option<String>,
    /// The error's text.
    pub(crate) message: String,
}

impl Failure {
    /// The failure of a run that gave `error`. `source` is the source
    /// folder as the cook resolved it, if it could be, which a path in an
    /// [`CookError::Io`] starts with.
    pub(crate) fn new(error: &CookError, source: Option<&Path>) -> Self {
        let path = match error {
            CookError::Io { path, .. } => source.and_then(|source| below(path, source)),
            error => error.file().map(str::to_string),
        };
        Self {
            path,
            message: error.to_string(),
        }
    }
}

/// `path` below `source`, its parts joined by `/`, if each is a name in
/// UTF-8.
fn below(path: &Path, source: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.strip_prefix(source).ok()?.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// The report's first line.
pub(crate) fn header(cook: &str) -> Record {
    Record::Report {
        version: cook_report::VERSION,
        cook: cook.to_string(),
    }
}

/// The records of a run: its start; its failure, if it failed; each job
/// of `report`, the run's or, after a failure, a check's; the files not
/// cooked; the warnings; and its end.
///
/// The stale job of the failure's file, or else the first stale job that
/// reads it, is marked failed, and the failure then names the file as
/// found. Paths are compared without regard to ASCII case, as an error may
/// name a file by its lowercased path. A table's file is read by the jobs
/// of the tables that refer to it too, which may come before its own
/// ([`is_job_of`]). A path the report cannot
/// hold ([`cook_report::is_path`]) is left out of a failure, and a file
/// not cooked, or a job, that has one becomes a warning.
pub(crate) fn run(run: Run, report: Option<&Report>, failure: Option<Failure>) -> Vec<Record> {
    let mut records = vec![Record::Start { run }];
    let mut jobs: Vec<Job> =
        report.map_or_else(Vec::new, |report| report.jobs.iter().map(job).collect());
    let ok = failure.is_none();
    if let Some(Failure { path, message }) = failure {
        let failed = path.as_deref().and_then(|file| {
            let readers = || {
                jobs.iter()
                    .enumerate()
                    .filter(|(_, job)| job.state == State::Stale)
                    .filter_map(|(at, job)| {
                        job.inputs
                            .iter()
                            .find(|input| input.path.eq_ignore_ascii_case(file))
                            .map(|input| (at, input.path.clone()))
                    })
            };
            readers()
                .find(|&(at, _)| is_job_of(&jobs[at], file))
                .or_else(|| readers().next())
        });
        let path = match failed {
            Some((at, found)) => {
                if let Some(job) = jobs.get_mut(at) {
                    job.state = State::Failed;
                }
                Some(found)
            }
            None => path,
        };
        records.push(Record::Failed {
            path: path.filter(|path| cook_report::is_path(path)),
            message,
        });
    }
    for job in jobs {
        let fits = cook_report::is_path(&job.name)
            && job
                .inputs
                .iter()
                .all(|input| cook_report::is_path(&input.path));
        records.push(if fits {
            Record::Job(job)
        } else {
            Record::Warning {
                message: format!(
                    "the job `{}` is left out of the report: its name, or a file it reads, is not a path the report takes",
                    job.name
                ),
            }
        });
    }
    if let Some(report) = report {
        for (path, reason) in &report.skipped {
            records.push(if cook_report::is_path(path) {
                Record::Skipped {
                    path: path.clone(),
                    reason: reason.clone(),
                }
            } else {
                Record::Warning {
                    message: format!("`{path}` is not cooked: {reason}"),
                }
            });
        }
        for warning in &report.warnings {
            records.push(Record::Warning {
                message: warning.clone(),
            });
        }
    }
    records.push(Record::End { ok });
    records
}

/// Whether `job` is the data job named for `file`: a data file, a table or
/// a table's schema, each `<job>` and its extension.
fn is_job_of(job: &Job, file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    let stem = [".schema.jsonc", ".jsonc", ".csv"]
        .iter()
        .find_map(|extension| file.strip_suffix(extension));
    job.kind == Kind::Data && stem == Some(job.name.as_str())
}

/// A job as the report gives it.
fn job(job: &JobReport) -> Job {
    Job {
        name: job.name.clone(),
        kind: job.kind,
        state: match job.state {
            JobState::Fresh => State::Fresh,
            JobState::Cooked => State::Cooked,
            JobState::Stale => State::Stale,
        },
        inputs: job.inputs.clone(),
    }
}

/// `record` as a line of the report. [`run`] checks each record's paths as
/// it makes it, so every record writes; were one not to, from a bug here,
/// the line says so as a warning, rather than stop the cook.
pub(crate) fn line(record: &Record) -> String {
    cook_report::write(record).unwrap_or_else(|error| {
        let warning = Record::Warning {
            message: format!("a record is left out of the report: {error}"),
        };
        cook_report::write(&warning).expect("a warning has no version or path to refuse")
    })
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;
    use std::path::PathBuf;

    use nadir_codec::cook_report::{Input, Role};
    use nadir_codec::{CodecError, json};

    use super::*;

    /// A job of the cook's, reading `inputs`.
    fn report_job(name: &str, kind: Kind, state: JobState, inputs: &[(&str, Role)]) -> JobReport {
        JobReport {
            name: name.to_string(),
            kind,
            state,
            files: 0,
            counts: None,
            inputs: inputs
                .iter()
                .map(|&(path, role)| Input {
                    path: path.to_string(),
                    role,
                })
                .collect(),
        }
    }

    /// The job as the report gives it, in `state`.
    fn record(job: &JobReport, state: State) -> Record {
        Record::Job(Job {
            name: job.name.clone(),
            kind: job.kind,
            state,
            inputs: job.inputs.clone(),
        })
    }

    #[test]
    fn a_run_gives_its_start_jobs_skipped_files_warnings_and_end() {
        let sprites = report_job(
            "atlas/sprites",
            Kind::Atlas,
            JobState::Cooked,
            &[("sprites/Gem.png", Role::Image)],
        );
        let items = report_job(
            "data/items",
            Kind::Data,
            JobState::Fresh,
            &[("data/items.jsonc", Role::Data)],
        );
        let stale = report_job("data/old", Kind::Data, JobState::Stale, &[]);
        let report = Report {
            jobs: vec![sprites.clone(), items.clone(), stale.clone()],
            skipped: vec![(
                "Read Me.txt".to_string(),
                "no pipeline cooks it".to_string(),
            )],
            warnings: vec!["`sprites/Gem.png` has gAMA chunks".to_string()],
        };
        assert_eq!(
            run(Run::Check, Some(&report), None),
            [
                Record::Start { run: Run::Check },
                record(&sprites, State::Cooked),
                record(&items, State::Fresh),
                record(&stale, State::Stale),
                Record::Skipped {
                    path: "Read Me.txt".to_string(),
                    reason: "no pipeline cooks it".to_string(),
                },
                Record::Warning {
                    message: "`sprites/Gem.png` has gAMA chunks".to_string(),
                },
                Record::End { ok: true },
            ]
        );
        assert_eq!(
            run(Run::Cook, Some(&Report::default()), None),
            [Record::Start { run: Run::Cook }, Record::End { ok: true }]
        );
    }

    #[test]
    fn a_failed_cook_marks_the_first_stale_job_that_reads_its_file() {
        // The prefab is read by its data job and by the level's: the cook
        // met it first in the data job, as the report's order is the
        // cook's. A fresh job that reads it is not the one that failed.
        let gem = ("data/prefabs/Gem.jsonc", Role::Prefab);
        let fresh = report_job("atlas/gems", Kind::Atlas, JobState::Fresh, &[gem]);
        let data = report_job("data/prefabs/gem", Kind::Data, JobState::Stale, &[gem]);
        let level = report_job(
            "ldtk/levels/field",
            Kind::Levels,
            JobState::Stale,
            &[gem, ("levels/field.ldtk", Role::Project)],
        );
        let checked = Report {
            jobs: vec![fresh.clone(), data.clone(), level.clone()],
            ..Report::default()
        };
        let failure = Failure {
            // As a decoder's error names it: lowercased.
            path: Some("data/prefabs/gem.jsonc".to_string()),
            message: "`data/prefabs/gem.jsonc`: not JSON".to_string(),
        };
        assert_eq!(
            run(Run::Cook, Some(&checked), Some(failure)),
            [
                Record::Start { run: Run::Cook },
                Record::Failed {
                    // As found.
                    path: Some("data/prefabs/Gem.jsonc".to_string()),
                    message: "`data/prefabs/gem.jsonc`: not JSON".to_string(),
                },
                record(&fresh, State::Fresh),
                record(&data, State::Failed),
                record(&level, State::Stale),
                Record::End { ok: false },
            ]
        );
    }

    #[test]
    fn a_failed_table_marks_its_own_job_and_not_one_that_refers_to_it() {
        // `hulls` refers to `weapons`, so its job reads both tables' files.
        let hulls = report_job(
            "data/hulls",
            Kind::Data,
            JobState::Stale,
            &[
                ("data/Weapons.csv", Role::Sidecar),
                ("data/Weapons.schema.jsonc", Role::Sidecar),
                ("data/hulls.csv", Role::Data),
                ("data/hulls.schema.jsonc", Role::Sidecar),
            ],
        );
        let weapons = |state| {
            report_job(
                "data/weapons",
                Kind::Data,
                state,
                &[
                    ("data/Weapons.csv", Role::Data),
                    ("data/Weapons.schema.jsonc", Role::Sidecar),
                ],
            )
        };
        // Each job's state after `file` failed, and the file as named.
        let marked = |file: &str, weapons_state| {
            let checked = Report {
                jobs: vec![hulls.clone(), weapons(weapons_state)],
                ..Report::default()
            };
            let failure = Failure {
                path: Some(file.to_string()),
                message: "wrong".to_string(),
            };
            let mut named = None;
            let mut states = Vec::new();
            for record in run(Run::Cook, Some(&checked), Some(failure)) {
                match record {
                    Record::Failed { path, .. } => named = path,
                    Record::Job(job) => states.push(job.state),
                    _ => {}
                }
            }
            (named.expect("the file"), states)
        };
        for (file, found) in [
            ("data/weapons.csv", "data/Weapons.csv"),
            ("data/Weapons.schema.jsonc", "data/Weapons.schema.jsonc"),
        ] {
            assert_eq!(
                marked(file, JobState::Stale),
                (found.to_string(), vec![State::Stale, State::Failed])
            );
            // Its own job is up to date: the one that reads it failed.
            assert_eq!(
                marked(file, JobState::Fresh),
                (found.to_string(), vec![State::Failed, State::Fresh])
            );
        }
        for file in ["data/hulls.csv", "data/hulls.schema.jsonc"] {
            assert_eq!(
                marked(file, JobState::Stale),
                (file.to_string(), vec![State::Failed, State::Stale])
            );
        }
    }

    #[test]
    fn a_failure_no_job_reads_keeps_its_path_and_marks_none() {
        let data = report_job(
            "data/items",
            Kind::Data,
            JobState::Stale,
            &[("data/items.jsonc", Role::Data)],
        );
        let checked = Report {
            jobs: vec![data.clone()],
            ..Report::default()
        };
        let failure = |path: Option<&str>| Failure {
            path: path.map(str::to_string),
            message: "could not read `sprites`".to_string(),
        };
        let failed = |path: Option<&str>| Record::Failed {
            path: path.map(str::to_string),
            message: "could not read `sprites`".to_string(),
        };
        assert_eq!(
            run(Run::Cook, Some(&checked), Some(failure(Some("sprites")))),
            [
                Record::Start { run: Run::Cook },
                failed(Some("sprites")),
                record(&data, State::Stale),
                Record::End { ok: false },
            ]
        );
        // With no check after it, or no file named, only the failure.
        assert_eq!(
            run(Run::Cook, None, Some(failure(Some("sprites")))),
            [
                Record::Start { run: Run::Cook },
                failed(Some("sprites")),
                Record::End { ok: false },
            ]
        );
        assert_eq!(
            run(Run::Check, None, Some(failure(None))),
            [
                Record::Start { run: Run::Check },
                failed(None),
                Record::End { ok: false },
            ]
        );
    }

    #[test]
    fn paths_the_report_cannot_hold_become_warnings_or_are_left_out() {
        // A file named `x..jsonc` is an asset path, and its job's name,
        // `data/x.`, is not one the report takes.
        let odd = report_job(
            "data/x.",
            Kind::Data,
            JobState::Stale,
            &[("data/x..jsonc", Role::Data)],
        );
        let reads_odd = report_job(
            "data/y",
            Kind::Data,
            JobState::Fresh,
            &[("data\\y.jsonc", Role::Data)],
        );
        let report = Report {
            jobs: vec![odd, reads_odd],
            skipped: vec![(
                "notes/a:b.txt".to_string(),
                "no pipeline cooks it".to_string(),
            )],
            warnings: Vec::new(),
        };
        let left_out = |name: &str| Record::Warning {
            message: format!(
                "the job `{name}` is left out of the report: its name, or a file it reads, is not a path the report takes"
            ),
        };
        let for_path = |path: &str| Failure {
            path: Some(path.to_string()),
            message: "wrong".to_string(),
        };
        // An `Io` error about the source folder itself is below it at "".
        for path in ["", "C:/assets", "a/../b"] {
            assert_eq!(
                run(Run::Cook, Some(&report), Some(for_path(path))),
                [
                    Record::Start { run: Run::Cook },
                    Record::Failed {
                        path: None,
                        message: "wrong".to_string(),
                    },
                    left_out("data/x."),
                    left_out("data/y"),
                    Record::Warning {
                        message: "`notes/a:b.txt` is not cooked: no pipeline cooks it".to_string(),
                    },
                    Record::End { ok: false },
                ],
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_failure_names_its_file_below_the_source_folder() {
        let source = Path::new("/home/maker/game/assets");
        let io = |path: &str| CookError::Io {
            path: PathBuf::from(path),
            action: "read",
            kind: ErrorKind::PermissionDenied,
        };
        let path = |error: &CookError, source| Failure::new(error, source).path;
        let error = io("/home/maker/game/assets/sprites/Gem.png");
        assert_eq!(
            Failure::new(&error, Some(source)),
            Failure {
                path: Some("sprites/Gem.png".to_string()),
                message: error.to_string(),
            }
        );
        assert_eq!(
            path(&io("/home/maker/game/assets"), Some(source)),
            Some(String::new())
        );
        // Outside the source folder, such as the output, or with no source
        // folder known.
        assert_eq!(
            path(&io("/home/maker/game/target/cooked/x.kbj"), Some(source)),
            None
        );
        assert_eq!(path(&error, None), None);
        // Others name their file as the error does.
        let decode = CookError::Decode {
            path: "data/items.jsonc".to_string(),
            error: json::parse("{", nadir_codec::Limits::default()).expect_err("not JSON"),
        };
        assert_eq!(path(&decode, None), Some("data/items.jsonc".to_string()));
        let collision = CookError::CaseCollision {
            first: "Sprites".to_string(),
            second: "sprites".to_string(),
        };
        assert_eq!(path(&collision, Some(source)), Some("Sprites".to_string()));
        let overlap = CookError::Overlap {
            source: source.to_path_buf(),
            out: source.join("cooked"),
        };
        assert_eq!(
            Failure::new(&overlap, Some(source)),
            Failure {
                path: None,
                message: overlap.to_string(),
            }
        );
    }

    #[test]
    fn each_record_is_a_line_and_one_the_report_refuses_a_warning() {
        assert_eq!(
            line(&header("nadir-cook 0.5.0")),
            "{\"type\":\"report\",\"version\":1,\"cook\":\"nadir-cook 0.5.0\"}\n"
        );
        let refused = Record::Skipped {
            path: "a:b".to_string(),
            reason: "none".to_string(),
        };
        let error = cook_report::write(&refused).expect_err("not a path");
        assert!(matches!(error, CodecError::CookReport { .. }), "{error:?}");
        let warning = line(&refused);
        assert_eq!(
            cook_report::read(&warning, nadir_codec::Limits::default()),
            Ok(Record::Warning {
                message: format!("a record is left out of the report: {error}"),
            })
        );
    }
}
