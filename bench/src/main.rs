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

//! Micro-benchmark harness and benchmarks for the Nadir engine.
//!
//! Run it as `cargo xtask bench [FILTER]`, which builds it in release
//! mode. Each benchmark is warmed up and then sampled; the median and the
//! 95th percentile of the time per iteration are printed and written to
//! `target/bench/latest.json`. If `bench/baseline.json` exists, each median
//! is compared with it, and a slowdown of more than 10% is flagged. To
//! record a baseline, copy `latest.json` there after a run of every
//! benchmark: a filtered run writes only what it ran. A benchmark can also
//! have a limit, and a median over it fails the run (ADR-0133).
//!
//! Each benchmark runs in one of two builds. The `diagnostics_*`
//! benchmarks need the crate's `diagnostics` feature, whose counting
//! allocator would slow the others, so those run without it. `cargo xtask
//! bench` runs the build without the feature, which writes the report,
//! then the build with it, given `--append`, which adds its results to the
//! report instead of writing a new one. Either build checks the filter
//! against every benchmark's name, and says how many of those it chose
//! run in the other.
//!
//! The method is specified in `docs/04-quality.md`. The package's other
//! binary, `soak`, is the audio soak (`cargo xtask soak --audio`).

mod benches;
mod error;
mod harness;
mod report;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nadir_core::cli::Args;

use crate::benches::Benchmark;
use crate::error::BenchError;
use crate::harness::{Bencher, Config};
use crate::report::{Baseline, Change, Entry};

/// The exit code for a command line that was not understood.
const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    let result = run(
        Args::from_env(),
        benches::ALL,
        Config::default(),
        &Files::in_workspace(),
        &mut io::stdout(),
    );
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    // If standard error is closed too, there is nobody left to tell.
    let _ = writeln!(io::stderr(), "nadir-bench: {error}");
    match error {
        BenchError::Usage(_) => ExitCode::from(EXIT_USAGE),
        _ => ExitCode::FAILURE,
    }
}

/// The files the harness reads and writes.
struct Files {
    /// The directory that messages show the other paths relative to.
    root: PathBuf,
    /// Where the results of this run go.
    latest: PathBuf,
    /// The results to compare with. It does not have to exist.
    baseline: PathBuf,
}

impl Files {
    /// `target/bench/latest.json` and `bench/baseline.json` in the
    /// workspace this crate was built in.
    fn in_workspace() -> Self {
        let bench = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = bench.parent().unwrap_or(bench);
        Self {
            root: root.to_path_buf(),
            latest: root.join("target").join("bench").join("latest.json"),
            baseline: bench.join("baseline.json"),
        }
    }

    /// `path` as messages show it: relative to the root, if it is inside.
    fn shown<'a>(&self, path: &'a Path) -> std::path::Display<'a> {
        path.strip_prefix(&self.root).unwrap_or(path).display()
    }
}

/// The build of the harness that is not this one, as messages name it.
const OTHER_BUILD: &str = if cfg!(feature = "diagnostics") {
    "without the `diagnostics` feature"
} else {
    "with the `diagnostics` feature"
};

