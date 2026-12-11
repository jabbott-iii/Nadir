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

//! Where assets are read from.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use nadir_codec::{Limits, kpak};

use crate::{AssetError, AssetPath};

/// Where an [`AssetServer`](crate::AssetServer) reads its files: loose
/// files under a directory ([`LooseSource`]), or a pack file
/// ([`PackSource`]).
///
/// The server's workers call it, from several threads at once.
pub trait Source: Send + Sync {
    /// The bytes of the file at `path`.
    ///
    /// # Errors
    ///
    /// [`AssetError::NotFound`] if the source has no such file,
    /// [`AssetError::Read`] if it cannot be read, and
    /// [`AssetError::Decode`] if its bytes are damaged, as a pack's entry
    /// can be ([`PackSource`]).
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError>;

    /// When the file at `path` last changed, if the source can tell, for
    /// hot reload: the server's watcher asks it
    /// ([`AssetServer::start_watcher`](crate::AssetServer::start_watcher)).
    /// Loose files can; a pack cannot. `None` by default.
    fn modified(&self, path: &AssetPath) -> Option<SystemTime> {
        let _ = path;
        None
    }
}

/// Reads loose files under a root directory: the cooked assets in
/// `target/cooked/` during development, say.
///
/// An asset path is lowercase, so on a system whose file names keep their
/// case (Linux), only a lowercase file name is found.
///
/// It reads regular files alone, each up to [`Limits::default`]'s
/// `max_decoded_bytes` (256 MiB), the most a pack's entry may store
/// ([`PackSource`]): a directory, a FIFO (a named pipe, whose opening waits
/// for a writer), a socket or a device in a file's place is refused before
/// it is opened, and a larger file before it is read.
#[derive(Clone, Debug)]
pub struct LooseSource {
    root: PathBuf,
}

impl LooseSource {
    /// A source of the files under `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The directory it reads under.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// [`AssetError::NotFound`] for a file that is not there, and
/// [`AssetError::Read`] for any other failure.
fn read_error(error: io::Error) -> AssetError {
    match error.kind() {
        io::ErrorKind::NotFound => AssetError::NotFound,
        kind => AssetError::Read(kind),
    }
}

/// The most bytes a loose file may hold: the most a pack's entry may store,
/// [`Limits::default`]'s `max_decoded_bytes`.
fn max_loose_bytes() -> u64 {
    // A `usize` fits in a `u64` on every target the engine builds for.
    u64::try_from(Limits::default().max_decoded_bytes).unwrap_or(u64::MAX)
}

/// The regular file at `path`, opened for reading, with its metadata.
///
/// A path that is not a regular file is refused before it is opened: a
/// directory as [`io::ErrorKind::IsADirectory`], anything else (a FIFO, a
/// socket, a device) as [`io::ErrorKind::InvalidInput`]. Opening a FIFO
/// waits for a writer, and a device such as `/dev/zero` never ends. What was
/// opened is checked again, in case another program put something else
/// there in between.
fn open_regular(path: &Path) -> Result<(File, fs::Metadata), AssetError> {
    let not_a_file = |metadata: &fs::Metadata| {
        if metadata.is_dir() {
            Some(AssetError::Read(io::ErrorKind::IsADirectory))
        } else if metadata.is_file() {
            None
        } else {
            Some(AssetError::Read(io::ErrorKind::InvalidInput))
        }
    };
    if let Some(error) = not_a_file(&fs::metadata(path).map_err(read_error)?) {
        return Err(error);
    }
    let file = File::open(path).map_err(read_error)?;
    // What was opened, which another program may have put there since.
    let metadata = file.metadata().map_err(read_error)?;
    if let Some(error) = not_a_file(&metadata) {
        return Err(error);
    }
    Ok((file, metadata))
}

/// The bytes of the regular file at `path`, of at most `max_bytes`.
///
/// A path that is not a regular file is refused before it is opened, as
/// [`open_regular`] says. A file longer than `max_bytes` is
/// [`io::ErrorKind::FileTooLarge`], before it is read, or as soon as more
/// than `max_bytes` were read of one that grew.
fn read_regular(path: &Path, max_bytes: u64) -> Result<Vec<u8>, AssetError> {
    let too_large = AssetError::Read(io::ErrorKind::FileTooLarge);
    let (file, metadata) = open_regular(path)?;
    if metadata.len() > max_bytes {
        return Err(too_large);
    }
    // At most `max_bytes`, which the length was checked against.
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    // One byte more than the most it may hold, in case it grew since.
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() > usize::try_from(max_bytes).unwrap_or(usize::MAX) {
        return Err(too_large);
    }
    Ok(bytes)
}

impl Source for LooseSource {
    /// Reads `root/path`, if it is a regular file of at most 256 MiB
    /// ([`LooseSource`]).
    ///
    /// # Errors
    ///
    /// [`AssetError::NotFound`] if there is nothing there;
    /// [`AssetError::Read`] if it cannot be read, with
    /// [`io::ErrorKind::IsADirectory`] for a directory,
    /// [`io::ErrorKind::InvalidInput`] for anything else that is not a
    /// regular file (a FIFO, a socket, a device), and
    /// [`io::ErrorKind::FileTooLarge`] for a file larger than 256 MiB.
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        read_regular(&self.root.join(path.as_str()), max_loose_bytes())
    }

