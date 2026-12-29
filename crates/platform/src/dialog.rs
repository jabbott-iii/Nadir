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

//! Telling the player about an error that stops the game.

use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use nadir_core::log;

/// How long a dialog waits for the thread that may write the log to stderr
/// ([`log::Writer`]), so that its line comes after what was logged before
/// it: only for the order, so not for long.
const ORDER_WAIT: Duration = Duration::from_secs(5);

/// Tells the player about an error that stops the game, such as a window
/// that will not open. `title` names the game, and `message` says what went
/// wrong.
///
/// The message goes to stderr, as one line: `<title>: <message>`. On Linux
/// that is all: the game never starts another program, such as `zenity`, to
/// show it. On Windows a message box shows it as well, and on macOS an alert
/// (from the main thread only); this returns when the player closes it.
///
/// The line comes after what was logged before it. Where threads write the
/// log ([`Writer`](nadir_core::log::Writer)), this waits for them first, for
/// up to 5 s.
pub fn show_error_dialog(title: &str, message: &str) {
    print_error(title, message);
    #[cfg(target_os = "macos")]
    crate::macos::alert(title, message);
    #[cfg(target_os = "windows")]
    crate::windows::message_box(title, message);
}

/// Tells the player about an error, as [`show_error_dialog`] does, and
/// offers to open `folder`, which holds what the message names, such as
/// the crash reports.
///
/// The message goes to stderr, as one line, on every system.
///
/// - On Windows, the message box asks `Open <folder>?` under the message,
///   with Yes and No; Yes opens the folder in File Explorer, and a folder
///   that does not open is logged as a warning. This returns when the
///   player answers.
/// - On macOS, the alert of [`show_error_dialog`] shows the message, until
///   roadmap M1.6 offers the folder there.
/// - On Linux, the line on stderr is all, as for [`show_error_dialog`]: the
///   game starts no other program to open a folder.
pub fn show_error_dialog_with_folder(title: &str, message: &str, folder: &Path) {
    #[cfg(target_os = "windows")]
    {
        print_error(title, message);
        crate::windows::message_box_with_folder(title, message, folder);
    }
    #[cfg(not(target_os = "windows"))]
    {
        // Only Windows offers to open the folder, for now.
        let _ = folder;
        show_error_dialog(title, message);
    }
}

/// Writes the error to stderr, after what was logged before it.
fn print_error(title: &str, message: &str) {
    log::flush(ORDER_WAIT);
    // There is nowhere left to report a failure to write to stderr.
    let _ = write_error(&mut io::stderr().lock(), title, message);
}

/// Writes the error as one line of text.
fn write_error(out: &mut impl Write, title: &str, message: &str) -> io::Result<()> {
    writeln!(out, "{title}: {message}")
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "windows"))]
    use std::{
        env, fs,
        process::{self, Command, Stdio},
        thread,
        time::Instant,
    };

    #[cfg(not(target_os = "windows"))]
    use nadir_core::log::info;

    use super::*;

    /// Set in the child process of
    /// [`the_message_comes_after_what_was_logged_before_it`]: the folder of
    /// the file it makes once it has logged.
    #[cfg(not(target_os = "windows"))]
    const CHILD: &str = "NADIR_PLATFORM_DIALOG_TEST_FOLDER";

    /// The child logs more than a pipe holds, about 200 KB, so the thread
    /// that writes stderr is stuck until this process reads it. Not on
    /// Windows, whose message box would wait for a click.
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn the_message_comes_after_what_was_logged_before_it() {
        const LINES: usize = 3000;
        const PATIENCE: Duration = Duration::from_secs(30);
        if let Some(folder) = env::var_os(CHILD) {
            let _writer = log::Writer::start().expect("start the log's threads");
            for number in 0..LINES {
                info!("the child's line {number}");
            }
            fs::write(Path::new(&folder).join("logged"), "").expect("say that it logged");
            // On macOS, the alert would wait for a click too, and only the
            // main thread shows it: so this is another, whatever thread the
            // test runs on.
            thread::scope(|scope| {
                scope.spawn(|| show_error_dialog("Test", "an error after the lines"));
            });
            return;
        }
        let folder = env::temp_dir().join(format!("nadir-platform-dialog-{}", process::id()));
        fs::create_dir_all(&folder).expect("make the test folder");
        let test = "dialog::tests::the_message_comes_after_what_was_logged_before_it";
        let mut child = Command::new(env::current_exe().expect("the test binary"))
            .args([test, "--exact", "--nocapture", "--test-threads", "1"])
            .env(CHILD, &folder)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run the child");
        let start = Instant::now();
        while !folder.join("logged").exists()
            && child.try_wait().expect("the child's state").is_none()
        {
            if start.elapsed() > PATIENCE {
                child.kill().expect("end the child");
                child.wait().expect("the child ended");
                panic!("the child had not logged in {PATIENCE:?}");
            }
            thread::sleep(Duration::from_millis(5));
        }
        let output = child.wait_with_output().expect("read the child's stderr");
        fs::remove_dir_all(&folder).expect("remove the test folder");

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        let lines: Vec<&str> = stderr.lines().collect();
        let (message, logged) = lines.split_last().expect("the child's lines");
        assert_eq!(*message, "Test: an error after the lines");
        assert_eq!(logged.len(), LINES);
        for (number, line) in logged.iter().enumerate() {
            let ends = format!(": the child's line {number}");
            assert!(line.ends_with(&ends), "{line}, not {ends}");
        }
    }

    #[test]
    fn the_message_follows_the_title_on_one_line() {
        let mut out = Vec::new();
        write_error(&mut out, "Sandbox", "could not open the window").expect("write to a Vec");
        assert_eq!(out, b"Sandbox: could not open the window\n");
    }
}