/// Runs this build's benchmarks whose name contains the filter in `args`
/// (all of them without one), prints a line for each, and writes the
/// report, or, given `--append`, adds their results to the report there. Then
/// fails if a median was over its benchmark's limit.
fn run(
    mut args: Args,
    benchmarks: &[Benchmark],
    config: Config,
    files: &Files,
    out: &mut dyn Write,
) -> Result<(), BenchError> {
    let output = BenchError::Output;
    let append = args.flag("--append");
    let chosen = choose(args, benchmarks)?;
    let elsewhere = chosen
        .iter()
        .filter(|benchmark| benchmark.run.is_none())
        .count();
    let baseline = read_baseline(&files.baseline)?;
    // Read before the benchmarks run, so that a broken one costs no wait.
    let earlier = if append {
        read_report(&files.latest)?.unwrap_or_default()
    } else {
        Vec::new()
    };
    if baseline.is_none() {
        let path = files.shown(&files.baseline);
        writeln!(out, "no baseline: `{path}` does not exist").map_err(output)?;
    }
    let baseline = baseline.unwrap_or_default();

    let here: Vec<_> = chosen
        .iter()
        .filter_map(|benchmark| Some((benchmark.name, benchmark.run?, benchmark.limit)))
        .collect();
    let name_width = here.iter().map(|(name, ..)| name.len()).max().unwrap_or(0);
    let mut entries = Vec::with_capacity(here.len());
    let mut slower = 0;
    let mut over = Vec::new();
    for (name, run, limit) in here {
        let mut bencher = Bencher::new(config);
        run(&mut bencher);
        let Some(measurement) = bencher.finish() else {
            return Err(BenchError::Untimed(name.to_string()));
        };
        let entry = Entry::new(name, &measurement);
        let change = baseline.compare(&entry.name, entry.median_ns);
        slower += usize::from(matches!(change, Change::Slower(_)));
        if let Some(limit) = limit.map(|limit| limit.as_secs_f64() * 1e9)
            && entry.median_ns > limit
        {
            over.push(format!(
                "`{name}` took {:.3} ms at the median, over its limit of {:.3} ms",
                entry.median_ns / 1e6,
                limit / 1e6
            ));
        }
        writeln!(out, "{}", report::line(&entry, change, name_width)).map_err(output)?;
        // A slow benchmark's line should not wait for the next one.
        out.flush().map_err(output)?;
        entries.push(entry);
    }

    let ran = entries.len();
    let report = if append {
        report::merge(earlier, entries)
    } else {
        entries
    };
    write_report(&files.latest, &report::to_json(&report))?;
    let verb = if append { "added to" } else { "wrote" };
    writeln!(out, "{verb} `{}`", files.shown(&files.latest)).map_err(output)?;
    if slower > 0 {
        writeln!(
            out,
            "{slower} of {ran} more than 10% slower than the baseline"
        )
        .map_err(output)?;
    }
    if elsewhere > 0 {
        writeln!(
            out,
            "{elsewhere} of the {} chosen run in the build {OTHER_BUILD}, not this one",
            elsewhere + ran
        )
        .map_err(output)?;
    }
    if over.is_empty() {
        Ok(())
    } else {
        Err(BenchError::OverLimit(over))
    }
}

/// Picks the benchmarks to run, in this build or the other: those whose
/// name contains the one optional argument.
fn choose(args: Args, benchmarks: &[Benchmark]) -> Result<Vec<&Benchmark>, BenchError> {
    let arguments = args
        .finish()
        .map_err(|error| BenchError::Usage(error.to_string()))?;
    let filter = match arguments.as_slice() {
        [] => "",
        [filter] => filter.as_str(),
        [_, extra, ..] => {
            return Err(BenchError::Usage(format!(
                "expected at most one filter, but also got `{extra}`"
            )));
        }
    };
    let chosen: Vec<&Benchmark> = benchmarks
        .iter()
        .filter(|benchmark| benchmark.name.contains(filter))
        .collect();
    if chosen.is_empty() {
        let names: Vec<&str> = benchmarks.iter().map(|benchmark| benchmark.name).collect();
        return Err(BenchError::Usage(format!(
            "no benchmark name contains `{filter}`; the benchmarks are: {}",
            names.join(", ")
        )));
    }
    Ok(chosen)
}

/// Reads the baseline. `None` if there is no such file.
fn read_baseline(path: &Path) -> Result<Option<Baseline>, BenchError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(BenchError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    match Baseline::parse(&text) {
        Ok(baseline) => Ok(Some(baseline)),
        Err(detail) => Err(BenchError::Report {
            path: path.to_path_buf(),
            detail,
        }),
    }
}

/// Reads the report that a run adds to. `None` if there is no such file.
fn read_report(path: &Path) -> Result<Option<Vec<Entry>>, BenchError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(BenchError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    report::read(&text)
        .map(Some)
        .map_err(|detail| BenchError::Report {
            path: path.to_path_buf(),
            detail,
        })
}

