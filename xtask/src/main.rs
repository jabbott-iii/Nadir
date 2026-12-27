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

//! Build automation for the Nadir workspace: CI checks, goldens, the
//! release files and the demo page.
//!
//! Run it as `cargo xtask <command>`; `cargo xtask --help` lists the
//! commands. The checks, the fuzzer and the benchmarks are specified in
//! `docs/04-quality.md`.
//!
//! This tool never uploads, publishes or signs anything, and makes no
//! network calls of its own.

mod cargo;
mod check;
mod crates;
mod deps;
mod dist;
mod error;
mod features;
mod fuzz;
mod golden;
mod headers;
mod layers;
mod metadata;
mod release_no_dev;
mod site;
mod symbolicate;
mod unsafe_audit;
mod workflows;

use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use nadir_core::CoreError;
use nadir_core::cli::Args;

use crate::check::CHECKS;
use crate::error::Error;

/// The exit code for a command line that was not understood.
const EXIT_USAGE: u8 = 2;

fn main() -> ExitCode {
    match run(Args::from_env(), &workspace_root(), &mut io::stdout()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        // If standard error is closed too, there is nobody left to tell.
        Err(error @ Error::Usage(_)) => {
            let _ = writeln!(io::stderr(), "xtask: {error}\n\n{}", usage());
            ExitCode::from(EXIT_USAGE)
        }
        Err(error) => {
            let _ = writeln!(io::stderr(), "xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the command that `args` names on the workspace at `root`. Returns
/// whether it passed.
fn run(mut args: Args, root: &Path, out: &mut dyn Write) -> Result<bool, Error> {
    let command = args.subcommand();
    if args.flag("--help") {
        out.write_all(usage().as_bytes()).map_err(Error::Output)?;
        return Ok(true);
    }
    let usage = |error: CoreError| Error::Usage(error.to_string());
    let Some(command) = command else {
        args.finish().map_err(usage)?;
        return Err(Error::Usage("no command given".to_string()));
    };
    match command.as_str() {
        "fuzz-smoke" => return fuzz::command(args, root, out),
        "golden" => return golden::command(args, root, out),
        "site" => return site::command(args, root, out),
        "dist" => return dist::command(args, root, out),
        "symbolicate" => return symbolicate::command(args, root, out),
        "bench" => {
            let filter = args.finish().map_err(usage)?;
            for command in bench_commands(&filter) {
                cargo::run(root, &command)?;
            }
            return Ok(true);
        }
        "soak" => {
            let soak = soak_command(args)?;
            let soak: Vec<&str> = soak.iter().map(String::as_str).collect();
            cargo::run(root, &soak)?;
            return Ok(true);
        }
        "cook" => {
            let force = args.flag("--force");
            let watching = args.flag("--watch");
            let game = match args.value("--game").map_err(usage)? {
                None => None,
                Some(name) => Some(Game::from_name(&name).ok_or_else(|| {
                    Error::Usage(format!(
                        "there is no game `{name}`: try `sandbox` or `fleet`"
                    ))
                })?),
            };
            if let Some(argument) = args.finish().map_err(usage)?.first() {
                return Err(Error::Usage(format!(
                    "`cook` takes no arguments but `--force`, `--watch` and `--game NAME`, \
                     and got `{argument}`"
                )));
            }
            if watching {
                cargo::run(root, &watch_command(game.unwrap_or(Game::Sandbox), force))?;
                return Ok(true);
            }
            cook(root, game, force)?;
            return Ok(true);
        }
        _ => {}
    }

    let extra = args.finish().map_err(usage)?;
    if let Some(argument) = extra.first() {
        return Err(Error::Usage(format!(
            "`{command}` takes no arguments, but got `{argument}`"
        )));
    }
    let passed = if command == "ci" {
        check::run_all(CHECKS, root, out)
    } else if let Some(check) = CHECKS.iter().find(|check| check.name == command) {
        check::run_one(check, root, out)
    } else {
        return Err(Error::Usage(format!("unknown command `{command}`")));
    };
    passed.map_err(Error::Output)
}

/// The cargo commands behind `cargo xtask bench [FILTER]`, run in turn:
/// the benchmarks run in release mode, in two builds of the harness, the
/// `nadir-bench` binary, which checks the filter and reports for itself.
/// The first, without nadir-bench's `diagnostics` feature, runs the
/// benchmarks but the `diagnostics_*` ones and writes the report. The
/// second, with the feature, which those need (ADR-0113), runs them and
/// adds them to the report (`--append`): the feature's counting allocator
/// would slow the others (`docs/04-quality.md`).
fn bench_commands(filter: &[String]) -> [Vec<&str>; 2] {
    let plain = ["run", "--release", "--package", "nadir-bench", "--"];
    let diagnostics = [
        "run",
        "--release",
        "--package",
        "nadir-bench",
        "--features",
        "diagnostics",
        "--",
        "--append",
    ];
    [plain.as_slice(), diagnostics.as_slice()].map(|command| {
        let mut command = command.to_vec();
        command.extend(filter.iter().map(String::as_str));
        command
    })
}

/// The cargo arguments behind `cargo xtask soak --audio [--minutes N]
/// [--silent]`: the soak, built in release mode, as the benchmarks are. Its
/// options are checked here, as `Args` refuses those it is not told of,
/// and the soak checks them again. A soak that fails exits 1, and so does
/// this tool (ADR-0052).
fn soak_command(mut args: Args) -> Result<Vec<String>, Error> {
    let usage = |error: CoreError| Error::Usage(error.to_string());
    let audio = args.flag("--audio");
    let silent = args.flag("--silent");
    let minutes: Option<u32> = args.parsed("--minutes").map_err(usage)?;
    if let Some(argument) = args.finish().map_err(usage)?.first() {
        return Err(Error::Usage(format!(
            "`soak` takes only options, but got `{argument}`"
        )));
    }
    if !audio {
        return Err(Error::Usage(
            "`soak` needs `--audio`, the only soak so far".to_string(),
        ));
    }
    if minutes == Some(0) {
        return Err(Error::Usage("`--minutes` must be 1 or more".to_string()));
    }
    let mut command: Vec<String> = [
        "run",
        "--release",
        "--package",
        "nadir-bench",
        "--bin",
        "soak",
        "--",
        "--audio",
    ]
    .map(String::from)
    .into();
    if let Some(minutes) = minutes {
        command.extend(["--minutes".to_string(), minutes.to_string()]);
    }
    if silent {
        command.push("--silent".to_string());
    }
    Ok(command)
}

/// A game of the workspace, whose assets `cargo xtask cook` cooks
/// (ADR-0120).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Game {
    /// The sandbox: `assets/` into `target/cooked/`.
    Sandbox,
    /// Fleet: `games/fleet/assets/` into `target/cooked-fleet/`.
    Fleet,
}

impl Game {
    /// The game that `--game NAME` names.
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "sandbox" => Some(Self::Sandbox),
            "fleet" => Some(Self::Fleet),
            _ => None,
        }
    }

    /// Its assets, and the folder they are cooked into, both below the
    /// workspace root.
    fn folders(self) -> (&'static str, &'static str) {
        match self {
            Self::Sandbox => ("assets", "target/cooked"),
            Self::Fleet => ("games/fleet/assets", "target/cooked-fleet"),
        }
    }
}

/// The cargo arguments behind the sandbox's part of `cargo xtask cook
/// [--force]`: the cook tool, built in release mode, from `assets/` into
/// `target/cooked/`, both below the workspace root, where cargo runs.
fn cook_command(force: bool) -> Vec<&'static str> {
    game_cook_command(Game::Sandbox, force)
}

