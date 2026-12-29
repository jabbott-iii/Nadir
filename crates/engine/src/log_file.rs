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

//! The log file, in the game's logs folder, and the threads that write the
//! log while the game runs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use nadir_core::log::{self, FileConfig, Writer, info, warn};
use nadir_platform::{PlatformError, user_dirs};

/// The log file's name.
const FILE_NAME: &str = "nadir.log";

/// Each run starts a new file, and the files of the three runs before it
/// are kept as `nadir.log.1` to `nadir.log.3`. A run that writes more than
/// 4 MiB goes on in a new file, which also moves the older ones along.
const ROTATION: FileConfig = FileConfig {
    max_bytes: 4 * 1024 * 1024,
    keep: 3,
    rotate_on_open: true,
};

/// Starts writing the log to [`FILE_NAME`] in the logs folder of `game`,
/// made by `studio`. If that fails, the game goes on with no log file, after
/// a warning that says why.
///
/// While the [`Writer`] it returns lives, threads write the log, so that a
/// busy disk holds up no frame that logs. If they cannot start, after a
/// warning too, there is none, and each log call writes its own record.
#[must_use = "the threads write the log only while the writer lives"]
pub(crate) fn start(studio: &str, game: &str) -> Option<Writer> {
    start_in(user_dirs(studio, game).map(|dirs| dirs.logs))
}

/// [`start`], in the folder `logs`, or with no log file if there is none.
fn start_in(logs: Result<PathBuf, PlatformError>) -> Option<Writer> {
    match logs {
        Ok(logs) => match open_in(&logs) {
            Ok(path) => info!("logging to {}", path.display()),
            Err(error) => warn!(
                "no log file: could not open one in {}: {error}",
                logs.display()
            ),
        },
        Err(error) => warn!("no log file: {error}"),
    }
    // Without a file too: the standard error can be one on a busy disk.
    match Writer::start() {
        Ok(writer) => Some(writer),
        Err(error) => {
            warn!("a busy disk can hold up the game as it logs: no thread for the log: {error}");
            None
        }
    }
}

