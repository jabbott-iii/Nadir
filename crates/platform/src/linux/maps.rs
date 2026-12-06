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

//! Where the program's own file is loaded, from the kernel's list of the
//! process's memory mappings (`/proc/self/maps`, `proc_pid_maps(5)`).

use std::fs::File;
use std::io::Read;

/// The kernel's list of this process's mappings, one a line.
const MAPS: &str = "/proc/self/maps";

/// The most read of [`MAPS`]: a line is about 100 bytes, and a process has
/// at most 65,530 mappings unless `vm.max_map_count` is raised, so some
/// 7 MB at the very most.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// The address at which the file that holds this code starts in memory, as
/// [`crate::program_load_address`] documents, or `None` if [`MAPS`] cannot
/// be read or does not say.
pub(crate) fn program_load_address() -> Option<usize> {
    let mut bytes = Vec::new();
    File::open(MAPS)
        .ok()?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    // This function's own code is in the program's file.
    let code = program_load_address as fn() -> Option<usize> as usize;
    load_address(&String::from_utf8_lossy(&bytes), code)
}

/// One line of [`MAPS`]: `start-end perms offset device inode path`, the
/// addresses and the offset in hexadecimal.
#[derive(Debug, PartialEq, Eq)]
struct Mapping<'a> {
    /// The first address mapped.
    start: usize,
    /// One past the last address mapped.
    end: usize,
    /// Where in the file the mapping starts.
    offset: u64,
    /// The file's device, as `major:minor`.
    device: &'a str,
    /// The file's inode: 0 for memory that no file backs.
    inode: u64,
}

impl<'a> Mapping<'a> {
    /// Reads a line of [`MAPS`], or `None` if it is not one. The path, last,
    /// is not read: the device and the inode name the file, whatever its
    /// path holds (spaces, or ` (deleted)` once the file is replaced).
    fn parse(line: &'a str) -> Option<Self> {
        let mut fields = line.split_ascii_whitespace();
        let (start, end) = fields.next()?.split_once('-')?;
        let _permissions = fields.next()?;
        let offset = fields.next()?;
        let device = fields.next()?;
        let inode = fields.next()?;
        Some(Self {
            start: usize::from_str_radix(start, 16).ok()?,
            end: usize::from_str_radix(end, 16).ok()?,
            offset: u64::from_str_radix(offset, 16).ok()?,
            device,
            inode: inode.parse().ok()?,
        })
    }

    /// Whether `other` maps the same file.
    fn same_file(&self, other: &Self) -> bool {
        self.device == other.device && self.inode == other.inode
    }
}