/// Writes the report, creating its directory if need be.
fn write_report(path: &Path, text: &str) -> Result<(), BenchError> {
    let written = match path.parent() {
        Some(directory) => fs::create_dir_all(directory),
        None => Ok(()),
    }
    .and_then(|()| fs::write(path, text));
    written.map_err(|source| BenchError::Write {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn add(bencher: &mut Bencher) {
        bencher.iter(|| std::hint::black_box(2_u64) + 2);
    }

    fn sleep(bencher: &mut Bencher) {
        bencher.iter(|| std::thread::sleep(Duration::from_millis(2)));
    }

    fn forgetful(_: &mut Bencher) {}

    const FAKES: &[Benchmark] = &[
        Benchmark {
            name: "add",
            run: Some(add),
            limit: None,
        },
        Benchmark {
            name: "sleep_2ms",
            run: Some(sleep),
            limit: None,
        },
        Benchmark {
            name: "add_again",
            run: Some(add),
            limit: None,
        },
    ];

    /// A benchmark of this build, and one of the other.
    const SPLIT: &[Benchmark] = &[
        Benchmark {
            name: "add",
            run: Some(add),
            limit: None,
        },
        Benchmark {
            name: "elsewhere",
            run: None,
            limit: None,
        },
    ];

    /// Fresh file locations for one test, under `target/tmp`.
    fn files(test: &str) -> Files {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/tmp")
            .join(format!("nadir-bench-{test}"));
        // It may be left over from an earlier run.
        let _ = fs::remove_dir_all(&directory);
        Files {
            latest: directory.join("out").join("latest.json"),
            baseline: directory.join("baseline.json"),
            root: directory,
        }
    }

    fn run_fakes(args: &[&str], files: &Files) -> Result<String, BenchError> {
        run_these(FAKES, args, files)
    }

    fn run_these(
        benchmarks: &[Benchmark],
        args: &[&str],
        files: &Files,
    ) -> Result<String, BenchError> {
        let mut out = Vec::new();
        run(
            Args::new(args.iter().copied()),
            benchmarks,
            Config::fast(),
            files,
            &mut out,
        )?;
        Ok(String::from_utf8(out).unwrap())
    }

    /// The names in the report at `path`, in order.
    fn reported(path: &Path) -> Vec<String> {
        report::read(&fs::read_to_string(path).unwrap())
            .unwrap()
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    }

    fn usage_error(args: &[&str]) -> String {
        match choose(Args::new(args.iter().copied()), FAKES) {
            Err(BenchError::Usage(message)) => message,
            Err(other) => panic!("expected a usage error, got {other:?}"),
            Ok(_) => panic!("expected a usage error for {args:?}"),
        }
    }

    fn chosen(args: &[&str]) -> Vec<&'static str> {
        choose(Args::new(args.iter().copied()), FAKES)
            .unwrap()
            .iter()
            .map(|benchmark| benchmark.name)
            .collect()
    }

    #[test]
    fn the_filter_picks_benchmarks_by_part_of_their_name() {
        assert_eq!(chosen(&[]), ["add", "sleep_2ms", "add_again"]);
        assert_eq!(chosen(&["add"]), ["add", "add_again"]);
        assert_eq!(chosen(&["sleep"]), ["sleep_2ms"]);
        assert_eq!(chosen(&["_"]), ["sleep_2ms", "add_again"]);
        assert_eq!(chosen(&["add_again"]), ["add_again"]);
    }

    #[test]
    fn a_filter_that_matches_nothing_is_a_usage_error() {
        assert_eq!(
            usage_error(&["sprite"]),
            "no benchmark name contains `sprite`; the benchmarks are: add, sleep_2ms, add_again"
        );
        // Matching is case-sensitive.
        assert!(usage_error(&["ADD"]).starts_with("no benchmark name contains `ADD`"));
        assert_eq!(
            usage_error(&["add", "sleep"]),
            "expected at most one filter, but also got `sleep`"
        );
        assert_eq!(usage_error(&["--fast"]), "unexpected argument `--fast`");
    }

    #[test]
    fn a_run_prints_a_line_for_each_benchmark_and_writes_the_report() {
        let files = files("run");
        let output = run_fakes(&[], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 5, "{output}");
        // Paths are shown relative to the root.
        assert_eq!(lines[0], "no baseline: `baseline.json` does not exist");
        // Names are padded to the longest one.
        assert!(lines[1].starts_with("add        median "), "{output}");
        assert!(lines[2].starts_with("sleep_2ms  median "), "{output}");
        assert!(lines[3].starts_with("add_again  median "), "{output}");
        for line in &lines[1..4] {
            assert!(line.contains("  p95 "), "{output}");
            assert!(line.contains("  7 x "), "{output}");
            assert!(line.ends_with("  no baseline"), "{output}");
        }
        // 2 ms of sleep is printed in milliseconds.
        assert!(lines[2].contains(" ms  p95 "), "{output}");
        let latest = Path::new("out").join("latest.json");
        assert_eq!(lines[4], format!("wrote `{}`", latest.display()));

        // The report holds the same three benchmarks, and is a baseline.
        let report = fs::read_to_string(&files.latest).unwrap();
        let value = nadir_codec::json::parse(&report, nadir_codec::Limits::default()).unwrap();
        let names: Vec<&str> = value
            .get("benchmarks")
            .and_then(|benchmarks| benchmarks.as_array())
            .unwrap()
            .iter()
            .map(|benchmark| {
                benchmark
                    .get("name")
                    .and_then(|name| name.as_str())
                    .unwrap()
            })
            .collect();
        assert_eq!(names, ["add", "sleep_2ms", "add_again"]);
        assert!(report.contains("\"samples\": 7"), "{report}");
        let baseline = Baseline::parse(&report).unwrap();
        assert!(matches!(
            baseline.compare("sleep_2ms", 2e6),
            Change::Within(_)
        ));
    }

    #[test]
    fn a_filtered_run_reports_only_what_ran() {
        let files = files("filtered");
        let output = run_fakes(&["sleep"], &files).unwrap();
        assert_eq!(output.lines().count(), 3, "{output}");
        let report = fs::read_to_string(&files.latest).unwrap();
        assert!(
            report.contains("sleep_2ms") && !report.contains("add"),
            "{report}"
        );
    }

    #[test]
    fn results_are_compared_with_the_baseline() {
        let files = files("baseline");
        fs::create_dir_all(files.baseline.parent().unwrap()).unwrap();
        // The sleep takes at least 2 ms: far slower than the first
        // baseline below, far faster than the second.
        let baseline = |median_ns: f64| {
            format!(r#"{{"benchmarks": [{{"name": "sleep_2ms", "median_ns": {median_ns:?}}}]}}"#)
        };

        fs::write(&files.baseline, baseline(1000.0)).unwrap();
        let output = run_fakes(&[], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 5, "{output}");
        assert!(lines[0].ends_with("  no baseline"), "{output}");
        assert!(lines[1].ends_with("% vs baseline  SLOWER"), "{output}");
        assert!(lines[2].ends_with("  no baseline"), "{output}");
        assert!(lines[3].starts_with("wrote "), "{output}");
        assert_eq!(lines[4], "1 of 3 more than 10% slower than the baseline");

        fs::write(&files.baseline, baseline(60e9)).unwrap();
        let output = run_fakes(&["sleep"], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 2, "{output}");
        assert!(lines[0].ends_with("-100.0% vs baseline"), "{output}");
    }

    #[test]
    fn a_broken_baseline_stops_the_run_before_it_starts() {
        let files = files("broken-baseline");
        fs::create_dir_all(files.baseline.parent().unwrap()).unwrap();
        fs::write(&files.baseline, "{}").unwrap();
        let error = run_fakes(&[], &files).unwrap_err();
        assert!(
            matches!(&error, BenchError::Report { path, detail }
                if *path == files.baseline && detail == "`benchmarks` is missing"),
            "{error:?}"
        );
        assert!(!files.latest.exists());
    }

    #[test]
    fn a_benchmark_of_the_other_build_is_chosen_but_not_run() {
        let files = files("split");
        let output = run_these(SPLIT, &[], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 4, "{output}");
        assert!(lines[1].starts_with("add  median "), "{output}");
        assert_eq!(
            lines[2],
            format!("wrote `{}`", Path::new("out").join("latest.json").display())
        );
        assert_eq!(
            lines[3],
            format!("1 of the 2 chosen run in the build {OTHER_BUILD}, not this one")
        );
        assert_eq!(reported(&files.latest), ["add"]);
    }

    #[test]
    fn a_filter_only_the_other_build_matches_writes_an_empty_report() {
        let files = files("elsewhere");
        let output = run_these(SPLIT, &["where"], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 3, "{output}");
        assert!(lines[1].starts_with("wrote "), "{output}");
        assert_eq!(
            lines[2],
            format!("1 of the 1 chosen run in the build {OTHER_BUILD}, not this one")
        );
        assert_eq!(
            fs::read_to_string(&files.latest).unwrap(),
            report::to_json(&[])
        );
        // A filter neither build matches is still refused.
        let error = run_these(SPLIT, &["nowhere"], &files).unwrap_err();
        assert_eq!(
            error.to_string(),
            "no benchmark name contains `nowhere`; the benchmarks are: add, elsewhere"
        );
    }

    #[test]
    fn an_appended_run_adds_its_results_to_the_report() {
        let files = files("append");
        run_fakes(&["add_again"], &files).unwrap();
        let output = run_fakes(&["sleep", "--append"], &files).unwrap();
        let lines: Vec<&str> = output.lines().collect();
        assert_eq!(lines.len(), 3, "{output}");
        assert!(lines[1].starts_with("sleep_2ms  median "), "{output}");
        assert_eq!(
            lines[2],
            format!(
                "added to `{}`",
                Path::new("out").join("latest.json").display()
            )
        );
        assert_eq!(reported(&files.latest), ["add_again", "sleep_2ms"]);
        // A benchmark run again takes its own place.
        run_fakes(&["--append", "add"], &files).unwrap();
        assert_eq!(reported(&files.latest), ["add_again", "sleep_2ms", "add"]);
        // Without `--append`, the report is new.
        run_fakes(&["sleep"], &files).unwrap();
        assert_eq!(reported(&files.latest), ["sleep_2ms"]);
    }

    #[test]
    fn an_appended_run_with_no_report_yet_writes_one() {
        let files = files("append-new");
        run_these(SPLIT, &["--append"], &files).unwrap();
        assert_eq!(reported(&files.latest), ["add"]);
    }

    #[test]
    fn a_broken_report_stops_an_appended_run_before_it_starts() {
        let broken = files("append-broken");
        fs::create_dir_all(broken.latest.parent().unwrap()).unwrap();
        fs::write(&broken.latest, "{}").unwrap();
        let error = run_fakes(&["--append"], &broken).unwrap_err();
        assert!(
            matches!(&error, BenchError::Report { path, detail }
                if *path == broken.latest && detail == "`benchmarks` is missing"),
            "{error:?}"
        );
        assert_eq!(fs::read_to_string(&broken.latest).unwrap(), "{}");

        // A report that cannot be read: a directory in its place.
        let unreadable = files("append-unreadable");
        fs::create_dir_all(&unreadable.latest).unwrap();
        let error = run_fakes(&["--append"], &unreadable).unwrap_err();
        assert!(
            matches!(&error, BenchError::Read { path, .. } if *path == unreadable.latest),
            "{error:?}"
        );
    }

    #[test]
    fn a_report_that_cannot_be_written_is_an_error() {
        let mut files = files("unwritable");
        // A file where the report's directory should be.
        fs::create_dir_all(files.baseline.parent().unwrap()).unwrap();
        let blocker = files.baseline.with_file_name("blocker");
        fs::write(&blocker, "in the way").unwrap();
        files.latest = blocker.join("latest.json");
        let error = run_fakes(&["add_again"], &files).unwrap_err();
        assert!(
            matches!(&error, BenchError::Write { path, .. } if *path == files.latest),
            "{error:?}"
        );
    }

    #[test]
    fn a_benchmark_that_times_nothing_is_reported() {
        let benchmarks = [Benchmark {
            name: "forgetful",
            run: Some(forgetful),
            limit: None,
        }];
        let mut out = Vec::new();
        let error = run(
            Args::new(Vec::<String>::new()),
            &benchmarks,
            Config::fast(),
            &files("forgetful"),
            &mut out,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "benchmark `forgetful` did not time anything"
        );
    }

    /// Reports 2 ms, whatever the machine.
    fn two_ms(bencher: &mut Bencher) {
        bencher.iter_reported(|| Duration::from_millis(2));
    }

    #[test]
    fn a_median_over_its_limit_fails_the_run_once_the_report_is_written() {
        let held_to = |name, limit| Benchmark {
            name,
            run: Some(two_ms),
            limit: Some(Duration::from_micros(limit)),
        };
        let files = files("limit");
        // A median at its limit keeps to it.
        let within = [held_to("at", 2_000), held_to("under", 2_001)];
        run_these(&within, &[], &files).unwrap();
        assert_eq!(reported(&files.latest), ["at", "under"]);

        let over = [
            held_to("over", 1_999),
            held_to("at", 2_000),
            held_to("far_over", 500),
        ];
        let error = run_these(&over, &[], &files).unwrap_err();
        assert!(
            matches!(&error, BenchError::OverLimit(benchmarks) if benchmarks.len() == 2),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "`over` took 2.000 ms at the median, over its limit of 1.999 ms; \
             `far_over` took 2.000 ms at the median, over its limit of 0.500 ms"
        );
        assert_eq!(reported(&files.latest), ["over", "at", "far_over"]);
    }

    #[test]
    fn the_real_files_are_in_the_workspace() {
        let files = Files::in_workspace();
        assert!(files.latest.ends_with("target/bench/latest.json"));
        assert!(files.baseline.ends_with("bench/baseline.json"));
        assert_eq!(files.latest.ancestors().nth(3), Some(files.root.as_path()));
        assert!(files.root.join("Cargo.lock").exists());
        assert_eq!(
            files.shown(&files.baseline).to_string(),
            Path::new("bench")
                .join("baseline.json")
                .display()
                .to_string()
        );
        // A path outside the root is shown whole.
        let outside = Path::new("elsewhere").join("x.json");
        assert_eq!(
            files.shown(&outside).to_string(),
            outside.display().to_string()
        );
    }
}
