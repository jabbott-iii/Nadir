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

//! Which program is a project's demo (ADR-0114). A project with a
//! `Cargo.toml` builds the package its manifest marks with
//! `[package.metadata.nadir] demo = true`, found in the JSON of
//! `cargo metadata`, as a release build with its `diagnostics` feature,
//! and runs the program Cargo's JSON messages name. A project without one
//! runs the demo build shipped beside the studio, `nadir-demo`.
//!
//! The functions here read what Cargo wrote; they run nothing, so they are
//! tested on text made by hand.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use nadir_codec::Limits;
use nadir_codec::json::{self, Value};

/// The demo build shipped beside the studio's program, which roadmap M12.12
/// lays out.
pub(crate) const SHIPPED: &str = "nadir-demo";

/// The feature a demo is built with.
pub(crate) const FEATURE: &str = "diagnostics";

/// What the studio runs as a project's demo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The package Cargo builds, in the project's folder.
    Cargo,
    /// A program built already: the demo shipped beside the studio.
    Program(PathBuf),
}

/// What the studio runs as the demo of the project at `root`: Cargo's
/// build, if the project has a `Cargo.toml`, or else `shipped`, the demo
/// shipped beside the studio, if it is there.
///
/// # Errors
///
/// Why neither is there.
pub(crate) fn source(root: &Path, shipped: Option<PathBuf>) -> Result<Source, String> {
    if root.join("Cargo.toml").is_file() {
        return Ok(Source::Cargo);
    }
    match shipped {
        Some(program) if program.is_file() => Ok(Source::Program(program)),
        _ => Err(format!(
            "the project has no `Cargo.toml` to build its demo from, and no `{SHIPPED}` is beside \
             the studio"
        )),
    }
}

/// The demo shipped beside the studio's program, if the studio's program
/// can be found.
pub(crate) fn shipped() -> Option<PathBuf> {
    let name = format!("{SHIPPED}{}", env::consts::EXE_SUFFIX);
    env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(name)))
}

/// The Cargo to run: the one that ran the studio, as Cargo tells the
/// programs it runs in `CARGO`, or else `cargo` on the `PATH`.
pub(crate) fn cargo() -> OsString {
    env::var_os("CARGO")
        .filter(|cargo| !cargo.is_empty())
        .unwrap_or_else(|| OsString::from("cargo"))
}

/// The arguments of `cargo metadata` that list the project's packages.
pub(crate) const METADATA: [&str; 4] = ["metadata", "--format-version", "1", "--no-deps"];

/// The arguments of the `cargo build` that builds `package`'s demo.
pub(crate) fn build_arguments(package: &Package) -> Vec<String> {
    [
        "build",
        "-p",
        &package.name,
        "--bin",
        &package.program,
        "--release",
        "--features",
        FEATURE,
        "--message-format",
        "json-render-diagnostics",
    ]
    .map(str::to_string)
    .to_vec()
}

/// The package marked as the demo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub(crate) name: String,
    /// Its id, which Cargo's messages name it by.
    pub(crate) id: String,
    /// Its program: its one binary target, or the one of its name.
    pub(crate) program: String,
}

/// The package that `metadata`, the output of `cargo metadata`, marks as
/// the demo.
///
/// # Errors
///
/// Why there is none: the text is not Cargo's metadata; no package, or
/// more than one, is marked; or the one marked has no `diagnostics`
/// feature, or no program to run.
pub(crate) fn marked(metadata: &str) -> Result<Package, String> {
    let value = json::parse(metadata, Limits::default())
        .map_err(|error| format!("Cargo's metadata cannot be read: {error}"))?;
    let packages = value
        .get("packages")
        .and_then(Value::as_array)
        .ok_or("Cargo's metadata lists no packages")?;
    let marked: Vec<&Value> = packages
        .iter()
        .filter(|package| {
            package
                .get("metadata")
                .and_then(|metadata| metadata.get("nadir"))
                .and_then(|nadir| nadir.get("demo"))
                .and_then(Value::as_bool)
                == Some(true)
        })
        .collect();
    let text = |package: &Value, key: &str| {
        package
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("a package in Cargo's metadata has no `{key}`"))
    };
    let package = match marked.as_slice() {
        [] => {
            return Err(
                "no package of the project is marked as its demo: add `demo = true` under \
                 `[package.metadata.nadir]` in the game's `Cargo.toml`"
                    .to_string(),
            );
        }
        [package] => *package,
        several => {
            let names: Vec<String> = several
                .iter()
                .map(|package| text(package, "name").unwrap_or_default())
                .collect();
            return Err(format!(
                "more than one package is marked as the demo: `{}`; mark one",
                names.join("`, `")
            ));
        }
    };
    let name = text(package, "name")?;
    let id = text(package, "id")?;
    let has_feature = package
        .get("features")
        .and_then(Value::as_object)
        .is_some_and(|features| features.iter().any(|(feature, _)| feature == FEATURE));
    if !has_feature {
        return Err(format!(
            "the demo, `{name}`, has no `{FEATURE}` feature: give it one that turns on \
             `nadir/diagnostics`"
        ));
    }
    let programs: Vec<&str> = package
        .get("targets")
        .and_then(Value::as_array)
        .unwrap_or_default()
        .iter()
        .filter(|target| {
            target
                .get("kind")
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")))
        })
        .filter_map(|target| target.get("name").and_then(Value::as_str))
        .collect();
    let program = match programs.as_slice() {
        [] => return Err(format!("the demo, `{name}`, has no program to run")),
        [program] => program.to_string(),
        several if several.contains(&name.as_str()) => name.clone(),
        several => {
            return Err(format!(
                "the demo, `{name}`, has several programs, `{}`, and none of its name",
                several.join("`, `")
            ));
        }
    };
    Ok(Package { name, id, program })
}