    fn modified(&self, path: &AssetPath) -> Option<SystemTime> {
        fs::metadata(self.root.join(path.as_str()))
            .and_then(|metadata| metadata.modified())
            .ok()
    }
}

/// Reads a pack file, `game.kpak`, as the cook writes it (ADR-0041): each
/// file found by a binary search of the pack's table of contents
/// ([`nadir_codec::kpak`]), and its bytes checked against their CRC-32
/// each time it is read, before they are decompressed.
///
/// Opening it reads the header and the table of contents, within the
/// game's [`Limits`], and keeps the file open. A read seeks to its entry
/// and reads its bytes alone: the workers take turns at the file, and
/// check and decompress what they read at once. A pack cannot say when a
/// file changed, so [`Source::modified`] is `None`.
#[derive(Debug)]
pub struct PackSource {
    path: PathBuf,
    file: Mutex<File>,
    toc: kpak::Toc,
}

impl PackSource {
    /// The pack's name among a game's cooked files, which the cook writes.
    pub const FILE_NAME: &'static str = "game.kpak";

    /// Opens the pack at `path`, and reads its header and its table of
    /// contents.
    ///
    /// It opens a regular file alone: a directory, a FIFO (a named pipe,
    /// whose opening waits for a writer), a socket or a device at `path` is
    /// refused before it is opened.
    ///
    /// # Errors
    ///
    /// [`AssetError::NotFound`] if there is nothing at `path`;
    /// [`AssetError::Read`] if it cannot be read, with
    /// [`io::ErrorKind::IsADirectory`] for a directory and
    /// [`io::ErrorKind::InvalidInput`] for anything else that is not a
    /// regular file (a FIFO, a socket, a device); [`AssetError::Decode`],
    /// with a [`CodecError::Kpak`](nadir_codec::CodecError::Kpak), if it is
    /// not a pack the game reads.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AssetError> {
        let path = path.into();
        let limits = Limits::default();
        let (mut file, metadata) = open_regular(&path)?;
        let size = metadata.len();
        // A file shorter than a header is the header's error.
        let mut start = Vec::with_capacity(kpak::HEADER_SIZE);
        (&mut file)
            .take(kpak::HEADER_SIZE as u64)
            .read_to_end(&mut start)
            .map_err(read_error)?;
        let header = kpak::header(&start, size, limits).map_err(AssetError::Decode)?;
        // The header checked the TOC's size against the limits.
        let mut bytes = vec![0; header.toc_size as usize];
        file.seek(SeekFrom::Start(header.toc_offset))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(read_error)?;
        let toc = kpak::toc(&header, &bytes, limits).map_err(AssetError::Decode)?;
        Ok(Self {
            path,
            file: Mutex::new(file),
            toc,
        })
    }

    /// The pack's file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// How many files it holds.
    pub fn len(&self) -> usize {
        self.toc.len()
    }

    /// Whether it holds no files.
    pub fn is_empty(&self) -> bool {
        self.toc.is_empty()
    }
}

