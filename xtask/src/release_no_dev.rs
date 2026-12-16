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

//! `cargo xtask release-no-dev`: a release build of each game, the sandbox
//! and fleet, contains no dev tooling: neither nadir-debug, nor the facade's
//! `dev` or `diagnostics` feature, nor the counting allocator they turn on
//! (ADR-0113, ADR-0120).

use std::path::Path;

use crate::cargo;
use crate::check::Report;
use crate::error::Error;

/// The packages whose release builds are checked: the workspace's games.
const GAMES: &[&str] = &["sandbox", "fleet"];

/// The crate that may only be reached through the `dev` feature.
const DEV_ONLY: &str = "nadir-debug";

/// The features that only development and demo builds may turn on, by
/// package: the facade's, and nadir-platform's counting allocator, which
/// both turn on.
const DEV_FEATURES: &[(&str, &str)] = &[
    ("nadir_engine", "dev"),
    ("nadir_engine", "diagnostics"),
    ("nadir-platform", "dev"),
];

/// The arguments that list the packages a build of `game` links, one per
/// line, each with its features in brackets after it. The `dev` feature is
/// not asked for.
fn args(game: &str) -> [&str; 9] {
    [
        "tree",
        "-p",
        game,
        "-e",
        "normal",
        "--prefix",
        "none",
        "-f",
        "{p} [{f}]",
    ]
}

/// Runs the check on the workspace at `root`, for each of [`GAMES`].
pub(crate) fn run(root: &Path) -> Result<Report, Error> {
    let mut report = Report::default();
    for game in GAMES {
        let found = check(game, &cargo::capture(root, &args(game))?)?;
        report.violations.extend(found.violations);
        for note in found.notes {
            if !report.notes.contains(&note) {
                report.notes.push(note);
            }
        }
    }
    Ok(report)
}

/// Looks for the dev-only crate and the dev-only features in the output of
/// `cargo tree` for `game`.
fn check(game: &str, tree: &str) -> Result<Report, Error> {
    let mut packages = tree
        .lines()
        .filter_map(|line| Some((line.split_whitespace().next()?, line)));
    // The tree starts with the package it was asked about. Anything else
    // means the output is not what this check thinks it is.
    if packages.next().map(|(package, _)| package) != Some(game) {
        return Err(Error::UnexpectedOutput {
            command: cargo::display(&args(game)),
            detail: format!("the first line does not name `{game}`"),
        });
    }

    let mut debug = false;
    let mut found: Vec<(&str, &str)> = Vec::new();
    for (package, line) in packages {
        debug |= package == DEV_ONLY;
        for feature in features(line) {
            let pair = (package, feature);
            if DEV_FEATURES.contains(&pair) && !found.contains(&pair) {
                found.push(pair);
            }
        }
    }

    let mut report = Report::default();
    if debug {
        report.violations.push(format!(
            "`{DEV_ONLY}` is in the dependency tree of `{game}` without the `dev` feature"
        ));
        report.notes.push(format!(
            "Make `{DEV_ONLY}` an optional dependency that only `dev` enables."
        ));
    }
    for (package, feature) in &found {
        report.violations.push(format!(
            "`{package}` has its `{feature}` feature in the dependency tree of `{game}`"
        ));
    }
    if !found.is_empty() {
        report.notes.push(
            "Turn on the facade's `dev` and `diagnostics` only from a `[features]` table, \
             never from a dependency: a shipped game has neither (ADR-0113)."
                .to_string(),
        );
    }
    Ok(report)
}