/// What a line of `cargo build --message-format json-render-diagnostics`
/// says, of the build of `package`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    /// The package's program was built, at this path.
    Program(PathBuf),
    /// The build finished: whether it succeeded.
    Finished(bool),
    /// Anything else: another crate built, a line that is not JSON.
    Other,
}

/// Reads `line`, one of Cargo's JSON messages, for the build of `package`.
pub(crate) fn message(line: &str, package: &Package) -> Message {
    let Ok(value) = json::parse(line, Limits::default()) else {
        return Message::Other;
    };
    match value.get("reason").and_then(Value::as_str) {
        Some("compiler-artifact") => {
            let ours = value.get("package_id").and_then(Value::as_str) == Some(&package.id);
            let target = value.get("target");
            let program = target
                .and_then(|target| target.get("name"))
                .and_then(Value::as_str)
                == Some(&package.program);
            let binary = target
                .and_then(|target| target.get("kind"))
                .and_then(Value::as_array)
                .is_some_and(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("bin")));
            match value.get("executable").and_then(Value::as_str) {
                Some(executable) if ours && program && binary => {
                    Message::Program(PathBuf::from(executable))
                }
                _ => Message::Other,
            }
        }
        Some("build-finished") => {
            Message::Finished(value.get("success").and_then(Value::as_bool) == Some(true))
        }
        _ => Message::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// `cargo metadata`'s output for `packages`, each a package's JSON.
    fn metadata(packages: &[&str]) -> String {
        format!(
            r#"{{"packages":[{}],"workspace_members":[],"version":1}}"#,
            packages.join(",")
        )
    }

    /// A package's JSON: its name, its `nadir` metadata, its features and
    /// its targets, each a name and its kinds.
    fn package(name: &str, nadir: &str, features: &str, targets: &[(&str, &str)]) -> String {
        let targets: Vec<String> = targets
            .iter()
            .map(|(target, kind)| format!(r#"{{"name":"{target}","kind":["{kind}"]}}"#))
            .collect();
        format!(
            r#"{{"name":"{name}","id":"path+file:///games/{name}#0.5.0","features":{{{features}}},"targets":[{}],"metadata":{nadir}}}"#,
            targets.join(",")
        )
    }

    const MARKED: &str = r#"{"nadir":{"demo":true}}"#;
    const FEATURE: &str = r#""diagnostics":["nadir/diagnostics"]"#;

    #[test]
    fn the_package_marked_is_the_demo() {
        let tool = package("tool", "null", "", &[("tool", "bin")]);
        let game = package("cave", MARKED, FEATURE, &[("cave", "lib"), ("cave", "bin")]);
        let marked = marked(&metadata(&[&tool, &game])).expect("marked");
        assert_eq!(
            marked,
            Package {
                name: "cave".to_string(),
                id: "path+file:///games/cave#0.5.0".to_string(),
                program: "cave".to_string(),
            }
        );
        assert_eq!(
            build_arguments(&marked),
            [
                "build",
                "-p",
                "cave",
                "--bin",
                "cave",
                "--release",
                "--features",
                "diagnostics",
                "--message-format",
                "json-render-diagnostics"
            ]
        );
    }

    #[test]
    fn a_demo_s_one_program_need_not_have_its_name_but_one_of_several_must() {
        let one = package("cave", MARKED, FEATURE, &[("play", "bin")]);
        assert_eq!(
            marked(&metadata(&[&one])).map(|p| p.program),
            Ok("play".to_string())
        );
        let named = package("cave", MARKED, FEATURE, &[("edit", "bin"), ("cave", "bin")]);
        assert_eq!(
            marked(&metadata(&[&named])).map(|p| p.program),
            Ok("cave".to_string())
        );
        let unnamed = package("cave", MARKED, FEATURE, &[("edit", "bin"), ("play", "bin")]);
        assert_eq!(
            marked(&metadata(&[&unnamed])),
            Err(
                "the demo, `cave`, has several programs, `edit`, `play`, and none of its name"
                    .to_string()
            )
        );
        let none = package("cave", MARKED, FEATURE, &[("cave", "lib")]);
        assert_eq!(
            marked(&metadata(&[&none])),
            Err("the demo, `cave`, has no program to run".to_string())
        );
    }

    #[test]
    fn no_package_marked_or_several_is_refused() {
        let plain = package(
            "cave",
            r#"{"nadir":{"demo":false}}"#,
            FEATURE,
            &[("cave", "bin")],
        );
        assert_eq!(
            marked(&metadata(&[&plain])),
            Err(
                "no package of the project is marked as its demo: add `demo = true` under \
                 `[package.metadata.nadir]` in the game's `Cargo.toml`"
                    .to_string()
            )
        );
        // A string is not `true`.
        let text = package(
            "cave",
            r#"{"nadir":{"demo":"true"}}"#,
            FEATURE,
            &[("cave", "bin")],
        );
        assert!(marked(&metadata(&[&text])).is_err());
        let a = package("a", MARKED, FEATURE, &[("a", "bin")]);
        let b = package("b", MARKED, FEATURE, &[("b", "bin")]);
        assert_eq!(
            marked(&metadata(&[&a, &b])),
            Err("more than one package is marked as the demo: `a`, `b`; mark one".to_string())
        );
    }

    #[test]
    fn a_demo_without_the_diagnostics_feature_is_refused() {
        let game = package("cave", MARKED, r#""dev":[]"#, &[("cave", "bin")]);
        assert_eq!(
            marked(&metadata(&[&game])),
            Err(
                "the demo, `cave`, has no `diagnostics` feature: give it one that turns on \
                 `nadir/diagnostics`"
                    .to_string()
            )
        );
    }

    #[test]
    fn text_that_is_not_cargo_s_metadata_is_refused() {
        assert!(
            marked("warning: not JSON")
                .is_err_and(|why| why.starts_with("Cargo's metadata cannot be read: "))
        );
        assert_eq!(
            marked(r#"{"version":1}"#),
            Err("Cargo's metadata lists no packages".to_string())
        );
        let nameless = r#"{"packages":[{"metadata":{"nadir":{"demo":true}}}]}"#;
        assert_eq!(
            marked(nameless),
            Err("a package in Cargo's metadata has no `name`".to_string())
        );
    }

    fn cave() -> Package {
        Package {
            name: "cave".to_string(),
            id: "path+file:///games/cave#0.5.0".to_string(),
            program: "cave".to_string(),
        }
    }

    /// A `compiler-artifact` message of `id`'s target `name` of `kind`.
    fn artifact(id: &str, name: &str, kind: &str, executable: &str) -> String {
        format!(
            r#"{{"reason":"compiler-artifact","package_id":"{id}","target":{{"name":"{name}","kind":["{kind}"]}},"executable":{executable}}}"#
        )
    }

    #[test]
    fn the_build_s_messages_name_the_program_and_the_end() {
        let id = "path+file:///games/cave#0.5.0";
        assert_eq!(
            message(
                &artifact(id, "cave", "bin", r#""/games/target/release/cave""#),
                &cave()
            ),
            Message::Program(PathBuf::from("/games/target/release/cave"))
        );
        // Another package's program, the package's library, another of
        // its programs, and an artifact with no program.
        for other in [
            artifact("path+file:///other#1.0.0", "cave", "bin", r#""/x/cave""#),
            artifact(id, "cave", "lib", "null"),
            artifact(id, "edit", "bin", r#""/x/edit""#),
            artifact(id, "cave", "bin", "null"),
        ] {
            assert_eq!(message(&other, &cave()), Message::Other, "{other}");
        }
        assert_eq!(
            message(r#"{"reason":"build-finished","success":true}"#, &cave()),
            Message::Finished(true)
        );
        assert_eq!(
            message(r#"{"reason":"build-finished","success":false}"#, &cave()),
            Message::Finished(false)
        );
        assert_eq!(
            message(r#"{"reason":"build-finished"}"#, &cave()),
            Message::Finished(false)
        );
        assert_eq!(message("   Compiling cave", &cave()), Message::Other);
        assert_eq!(
            message(r#"{"reason":"build-script-executed"}"#, &cave()),
            Message::Other
        );
    }

    #[test]
    fn a_project_with_a_manifest_is_built_and_one_without_runs_the_shipped_demo() {
        let root = env::temp_dir().join(format!("nadir-studio-program-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("a folder");
        let shipped = root.join("nadir-demo");
        assert_eq!(
            source(&root, Some(shipped.clone())),
            Err(
                "the project has no `Cargo.toml` to build its demo from, and no `nadir-demo` is \
                 beside the studio"
                    .to_string()
            )
        );
        assert!(source(&root, None).is_err());
        fs::write(&shipped, "").expect("written");
        assert_eq!(
            source(&root, Some(shipped.clone())),
            Ok(Source::Program(shipped.clone()))
        );
        fs::write(root.join("Cargo.toml"), "").expect("written");
        assert_eq!(source(&root, Some(shipped)), Ok(Source::Cargo));
        fs::remove_dir_all(&root).expect("removed");
    }

    #[test]
    fn the_shipped_demo_is_beside_the_studio_s_program() {
        let exe = env::current_exe().expect("the tests' program");
        let name = format!("nadir-demo{}", env::consts::EXE_SUFFIX);
        assert_eq!(shipped(), exe.parent().map(|folder| folder.join(name)));
    }
}