/// The load address of the file mapped at `code` in `maps`: the start of
/// that file's mapping of offset 0, the last such at or below `code`. The
/// last, because a program can map its own file again, read-only, as std's
/// backtraces do to read the program's symbols; such a mapping is never
/// between the program's start and its code. `None` if no file is mapped
/// at `code`, or none of its mappings below `code` starts at offset 0.
fn load_address(maps: &str, code: usize) -> Option<usize> {
    let mappings = || maps.lines().filter_map(Mapping::parse);
    let holder = mappings().find(|mapping| mapping.start <= code && code < mapping.end)?;
    if holder.inode == 0 {
        return None;
    }
    mappings()
        .filter(|mapping| {
            mapping.same_file(&holder) && mapping.offset == 0 && mapping.start <= code
        })
        .map(|mapping| mapping.start)
        .max()
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    /// A program's mappings, as a stripped release build had them, with a
    /// second, read-only mapping of the file above (std's, to read its
    /// symbols), its heap, a library and the stack.
    const MAPS_TEXT: &str = "\
5e48d247c000-5e48d2491000 r--p 00000000 fc:01 26090620                   /opt/my game/sandbox
5e48d2491000-5e48d24d1000 r-xp 00014000 fc:01 26090620                   /opt/my game/sandbox
5e48d24d1000-5e48d24d4000 r--p 00053000 fc:01 26090620                   /opt/my game/sandbox
5e48d24d4000-5e48d24d6000 rw-p 00055000 fc:01 26090620                   /opt/my game/sandbox
5e48d24d6000-5e48d24d7000 rw-p 00000000 00:00 0
5e48f0a1e000-5e48f0a3f000 rw-p 00000000 00:00 0                          [heap]
7ddeb1b7c000-7ddeb1bee000 r--p 00000000 fc:01 26090620                   /opt/my game/sandbox
7ddeb1c00000-7ddeb1c28000 r--p 00000000 fc:01 1179741                    /usr/lib/x86_64-linux-gnu/libc.so.6
7ddeb1c28000-7ddeb1dbd000 r-xp 00028000 fc:01 1179741                    /usr/lib/x86_64-linux-gnu/libc.so.6
7ffd3a0e5000-7ffd3a106000 rw-p 00000000 00:00 0                          [stack]
";

    #[test]
    fn the_program_starts_at_its_first_mapping() {
        // Code in the executable mapping, whose own offset is not 0.
        assert_eq!(
            load_address(MAPS_TEXT, 0x5e48_d24a_9435),
            Some(0x5e48_d247_c000)
        );
        // The first and the last byte of the program's mappings.
        assert_eq!(
            load_address(MAPS_TEXT, 0x5e48_d247_c000),
            Some(0x5e48_d247_c000)
        );
        assert_eq!(
            load_address(MAPS_TEXT, 0x5e48_d24d_5fff),
            Some(0x5e48_d247_c000)
        );
    }

    #[test]
    fn a_library_starts_at_its_own_first_mapping() {
        // Below the library's code is the program's second mapping of its
        // file, of offset 0 too: another file, so not the library's start.
        assert_eq!(
            load_address(MAPS_TEXT, 0x7dde_b1c3_0000),
            Some(0x7dde_b1c0_0000)
        );
    }

    #[test]
    fn code_that_no_file_holds_has_no_load_address() {
        // Memory without a file: the heap, the stack, the program's zeroed
        // data.
        for code in [0x5e48_f0a2_0000, 0x7ffd_3a0f_0000, 0x5e48_d24d_6000] {
            assert_eq!(load_address(MAPS_TEXT, code), None, "{code:#x}");
        }
        // Nothing mapped there, or below everything, or one past the end.
        for code in [0, 0x6000_0000_0000, 0x7ffd_3a10_6000, usize::MAX] {
            assert_eq!(load_address(MAPS_TEXT, code), None, "{code:#x}");
        }
        assert_eq!(load_address("", 0x5e48_d24a_9435), None);
    }

    #[test]
    fn a_file_with_no_mapping_of_offset_0_below_its_code_has_no_load_address() {
        let maps = "\
1000-2000 r-xp 00001000 fc:01 7 /program
3000-4000 r--p 00000000 fc:01 7 /program
";
        assert_eq!(load_address(maps, 0x1800), None);
    }

    #[test]
    fn lines_that_are_not_mappings_are_skipped() {
        let maps = "\
not a mapping
zz-2000 r--p 00000000 fc:01 7 /program
1000 r--p 00000000 fc:01 7 /program
1000-2000 r--p 0000000g fc:01 7 /program
1000-2000 r--p 00000000 fc:01 seven /program
1000-2000 r--p 00000000 fc:01
10000000000000000-10000000000000001 r--p 00000000 fc:01 7 /program
4000-5000 r--p 00000000 fc:01 7 /program
5000-6000 r-xp 00001000 fc:01 7 /program
";
        assert_eq!(load_address(maps, 0x5800), Some(0x4000));
        assert_eq!(load_address(maps, 0x1800), None);
    }

    #[test]
    fn a_line_reads_as_its_fields() {
        assert_eq!(
            Mapping::parse(
                "7ddeb1c28000-7ddeb1dbd000 r-xp 00028000 fc:01 1179741    /usr/lib/libc.so.6"
            ),
            Some(Mapping {
                start: 0x7dde_b1c2_8000,
                end: 0x7dde_b1db_d000,
                offset: 0x28000,
                device: "fc:01",
                inode: 1_179_741,
            })
        );
    }

    /// The test program's own load address: the start of a mapping of offset
    /// 0 of the test program's file, and below this function's code.
    #[test]
    fn this_program_has_a_load_address() {
        let address = program_load_address().expect("a load address");
        let code = this_program_has_a_load_address as fn() as usize;
        assert!(address <= code, "{address:#x} above {code:#x}");
        let maps = std::fs::read_to_string(MAPS).expect("read the mappings");
        let exe = env::current_exe().expect("the test program");
        let start = format!("{address:x}-");
        let line = maps
            .lines()
            .find(|line| line.starts_with(&start))
            .unwrap_or_else(|| panic!("no mapping starts at {address:#x}:\n{maps}"));
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        assert_eq!(fields.get(2), Some(&"00000000"), "{line}");
        assert!(
            line.trim_end().ends_with(&*exe.to_string_lossy()),
            "{line} is not {}",
            exe.display()
        );
    }
}