/// The cargo arguments that cook `game`'s assets into its folder
/// ([`Game::folders`]).
fn game_cook_command(game: Game, force: bool) -> Vec<&'static str> {
    let (from, into) = game.folders();
    cook_from(force, from, into)
}

/// The cargo arguments behind the studio's part of `cargo xtask cook
/// [--force]`: the cook tool from `tools/studio/assets/`, the studio's
/// fonts, into `target/cooked-studio/` (roadmap M12.1).
fn studio_cook_command(force: bool) -> Vec<&'static str> {
    cook_from(force, "tools/studio/assets", "target/cooked-studio")
}

/// The cargo commands behind `cargo xtask cook [--game NAME] [--force]`,
/// run in turn: every game's assets, then the studio's; or, with a game,
/// that game's alone (ADR-0120).
fn cook_commands(game: Option<Game>, force: bool) -> Vec<Vec<&'static str>> {
    match game {
        Some(game) => vec![game_cook_command(game, force)],
        None => vec![
            game_cook_command(Game::Sandbox, force),
            game_cook_command(Game::Fleet, force),
            studio_cook_command(force),
        ],
    }
}

/// The cargo arguments behind `cargo xtask cook --watch [--game NAME]
/// [--force]`: the cook tool, built in release mode, cooking `game`'s
/// assets into its folder, then again whenever a file in them changes,
/// until stopped (ADR-0042, ADR-0109).
fn watch_command(game: Game, force: bool) -> Vec<&'static str> {
    let mut command = vec![
        "run",
        "--release",
        "--package",
        "nadir-cook",
        "--",
        "--watch",
    ];
    if force {
        command.push("--force");
    }
    let (from, into) = game.folders();
    command.extend([from, into]);
    command
}

