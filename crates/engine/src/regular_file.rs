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

//! Opening the engine's own files for reading only when they are regular
//! files: the settings file, the debug UI's places and the list of crash
//! reports not told of yet. Opening a FIFO (a named pipe) for reading waits
//! until a program opens it for writing, which would stop the game, and a
//! device such as `/dev/zero` never ends.

use std::fs::{self, File, Metadata};
use std::io;
use std::path::Path;

/// Opens the regular file at `path` for reading.
///
/// What is not a regular file is refused before it is opened: a folder as
/// [`io::ErrorKind::IsADirectory`], anything else (a FIFO, a socket, a
/// device) as [`io::ErrorKind::InvalidInput`]. What was opened is checked
/// again, in case another program put something else there in between.
/// Nothing at `path` is [`io::ErrorKind::NotFound`].
pub(crate) fn open(path: &Path) -> io::Result<File> {
    refuse_other_than_a_file(&fs::metadata(path)?)?;
    let file = File::open(path)?;
    refuse_other_than_a_file(&file.metadata()?)?;
    Ok(file)
}

/// An error if `metadata` is not a regular file's, as [`open`] says.
fn refuse_other_than_a_file(metadata: &Metadata) -> io::Result<()> {
    if metadata.is_file() {
        Ok(())
    } else if metadata.is_dir() {
        Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "it is a folder, not a file",
        ))
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "it is not a regular file",
        ))
    }
}

/// What the tests of the files that [`open`] reads share: a FIFO to read.
#[cfg(test)]
pub(crate) mod tests {
    use std::fs::OpenOptions;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    /// Makes a FIFO at `path` with the `mkfifo` command, and says whether
    /// one is there now: something that is not a regular file, a folder or
    /// a link. Linux and macOS have the command. Windows has no FIFOs in its
    /// file system, so there is nothing to check there: Git for Windows'
    /// `mkfifo`, which may be on the `PATH`, succeeds but writes a shortcut
    /// file, `<path>.lnk`, and leaves nothing at `path`.
    pub(crate) fn make_fifo(path: &Path) -> bool {
        Command::new("mkfifo")
            .arg(path)
            .status()
            .is_ok_and(|status| status.success())
            && fs::symlink_metadata(path).is_ok_and(|metadata| {
                let kind = metadata.file_type();
                !kind.is_file() && !kind.is_dir() && !kind.is_symlink()
            })
    }

    /// What `read` returns, run on a thread of its own, if it returns within
    /// 10 seconds. If it waits longer, as reading the FIFO `fifo` waits for
    /// a writer, the test fails, once a writer opened `fifo` to let the read
    /// go, so that the thread ends with the test.
    pub(crate) fn within_a_while<T: Send + 'static>(
        fifo: &Path,
        read: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            // Fails only once the test gave up waiting.
            let _ = send.send(read());
        });
        match receive.recv_timeout(Duration::from_secs(10)) {
            Ok(read) => read,
            Err(_) => {
                drop(OpenOptions::new().write(true).open(fifo));
                panic!("the read of {} waited for a writer", fifo.display());
            }
        }
    }

    fn folder(test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "nadir-engine-regular-file-{test}-{}",
            std::process::id()
        ));
        // Left by a run that failed.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("make the test folder");
        folder
    }

    #[test]
    fn a_regular_file_opens_and_nothing_there_is_not_found() {
        let folder = folder("file");
        let path = folder.join("file.txt");
        let error = open(&path).expect_err("nothing there");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        fs::write(&path, "text").expect("write the file");
        let mut text = String::new();
        io::Read::read_to_string(&mut open(&path).expect("a file"), &mut text)
            .expect("read the file");
        assert_eq!(text, "text");
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    #[test]
    fn a_folder_is_refused_as_a_folder() {
        let folder = folder("folder");
        let error = open(&folder).expect_err("a folder");
        assert_eq!(error.kind(), io::ErrorKind::IsADirectory);
        assert_eq!(error.to_string(), "it is a folder, not a file");
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    #[test]
    fn a_fifo_is_refused_without_waiting_for_a_writer() {
        let folder = folder("fifo");
        let fifo = folder.join("pipe.txt");
        if make_fifo(&fifo) {
            let opened = fifo.clone();
            let error = within_a_while(&fifo, move || open(&opened).map(|_| ()))
                .expect_err("not a regular file");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(error.to_string(), "it is not a regular file");
        }
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }
}