impl Source for PackSource {
    /// Reads the file of `path` from the pack.
    ///
    /// # Errors
    ///
    /// [`AssetError::NotFound`] if the pack has no file of `path`;
    /// [`AssetError::Read`] if the pack cannot be read, as when it was cut
    /// short since it was opened; [`AssetError::Decode`] with a
    /// [`CodecError::Kpak`](nadir_codec::CodecError::Kpak) if the file's
    /// bytes are damaged (`kpak::ErrorKind::Damaged`, which names its path),
    /// or cannot be decompressed.
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        let index = self.toc.find(path.as_str()).ok_or(AssetError::NotFound)?;
        let entry = self.toc.entries()[index];
        // The TOC checked the stored size against the limits.
        let mut stored = vec![0; entry.stored_size as usize];
        {
            // A worker that panicked holding the file left it whole: each
            // read seeks first.
            let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
            file.seek(SeekFrom::Start(entry.offset))
                .and_then(|_| file.read_exact(&mut stored))
                .map_err(read_error)?;
        }
        self.toc
            .decode(index, &stored, Limits::default())
            .map_err(AssetError::Decode)
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    use nadir_codec::CodecError;
    use nadir_core::hash::{crc32, fnv1a64};

    use super::*;

    fn root(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nadir-assets-source-{test}-{}", std::process::id()));
        if dir.exists() {
            fs::remove_dir_all(&dir).expect("remove the previous run's directory");
        }
        fs::create_dir_all(dir.join("notes")).expect("create the test directory");
        dir
    }

    fn path(path: &str) -> AssetPath {
        AssetPath::new(path).expect("an asset path")
    }

    /// Makes a FIFO at `path` with the `mkfifo` command, and says whether
    /// one is there now: something that is not a regular file, a directory
    /// or a link. Linux and macOS have the command. Windows has no FIFOs in
    /// its file system, so there is nothing to check there: Git for
    /// Windows' `mkfifo`, which may be on the `PATH`, succeeds but writes a
    /// shortcut file, `<path>.lnk`, and leaves nothing at `path`.
    fn make_fifo(path: &Path) -> bool {
        Command::new("mkfifo")
            .arg(path)
            .status()
            .is_ok_and(|status| status.success())
            && fs::symlink_metadata(path).is_ok_and(|metadata| {
                let kind = metadata.file_type();
                !kind.is_file() && !kind.is_dir() && !kind.is_symlink()
            })
    }