/// Creates `dir` if it does not exist, and starts writing the log to
/// [`FILE_NAME`] in it. Returns the file's path.
fn open_in(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE_NAME);
    log::open_file(&path, ROTATION)?;
    Ok(path)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::env;
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::process::{self, Child, Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::regular_file::tests::make_fifo;

    /// Set in a child process, which runs one of these tests alone, since
    /// the logger is the whole process's: the logs folder.
    const CHILD: &str = "NADIR_LOG_TEST_FOLDER";

    /// How many lines [`log_lines`] logs: about 230 KB, more than a pipe
    /// holds.
    const LINES: usize = 3000;

    /// How long a child process may take to log them.
    const PATIENCE: Duration = Duration::from_secs(30);

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    }

    /// An empty folder for the test `name`.
    fn test_folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("nadir-engine-log-{name}-{}", process::id()));
        // Left by a run that failed.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("make the test folder");
        folder
    }

    /// [`start_in`] the folder `logs`, as [`App::run`](crate::App::run) does.
    pub(crate) fn start_in_folder(logs: &Path) -> Option<Writer> {
        start_in(Ok(logs.to_path_buf()))
    }

    pub(crate) fn log_lines() {
        for number in 0..LINES {
            info!("the child's line {number}");
        }
    }

    /// Whether `text` has the lines that [`log_lines`] logs, each whole, and
    /// in their order, `times` over.
    pub(crate) fn has_the_lines(text: &str, times: usize) -> bool {
        let numbers = text
            .lines()
            .filter_map(|line| line.split_once("the child's line "))
            .map(|(_, number)| number.parse().ok());
        numbers.eq((0..times).flat_map(|_| (0..LINES).map(Some)))
    }

    /// Waits until `child` has made the file at `path`, or has ended. If it
    /// takes too long, this ends it, and the test fails.
    pub(crate) fn wait_for(path: &Path, child: &mut Child) {
        let start = Instant::now();
        while !path.exists() && child.try_wait().expect("the child's state").is_none() {
            if start.elapsed() > PATIENCE {
                child.kill().expect("end the child");
                child.wait().expect("the child ended");
                panic!("no {} after {PATIENCE:?}", path.display());
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// A child process that runs `test`, one of this module's, alone, with
    /// [`CHILD`] set to `folder`.
    fn child(test: &str, folder: &Path) -> Command {
        let mut child = Command::new(env::current_exe().expect("the test binary"));
        child
            .arg(format!("log_file::tests::{test}"))
            .args(["--exact", "--nocapture", "--test-threads", "1"])
            .env(CHILD, folder)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        child
    }

    /// The child process ends as soon as the log's writer is dropped, as a
    /// game's does after [`App::run`](crate::App::run).
    #[test]
    fn the_log_file_has_every_line_of_a_run_that_ended() {
        if let Some(folder) = env::var_os(CHILD) {
            log::set_stderr(false);
            let log = start_in_folder(Path::new(&folder));
            log_lines();
            drop(log);
            process::exit(0);
        }
        let folder = test_folder("end");
        let output = child("the_log_file_has_every_line_of_a_run_that_ended", &folder)
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let log = read(&folder.join(FILE_NAME));
        assert!(has_the_lines(&log, 1), "{log}");
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// The log file is a full pipe that nothing reads, which holds up
    /// whoever writes it, as a busy disk does for a while.
    #[test]
    fn no_log_call_waits_for_a_log_file_that_takes_nothing() {
        if let Some(folder) = env::var_os(CHILD) {
            let folder = Path::new(&folder);
            log::set_stderr(false);
            let _log = start_in_folder(folder);
            log_lines();
            fs::write(folder.join("logged"), "").expect("say that the calls returned");
            return;
        }
        let folder = test_folder("stuck");
        let pipe = folder.join(FILE_NAME);
        if make_fifo(&pipe) {
            // Both ends, so that neither process waits for the other to open
            // the pipe.
            let both = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&pipe)
                .expect("open the pipe");
            let test = "no_log_call_waits_for_a_log_file_that_takes_nothing";
            let mut child = child(test, &folder).spawn().expect("run the child");
            wait_for(&folder.join("logged"), &mut child);

            // The pipe takes the rest once it is read, up to the child's end.
            let mut pipe = File::open(&pipe).expect("open the pipe to read it");
            drop(both);
            let mut log = String::new();
            pipe.read_to_string(&mut log).expect("read the log");
            let output = child.wait_with_output().expect("the child ended");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{stderr}");
            assert!(has_the_lines(&log, 1), "{log}");
        }
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    // The logger belongs to the whole process, so this is the only test in
    // the crate that opens a log file.
    #[test]
    fn the_log_file_is_created_with_its_folder_and_keeps_the_last_three_runs() {
        let root = env::temp_dir().join(format!("nadir-engine-log-{}", process::id()));
        let dir = root.join("Studio").join("Game");
        log::set_stderr(false);
        for run in 1..=5 {
            let path = open_in(&dir).expect("open the log file");
            assert_eq!(path, dir.join("nadir.log"));
            info!("written by run {run}");
        }
        log::close_file();
        log::set_stderr(true);

        let mut names: Vec<String> = fs::read_dir(&dir)
            .expect("list the log folder")
            .map(|entry| {
                let entry = entry.expect("read a folder entry");
                entry.file_name().to_string_lossy().into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["nadir.log", "nadir.log.1", "nadir.log.2", "nadir.log.3"]
        );
        for (name, run) in [
            ("nadir.log", 5),
            ("nadir.log.1", 4),
            ("nadir.log.2", 3),
            ("nadir.log.3", 2),
        ] {
            let text = read(&dir.join(name));
            assert!(
                text.contains(&format!("written by run {run}")),
                "{name}: {text}"
            );
            assert_eq!(text.matches("written by run").count(), 1, "{name}: {text}");
        }

        fs::remove_dir_all(&root).expect("remove the test folder");
    }
}