/// The features of a line of [`args`]'s output: those in its last `[...]`,
/// which `{f}` prints separated by commas. None on a line without one.
fn features(line: &str) -> impl Iterator<Item = &str> {
    let list = line
        .rfind('[')
        .and_then(|start| {
            let rest = line.get(start + 1..)?;
            rest.get(..rest.find(']')?)
        })
        .unwrap_or("");
    list.split(',').filter(|feature| !feature.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_without_the_debug_crate_passes() {
        let tree = "sandbox v0.1.0 (/work/nadir/games/sandbox)\n\
                    nadir v0.1.0 (/work/nadir/crates/engine)\n\
                    nadir-core v0.1.0 (/work/nadir/crates/core)\n\
                    nadir-render v0.1.0 (/work/nadir/crates/render)\n\
                    nadir-core v0.1.0 (/work/nadir/crates/core) (*)\n";
        assert_eq!(check("sandbox", tree).unwrap(), Report::default());
        assert_eq!(
            check("sandbox", "sandbox v0.1.0 (/work/nadir/games/sandbox)\n").unwrap(),
            Report::default()
        );
    }

    #[test]
    fn the_debug_crate_anywhere_in_the_tree_fails() {
        let tree = "sandbox v0.1.0 (/work/nadir/games/sandbox)\n\
                    nadir v0.1.0 (/work/nadir/crates/engine)\n\
                    nadir-debug v0.1.0 (/work/nadir/crates/debug)\n\
                    nadir-core v0.1.0 (/work/nadir/crates/core)\n";
        let report = check("sandbox", tree).unwrap();
        assert_eq!(
            report.violations,
            ["`nadir-debug` is in the dependency tree of `sandbox` without the `dev` feature"]
        );
        assert_eq!(report.notes.len(), 1);
    }

    #[test]
    fn only_a_whole_package_name_counts() {
        // A path or a longer name that contains `nadir-debug` is not it.
        let tree = "sandbox v0.1.0 (/work/nadir-debug/games/sandbox)\n\
                    nadir-debug-draw v0.1.0 (/work/nadir-debug/crates/debug-draw)\n";
        assert_eq!(check("sandbox", tree).unwrap(), Report::default());
    }

    #[test]
    fn a_line_s_features_are_those_in_its_last_brackets() {
        let of = |line| features(line).collect::<Vec<_>>();
        assert_eq!(
            of("nadir-core v0.5.0 (/work/[x]/core) [profile]"),
            ["profile"]
        );
        assert_eq!(
            of("nadir_engine v0.5.0 (/work/engine) [dev,diagnostics] (*)"),
            ["dev", "diagnostics"]
        );
        assert_eq!(
            of("nadir_engine v0.5.0 (/work/engine) []"),
            Vec::<&str>::new()
        );
        assert_eq!(of("nadir_engine v0.5.0 (/work/engine)"), Vec::<&str>::new());
        assert_eq!(
            of("nadir_engine v0.5.0 (/work/engine) [dev"),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn a_tree_whose_features_are_a_release_build_s_passes() {
        // `dev` on another package, or another feature of the facade's,
        // is not a development build.
        let tree = "sandbox v0.5.0 (/work/nadir/games/sandbox) []\n\
                    nadir_engine v0.5.0 (/work/nadir/crates/engine) [headless-test]\n\
                    nadir-core v0.5.0 (/work/nadir/crates/core) [profile]\n\
                    nadir-render v0.5.0 (/work/nadir/crates/render) [dev]\n\
                    nadir-platform v0.5.0 (/work/nadir/crates/platform) [] (*)\n";
        assert_eq!(check("sandbox", tree).unwrap(), Report::default());
    }

    #[test]
    fn the_facade_s_dev_or_diagnostics_or_the_counting_allocator_fails() {
        let tree = "sandbox v0.5.0 (/work/nadir/games/sandbox) []\n\
                    nadir_engine v0.5.0 (/work/nadir/crates/engine) [diagnostics,dev]\n\
                    nadir-platform v0.5.0 (/work/nadir/crates/platform) [dev]\n\
                    nadir-platform v0.5.0 (/work/nadir/crates/platform) [dev] (*)\n";
        let report = check("sandbox", tree).unwrap();
        assert_eq!(
            report.violations,
            [
                "`nadir_engine` has its `diagnostics` feature in the dependency tree of `sandbox`",
                "`nadir_engine` has its `dev` feature in the dependency tree of `sandbox`",
                "`nadir-platform` has its `dev` feature in the dependency tree of `sandbox`",
            ]
        );
        assert_eq!(
            report.notes,
            [
                "Turn on the facade's `dev` and `diagnostics` only from a `[features]` table, \
                 never from a dependency: a shipped game has neither (ADR-0113)."
            ]
        );
        // Each alone fails too.
        for (line, violation) in [
            (
                "nadir_engine v0.5.0 (/e) [diagnostics]",
                "`nadir_engine` has its `diagnostics` feature in the dependency tree of `sandbox`",
            ),
            (
                "nadir-platform v0.5.0 (/p) [dev] (*)",
                "`nadir-platform` has its `dev` feature in the dependency tree of `sandbox`",
            ),
        ] {
            let tree = format!("sandbox v0.5.0 (/s) []\n{line}\n");
            assert_eq!(
                check("sandbox", &tree).unwrap().violations,
                [violation],
                "{line}"
            );
        }
    }

    #[test]
    fn each_game_s_tree_is_checked_under_its_own_name() {
        assert_eq!(GAMES, ["sandbox", "fleet"]);
        let tree = "fleet v0.5.0 (/work/nadir/games/fleet) []\n\
                    nadir_engine v0.5.0 (/work/nadir/crates/engine) [dev]\n\
                    nadir-debug v0.5.0 (/work/nadir/crates/debug) []\n";
        assert_eq!(
            check("fleet", tree).unwrap().violations,
            [
                "`nadir-debug` is in the dependency tree of `fleet` without the `dev` feature",
                "`nadir_engine` has its `dev` feature in the dependency tree of `fleet`",
            ]
        );
        // The sandbox's tree is not fleet's, nor fleet's the sandbox's.
        assert!(matches!(
            check("fleet", "sandbox v0.5.0 (/s) []\n"),
            Err(Error::UnexpectedOutput { .. })
        ));
        assert!(matches!(
            check("sandbox", "fleet v0.5.0 (/f) []\n"),
            Err(Error::UnexpectedOutput { .. })
        ));
    }

    #[test]
    fn output_that_is_not_the_sandbox_tree_is_an_error() {
        for tree in ["", "\n", "nadir v0.1.0 (/work/nadir/crates/engine)\n"] {
            assert!(
                matches!(check("sandbox", tree), Err(Error::UnexpectedOutput { .. })),
                "{tree:?}"
            );
        }
    }
}