    #[test]
    fn a_loose_source_reads_files_below_its_root() {
        let dir = root("read");
        fs::write(dir.join("notes/hello.txt"), "hello").expect("write a file");
        let source = LooseSource::new(&dir);
        assert_eq!(source.root(), dir);
        assert_eq!(source.read(&path("notes/hello.txt")), Ok(b"hello".to_vec()));
        assert_eq!(
            source.read(&path("notes/missing.txt")),
            Err(AssetError::NotFound)
        );
        assert!(matches!(
            source.read(&path("notes")),
            Err(AssetError::Read(_))
        ));
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_loose_source_refuses_a_directory_in_a_file_s_place() {
        let dir = root("directory");
        fs::create_dir_all(dir.join("notes/hello.txt")).expect("make a folder");
        let source = LooseSource::new(&dir);
        assert_eq!(
            source.read(&path("notes/hello.txt")),
            Err(AssetError::Read(io::ErrorKind::IsADirectory))
        );
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    /// A FIFO in a file's place is refused before it is opened: opening one
    /// for reading waits until a program opens it for writing. `make_fifo`
    /// makes it on Linux and macOS; on Windows, there is nothing to check.
    #[test]
    fn a_loose_source_refuses_a_fifo_without_waiting_for_a_writer() {
        let dir = root("fifo");
        let fifo = dir.join("notes/pipe.txt");
        if make_fifo(&fifo) {
            let source = LooseSource::new(&dir);
            let (send, receive) = mpsc::channel();
            thread::spawn(move || {
                // Fails only once the test gave up waiting.
                let _ = send.send(source.read(&path("notes/pipe.txt")));
            });
            match receive.recv_timeout(Duration::from_secs(10)) {
                Ok(read) => assert_eq!(read, Err(AssetError::Read(io::ErrorKind::InvalidInput))),
                Err(_) => {
                    // A writer lets the waiting read go, so that the thread
                    // ends with the test.
                    drop(fs::OpenOptions::new().write(true).open(&fifo));
                    panic!("the read waited for a writer");
                }
            }
        }
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_loose_source_refuses_a_file_larger_than_a_pack_s_entry_before_reading_it() {
        assert_eq!(max_loose_bytes(), 256 * 1024 * 1024);
        assert_eq!(
            max_loose_bytes(),
            u64::try_from(Limits::default().max_decoded_bytes).expect("a u64")
        );
        let dir = root("large");
        // A sparse file: its length is set, and none of it is written, so it
        // takes no room on the disk.
        File::create(dir.join("notes/large.txt"))
            .and_then(|file| file.set_len(max_loose_bytes() + 1))
            .expect("make a file one byte larger than the most");
        let source = LooseSource::new(&dir);
        // Its length, should it be read, rather than its 256 MiB.
        assert_eq!(
            source
                .read(&path("notes/large.txt"))
                .map(|bytes| bytes.len()),
            Err(AssetError::Read(io::ErrorKind::FileTooLarge))
        );
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_loose_file_may_hold_the_most_and_not_a_byte_more() {
        let dir = root("most");
        let file = |name: &str, len: usize| {
            let file = dir.join("notes").join(name);
            fs::write(&file, vec![7; len]).expect("write a file");
            file
        };
        assert_eq!(read_regular(&file("16.txt", 16), 16), Ok(vec![7; 16]));
        assert_eq!(
            read_regular(&file("17.txt", 17), 16),
            Err(AssetError::Read(io::ErrorKind::FileTooLarge))
        );
        assert_eq!(read_regular(&file("empty.txt", 0), 0), Ok(Vec::new()));
        assert_eq!(
            read_regular(&file("one.txt", 1), 0),
            Err(AssetError::Read(io::ErrorKind::FileTooLarge))
        );
        assert_eq!(
            read_regular(&dir.join("notes/missing.txt"), 16),
            Err(AssetError::NotFound)
        );
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_loose_source_says_when_a_file_changed() {
        let dir = root("modified");
        fs::write(dir.join("notes/hello.txt"), "hello").expect("write a file");
        let source = LooseSource::new(&dir);
        let written = fs::metadata(dir.join("notes/hello.txt"))
            .and_then(|metadata| metadata.modified())
            .expect("this system keeps modification times");
        assert_eq!(source.modified(&path("notes/hello.txt")), Some(written));
        assert_eq!(source.modified(&path("notes/missing.txt")), None);
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    /// A pack of `files`, each stored as it is, with its path, as the cook
    /// lays one out (ADR-0041).
    fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut bytes = vec![0; kpak::HEADER_SIZE];
        let mut entries = Vec::new();
        for (path, data) in files {
            bytes.resize(bytes.len().next_multiple_of(16), 0);
            entries.push((fnv1a64(path.as_bytes()), *path, bytes.len(), *data));
            bytes.extend_from_slice(data);
        }
        bytes.resize(bytes.len().next_multiple_of(16), 0);
        entries.sort_by_key(|entry| entry.0);
        let toc_offset = bytes.len();
        for (hash, _, offset, data) in &entries {
            bytes.extend_from_slice(&hash.to_le_bytes());
            bytes.extend_from_slice(&(*offset as u64).to_le_bytes());
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&[0; 4]);
            bytes.extend_from_slice(&crc32(data).to_le_bytes());
        }
        for (_, path, ..) in &entries {
            bytes.extend_from_slice(&(path.len() as u16).to_le_bytes());
            bytes.extend_from_slice(path.as_bytes());
        }
        let toc = bytes[toc_offset..].to_vec();
        let mut header = b"KPAK\x01\x00\x01\x00".to_vec();
        header.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        header.extend_from_slice(&(toc_offset as u64).to_le_bytes());
        header.extend_from_slice(&(toc.len() as u32).to_le_bytes());
        header.extend_from_slice(&crc32(&toc).to_le_bytes());
        header.extend_from_slice(&[0; 4]);
        bytes[..kpak::HEADER_SIZE].copy_from_slice(&header);
        bytes
    }

    const FILES: [(&str, &[u8]); 3] = [
        ("atlas/sprites_0.qoi", b"a page"),
        ("data/items.kbj", b"items"),
        ("levels/field.klvl", b"a level"),
    ];

    fn written(test: &str, bytes: &[u8]) -> PathBuf {
        let path = root(test).join(PackSource::FILE_NAME);
        fs::write(&path, bytes).expect("write the pack");
        path
    }

    #[test]
    fn a_pack_source_reads_the_files_of_its_pack_and_no_others() {
        let file = written("pack", &pack(&FILES));
        let source = PackSource::open(&file).expect("a pack");
        assert_eq!(source.path(), file);
        assert_eq!((source.len(), source.is_empty()), (3, false));
        for (name, bytes) in FILES {
            assert_eq!(source.read(&path(name)), Ok(bytes.to_vec()), "{name}");
        }
        assert_eq!(
            source.read(&path("data/missing.kbj")),
            Err(AssetError::NotFound)
        );
        assert_eq!(source.modified(&path("data/items.kbj")), None);
        let empty = written("pack_empty", &pack(&[]));
        assert!(PackSource::open(&empty).expect("a pack").is_empty());
        fs::remove_dir_all(file.parent().expect("a folder")).expect("remove the test directory");
        fs::remove_dir_all(empty.parent().expect("a folder")).expect("remove the test directory");
    }

    #[test]
    fn a_damaged_file_of_a_pack_is_an_error_naming_its_path() {
        let mut bytes = pack(&FILES);
        // `data/items.kbj`, the second file, is at 48.
        bytes[49] ^= 1;
        let file = written("pack_damaged", &bytes);
        let source = PackSource::open(&file).expect("a pack whose TOC is whole");
        let error = source.read(&path("data/items.kbj")).unwrap_err();
        assert!(
            matches!(
                &error,
                AssetError::Decode(CodecError::Kpak {
                    offset: 48,
                    kind: kpak::ErrorKind::Damaged { name: Some(name), .. },
                }) if name == "data/items.kbj"
            ),
            "{error:?}"
        );
        assert!(
            error.to_string().contains("`data/items.kbj` is damaged"),
            "{error}"
        );
        // The others are whole.
        assert_eq!(
            source.read(&path("levels/field.klvl")),
            Ok(b"a level".to_vec())
        );
        fs::remove_dir_all(file.parent().expect("a folder")).expect("remove the test directory");
    }

    #[test]
    fn opening_what_is_not_a_pack_says_why() {
        let dir = root("pack_not");
        assert_eq!(
            PackSource::open(dir.join("missing.kpak")).map(|_| ()),
            Err(AssetError::NotFound)
        );
        assert!(matches!(
            PackSource::open(dir.join("notes")),
            Err(AssetError::Read(_))
        ));
        fs::write(
            dir.join("text.kpak"),
            "not a pack, but long enough for a header",
        )
        .expect("write a file");
        assert!(matches!(
            PackSource::open(dir.join("text.kpak")),
            Err(AssetError::Decode(CodecError::Kpak {
                offset: 0,
                kind: kpak::ErrorKind::NotKpak,
            }))
        ));
        fs::write(dir.join("short.kpak"), "KPAK").expect("write a file");
        assert!(matches!(
            PackSource::open(dir.join("short.kpak")),
            Err(AssetError::Decode(CodecError::Kpak {
                offset: 4,
                kind: kpak::ErrorKind::UnexpectedEnd { .. },
            }))
        ));
        let mut bytes = pack(&FILES);
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        fs::write(dir.join("toc.kpak"), &bytes).expect("write a file");
        assert!(matches!(
            PackSource::open(dir.join("toc.kpak")),
            Err(AssetError::Decode(CodecError::Kpak {
                kind: kpak::ErrorKind::TocChecksum { .. },
                ..
            }))
        ));
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_directory_in_the_pack_s_place_is_refused() {
        let dir = root("pack_directory");
        fs::create_dir_all(dir.join(PackSource::FILE_NAME)).expect("make a folder");
        assert_eq!(
            PackSource::open(dir.join(PackSource::FILE_NAME)).map(|_| ()),
            Err(AssetError::Read(io::ErrorKind::IsADirectory))
        );
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    /// A FIFO in the pack's place is refused before it is opened, as a
    /// loose file's is ([`a_loose_source_refuses_a_fifo_without_waiting_for_a_writer`]).
    #[test]
    fn a_fifo_in_the_pack_s_place_is_refused_without_waiting_for_a_writer() {
        let dir = root("pack_fifo");
        let fifo = dir.join(PackSource::FILE_NAME);
        if make_fifo(&fifo) {
            let (send, receive) = mpsc::channel();
            let opened = fifo.clone();
            thread::spawn(move || {
                // Fails only once the test gave up waiting.
                let _ = send.send(PackSource::open(opened).map(|_| ()));
            });
            match receive.recv_timeout(Duration::from_secs(10)) {
                Ok(open) => assert_eq!(open, Err(AssetError::Read(io::ErrorKind::InvalidInput))),
                Err(_) => {
                    // A writer lets the waiting open go, so that the thread
                    // ends with the test.
                    drop(fs::OpenOptions::new().write(true).open(&fifo));
                    panic!("opening the pack waited for a writer");
                }
            }
        }
        fs::remove_dir_all(&dir).expect("remove the test directory");
    }

    #[test]
    fn a_pack_cut_short_after_it_was_opened_cannot_be_read() {
        let file = written("pack_cut", &pack(&FILES));
        let source = PackSource::open(&file).expect("a pack");
        let file_handle = fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .expect("open the pack to cut it");
        file_handle.set_len(40).expect("cut the pack short");
        assert_eq!(
            source.read(&path("data/items.kbj")),
            Err(AssetError::Read(io::ErrorKind::UnexpectedEof))
        );
        fs::remove_dir_all(file.parent().expect("a folder")).expect("remove the test directory");
    }

    #[test]
    fn workers_read_a_pack_at_once() {
        let file = written("pack_threads", &pack(&FILES));
        let source = Arc::new(PackSource::open(&file).expect("a pack"));
        let threads: Vec<_> = (0..4)
            .map(|worker| {
                let source = Arc::clone(&source);
                std::thread::spawn(move || {
                    for turn in 0..200 {
                        let (name, bytes) = FILES[(worker + turn) % FILES.len()];
                        assert_eq!(source.read(&path(name)), Ok(bytes.to_vec()));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("a worker that read every file");
        }
        fs::remove_dir_all(file.parent().expect("a folder")).expect("remove the test directory");
    }

    #[test]
    fn a_source_that_cannot_tell_says_nothing_changed() {
        struct Empty;
        impl Source for Empty {
            fn read(&self, _: &AssetPath) -> Result<Vec<u8>, AssetError> {
                Err(AssetError::NotFound)
            }
        }
        assert_eq!(Empty.modified(&path("hero.qoi")), None);
    }
}