fn cook_from(force: bool, from: &'static str, into: &'static str) -> Vec<&'static str> {
    let mut command = vec!["run", "--release", "--package", "nadir-cook", "--"];
    if force {
        command.push("--force");
    }
    command.extend([from, into]);
    command
}

/// Cooks the assets as `cargo xtask cook [--game NAME]` does
/// ([`cook_commands`]).
fn cook(root: &Path, game: Option<Game>, force: bool) -> Result<(), Error> {
    for command in cook_commands(game, force) {
        cargo::run(root, &command)?;
    }
    Ok(())
}

/// The workspace root: the directory above this crate's manifest.
fn workspace_root() -> PathBuf {
    let xtask = Path::new(env!("CARGO_MANIFEST_DIR"));
    xtask.parent().unwrap_or(xtask).to_path_buf()
}

fn usage() -> String {
    let mut text = String::from("Usage: cargo xtask <command>\n\nCommands:\n");
    let commands = CHECKS.iter().map(|check| (check.name, check.about)).chain([
        (
            "ci",
            "All of the above in order, stopping at the first failure",
        ),
        (
            "fuzz-smoke",
            "Fuzz the parsers: [--secs N] for each target, [--target NAME] for one",
        ),
        (
            "golden",
            "Draw the golden scenes and compare them with tests/golden: [--bless] rewrites those that differ",
        ),
        (
            "bench",
            "Run the benchmarks in release mode: [FILTER] for those whose name contains it",
        ),
        (
            "soak",
            "Soak the audio on this machine's device: --audio, [--minutes N] (10), [--silent]",
        ),
        (
            "site",
            "Build the site into target/site, or [--out DIR]: pages, captures, diagrams, download",
        ),
        (
            "dist",
            "Build this machine's release files into target/dist, or [--out DIR]: archive, .debs",
        ),
        (
            "symbolicate",
            "Print a crash report with its frames' functions, files and lines: REPORT, [--symbols DIR]",
        ),
    ]);
    for (name, about) in commands {
        // Writing to a `String` cannot fail.
        let _ = writeln!(text, "  {name:<14}  {about}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a command line that must be rejected, and returns the message.
    fn usage_error(args: &[&str]) -> String {
        let mut out = Vec::new();
        match run(Args::new(args.iter().copied()), Path::new("."), &mut out) {
            Err(Error::Usage(message)) => {
                assert_eq!(out, b"", "a rejected command line printed something");
                message
            }
            other => panic!("expected a usage error for {args:?}, got {other:?}"),
        }
    }

    #[test]
    fn help_lists_every_command() {
        let mut out = Vec::new();
        let passed = run(Args::new(["--help"]), Path::new("."), &mut out).unwrap();
        assert!(passed);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text, usage());
        for name in [
            "fmt",
            "clippy",
            "test",
            "deps",
            "layers",
            "crates",
            "unsafe-audit",
            "headers",
            "workflows",
            "release-no-dev",
            "features",
            "ci",
            "fuzz-smoke",
            "golden",
            "bench",
            "soak",
            "site",
            "dist",
            "cook",
        ] {
            assert!(
                text.lines()
                    .any(|line| line.starts_with(&format!("  {name} "))),
                "`{name}` is missing from:\n{text}"
            );
        }
        // Asking for help on a command gives the same text, and does not
        // run the command. (Not `ci`: if this ever did run it, `ci` would
        // run these tests again, without end.)
        let mut out = Vec::new();
        assert!(
            run(
                Args::new(["unsafe-audit", "--help"]),
                Path::new("."),
                &mut out
            )
            .unwrap()
        );
        assert_eq!(String::from_utf8(out).unwrap(), usage());
    }

    #[test]
    fn usage_columns_fit_the_longest_command_name() {
        let longest = CHECKS.iter().map(|check| check.name.len()).max().unwrap();
        assert_eq!(longest, 14);
    }

    #[test]
    fn a_missing_or_unknown_command_is_a_usage_error() {
        assert_eq!(usage_error(&[]), "no command given");
        assert_eq!(usage_error(&["frobnicate"]), "unknown command `frobnicate`");
        // Names are matched whole and case-sensitively.
        assert_eq!(usage_error(&["dep"]), "unknown command `dep`");
        assert_eq!(usage_error(&["CI"]), "unknown command `CI`");
    }

    #[test]
    fn stray_arguments_are_usage_errors() {
        assert_eq!(
            usage_error(&["deps", "extra"]),
            "`deps` takes no arguments, but got `extra`"
        );
        assert_eq!(
            usage_error(&["ci", "--fast"]),
            "unexpected argument `--fast`"
        );
        assert_eq!(
            usage_error(&["--verbose"]),
            "unexpected argument `--verbose`"
        );
        assert_eq!(
            usage_error(&["ci", "--", "--help"]),
            "`ci` takes no arguments, but got `--help`"
        );
    }

    #[test]
    fn a_command_runs_its_check_on_the_given_root() {
        // A directory that is not a workspace: the audit runs, and fails
        // because the three FFI crate roots are not there.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        let passed = run(Args::new(["unsafe-audit"]), &root, &mut out).unwrap();
        assert!(!passed);
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("violation: crates/sys/src/lib.rs was not found"),
            "{text}"
        );
        assert!(
            text.ends_with("unsafe-audit: FAILED (3 violations)\n"),
            "{text}"
        );
    }

    #[test]
    fn fuzz_smoke_takes_its_own_options() {
        assert_eq!(
            usage_error(&["fuzz-smoke", "--target", "nope"]),
            "unknown fuzz target `nope`; the targets are: json, qoi, inflate, png, klz, kbj, bmfont, wav, \
             atlas, aseprite, ldtk, level, prefab, emitter, ui_style, kpak, qoa, kpcm, font, ksav, settings, \
             cook_report, diagnostics, csv"
        );
        assert_eq!(
            usage_error(&["fuzz-smoke", "--secs"]),
            "option `--secs` needs a value"
        );

        // With no time, only the seeds in `fuzz/corpus/json/` run.
        let mut out = Vec::new();
        let args = Args::new(["fuzz-smoke", "--secs", "0", "--target", "json"]);
        let passed = run(args, &workspace_root(), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(passed, "{text}");
        assert!(
            text.starts_with("fuzz-smoke: 1 target, 0 s each, seed 0x"),
            "{text}"
        );
        assert!(text.ends_with("fuzz-smoke: ok\n"), "{text}");
    }

    #[test]
    fn bench_passes_its_filter_to_the_harness_in_release_mode() {
        // Without nadir-bench's `diagnostics` feature, then with it, adding
        // its results to the report.
        let plain = ["run", "--release", "--package", "nadir-bench", "--"];
        let diagnostics = [
            "run",
            "--release",
            "--package",
            "nadir-bench",
            "--features",
            "diagnostics",
            "--",
            "--append",
        ];
        assert_eq!(
            bench_commands(&["json".to_string()]),
            [
                [plain.as_slice(), &["json"]].concat(),
                [diagnostics.as_slice(), &["json"]].concat(),
            ]
        );
        assert_eq!(bench_commands(&[]), [plain.to_vec(), diagnostics.to_vec()]);
        // Options are not passed on.
        assert_eq!(
            usage_error(&["bench", "--fast"]),
            "unexpected argument `--fast`"
        );
    }

    #[test]
    fn soak_runs_the_audio_soak_in_release_mode_with_its_options() {
        let soak = |args: &[&str]| soak_command(Args::new(args.iter().copied())).unwrap();
        let start = [
            "run",
            "--release",
            "--package",
            "nadir-bench",
            "--bin",
            "soak",
            "--",
            "--audio",
        ];
        assert_eq!(soak(&["--audio"]), start);
        let mut all = start.to_vec();
        all.extend(["--minutes", "1", "--silent"]);
        assert_eq!(soak(&["--silent", "--minutes", "1", "--audio"]), all);
        assert_eq!(soak(&["--audio", "--minutes=1", "--silent"]), all);

        assert_eq!(
            usage_error(&["soak"]),
            "`soak` needs `--audio`, the only soak so far"
        );
        assert_eq!(
            usage_error(&["soak", "--audio", "--minutes", "0"]),
            "`--minutes` must be 1 or more"
        );
        assert_eq!(
            usage_error(&["soak", "--audio", "--minutes", "ten"]),
            "invalid value `ten` for option `--minutes`"
        );
        assert_eq!(
            usage_error(&["soak", "--audio", "--loud"]),
            "unexpected argument `--loud`"
        );
        assert_eq!(
            usage_error(&["soak", "--audio", "now"]),
            "`soak` takes only options, but got `now`"
        );
    }

    #[test]
    fn cook_runs_the_cook_tool_on_the_workspace_s_assets() {
        assert_eq!(
            cook_command(false),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "assets",
                "target/cooked"
            ]
        );
        assert_eq!(
            cook_command(true),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "--force",
                "assets",
                "target/cooked"
            ]
        );
        assert_eq!(
            studio_cook_command(true),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "--force",
                "tools/studio/assets",
                "target/cooked-studio"
            ]
        );
        assert_eq!(
            studio_cook_command(false),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "tools/studio/assets",
                "target/cooked-studio"
            ]
        );
        assert_eq!(
            watch_command(Game::Sandbox, false),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "--watch",
                "assets",
                "target/cooked"
            ]
        );
        assert_eq!(
            watch_command(Game::Sandbox, true),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "--watch",
                "--force",
                "assets",
                "target/cooked"
            ]
        );
        assert_eq!(
            usage_error(&["cook", "assets"]),
            "`cook` takes no arguments but `--force`, `--watch` and `--game NAME`, and got \
             `assets`"
        );
        assert_eq!(
            usage_error(&["cook", "--watch", "--force", "assets"]),
            "`cook` takes no arguments but `--force`, `--watch` and `--game NAME`, and got \
             `assets`"
        );
        assert_eq!(
            usage_error(&["cook", "--fast"]),
            "unexpected argument `--fast`"
        );
    }

    #[test]
    fn cook_cooks_every_game_then_the_studio_or_the_game_it_is_given() {
        let run = |force| {
            vec!["run", "--release", "--package", "nadir-cook", "--"]
                .into_iter()
                .chain(force)
                .collect::<Vec<_>>()
        };
        let with = |force: Option<&'static str>, from, into| {
            let mut command = run(force);
            command.extend([from, into]);
            command
        };
        assert_eq!(
            cook_commands(None, false),
            [
                with(None, "assets", "target/cooked"),
                with(None, "games/fleet/assets", "target/cooked-fleet"),
                with(None, "tools/studio/assets", "target/cooked-studio"),
            ]
        );
        assert_eq!(
            cook_commands(None, true),
            [
                with(Some("--force"), "assets", "target/cooked"),
                with(Some("--force"), "games/fleet/assets", "target/cooked-fleet"),
                with(
                    Some("--force"),
                    "tools/studio/assets",
                    "target/cooked-studio"
                ),
            ]
        );
        assert_eq!(
            cook_commands(Some(Game::Fleet), false),
            [with(None, "games/fleet/assets", "target/cooked-fleet")]
        );
        assert_eq!(
            cook_commands(Some(Game::Sandbox), true),
            [with(Some("--force"), "assets", "target/cooked")]
        );
        assert_eq!(
            cook_commands(Some(Game::Sandbox), false),
            [cook_command(false)]
        );
        assert_eq!(
            watch_command(Game::Fleet, true),
            [
                "run",
                "--release",
                "--package",
                "nadir-cook",
                "--",
                "--watch",
                "--force",
                "games/fleet/assets",
                "target/cooked-fleet"
            ]
        );
        assert_eq!(Game::from_name("sandbox"), Some(Game::Sandbox));
        assert_eq!(Game::from_name("fleet"), Some(Game::Fleet));
        assert_eq!(Game::from_name("Fleet"), None);
        assert_eq!(
            usage_error(&["cook", "--game", "studio"]),
            "there is no game `studio`: try `sandbox` or `fleet`"
        );
        assert_eq!(
            usage_error(&["cook", "--game"]),
            "option `--game` needs a value"
        );
    }

    #[test]
    fn the_workspace_root_holds_the_workspace_manifest() {
        let manifest = std::fs::read_to_string(workspace_root().join("Cargo.toml")).unwrap();
        assert!(manifest.contains("[workspace]"), "{manifest}");
    }
}
