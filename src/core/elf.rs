//! Minimal ELF reader: reads the `DT_NEEDED` entries (soname dependencies)
//! directly from the file. The Qt version used to spawn, per file,
//! `file` + `readelf` via `find | xargs | grep | cut` and failed on
//! file names containing a colon or spaces.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;
const MAX_DYNAMIC: u64 = 4 * 1024 * 1024;
const MAX_STRTAB: u64 = 16 * 1024 * 1024;

/// Does the file begin with `\x7fELF`?
pub fn is_elf(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok() && &magic == b"\x7fELF"
}

struct Reader {
    wide: bool,
    little: bool,
}

impl Reader {
    fn u16(&self, b: &[u8]) -> u64 {
        let v = [b[0], b[1]];
        if self.little {
            u16::from_le_bytes(v) as u64
        } else {
            u16::from_be_bytes(v) as u64
        }
    }
    fn u32(&self, b: &[u8]) -> u64 {
        let v = [b[0], b[1], b[2], b[3]];
        if self.little {
            u32::from_le_bytes(v) as u64
        } else {
            u32::from_be_bytes(v) as u64
        }
    }
    fn u64(&self, b: &[u8]) -> u64 {
        let v = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        if self.little {
            u64::from_le_bytes(v)
        } else {
            u64::from_be_bytes(v)
        }
    }
    /// Word of pointer size (32 or 64 bit).
    fn word(&self, b: &[u8]) -> u64 {
        if self.wide {
            self.u64(b)
        } else {
            self.u32(b)
        }
    }
}

struct Segment {
    kind: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
}

fn read_at(file: &mut File, offset: u64, len: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buffer = vec![0u8; len];
    file.read_exact(&mut buffer).ok()?;
    Some(buffer)
}

/// Result of [`needed`].
#[derive(Debug, PartialEq, Eq)]
pub struct Needed {
    /// 64-bit ELF (`ELFCLASS64`)?
    pub wide: bool,
    pub names: Vec<String>,
}

/// All `DT_NEEDED` sonames of an ELF file; `None` if the file is not a
/// readable ELF (a statically linked file yields an empty name list).
pub fn needed(path: &Path) -> Option<Needed> {
    let mut file = File::open(path).ok()?;
    let ident = read_at(&mut file, 0, 16)?;
    if &ident[0..4] != b"\x7fELF" {
        return None;
    }
    let reader = Reader {
        wide: ident[4] == 2,
        little: ident[5] != 2,
    };
    let header = read_at(&mut file, 0, if reader.wide { 64 } else { 52 })?;
    let (phoff, phentsize, phnum) = if reader.wide {
        (
            reader.u64(&header[0x20..]),
            reader.u16(&header[0x36..]),
            reader.u16(&header[0x38..]),
        )
    } else {
        (
            reader.u32(&header[0x1c..]),
            reader.u16(&header[0x2a..]),
            reader.u16(&header[0x2c..]),
        )
    };
    let empty = |wide| {
        Some(Needed {
            wide,
            names: Vec::new(),
        })
    };
    // A program header entry is 32 (ELF32) or 56 (ELF64) bytes; anything smaller
    // would make the field reads below run past the entry.
    let min_entry = if reader.wide { 56 } else { 32 };
    if phentsize < min_entry || phnum == 0 || phnum > 4096 {
        return empty(reader.wide);
    }
    let table = read_at(&mut file, phoff, (phentsize * phnum) as usize)?;
    let mut segments = Vec::new();
    for index in 0..phnum as usize {
        let p = &table[index * phentsize as usize..];
        if reader.wide {
            segments.push(Segment {
                kind: reader.u32(&p[0..]) as u32,
                offset: reader.u64(&p[8..]),
                vaddr: reader.u64(&p[16..]),
                filesz: reader.u64(&p[32..]),
            });
        } else {
            segments.push(Segment {
                kind: reader.u32(&p[0..]) as u32,
                offset: reader.u32(&p[4..]),
                vaddr: reader.u32(&p[8..]),
                filesz: reader.u32(&p[16..]),
            });
        }
    }
    let Some(dynamic) = segments.iter().find(|s| s.kind == PT_DYNAMIC) else {
        return empty(reader.wide);
    };
    if dynamic.filesz == 0 || dynamic.filesz > MAX_DYNAMIC {
        return empty(reader.wide);
    }
    let dynamic_bytes = read_at(&mut file, dynamic.offset, dynamic.filesz as usize)?;
    let entry = if reader.wide { 16 } else { 8 };
    let half = entry / 2;
    let mut needed_offsets = Vec::new();
    let mut strtab = None;
    let mut strsz = None;
    for chunk in dynamic_bytes.chunks_exact(entry) {
        let tag = reader.word(&chunk[0..half]);
        let value = reader.word(&chunk[half..]);
        match tag {
            DT_NULL => break,
            DT_NEEDED => needed_offsets.push(value),
            DT_STRTAB => strtab = Some(value),
            DT_STRSZ => strsz = Some(value),
            _ => {}
        }
    }
    if needed_offsets.is_empty() {
        return empty(reader.wide);
    }
    let strtab_vaddr = strtab?;
    let size = strsz?.min(MAX_STRTAB);
    // The virtual address of the string table lies in a PT_LOAD segment.
    let load = segments.iter().find(|s| {
        s.kind == PT_LOAD && strtab_vaddr >= s.vaddr && strtab_vaddr < s.vaddr + s.filesz
    })?;
    let file_offset = load.offset + (strtab_vaddr - load.vaddr);
    let available = (load.offset + load.filesz).saturating_sub(file_offset);
    let strings = read_at(&mut file, file_offset, size.min(available) as usize)?;
    let mut names = Vec::new();
    for offset in needed_offsets {
        let start = offset as usize;
        if start >= strings.len() {
            continue;
        }
        let end = strings[start..]
            .iter()
            .position(|b| *b == 0)
            .map(|n| start + n)
            .unwrap_or(strings.len());
        if let Ok(name) = std::str::from_utf8(&strings[start..end]) {
            if !name.is_empty() {
                names.push(name.to_string());
            }
        }
    }
    Some(Needed {
        wide: reader.wide,
        names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::util::run;
    use std::path::PathBuf;

    fn readelf_needed(path: &str) -> Vec<String> {
        let out = run("readelf", &["-d", path]);
        out.stdout
            .lines()
            .filter(|l| l.contains("(NEEDED)"))
            .filter_map(|l| {
                let start = l.find('[')?;
                let end = l.rfind(']')?;
                Some(l[start + 1..end].to_string())
            })
            .collect()
    }

    #[test]
    fn needed_matches_readelf() {
        for candidate in ["/usr/bin/bash", "/usr/bin/pacman", "/usr/lib/libz.so.1"] {
            if !PathBuf::from(candidate).exists() {
                continue;
            }
            let real = std::fs::canonicalize(candidate).unwrap();
            let expected = readelf_needed(real.to_str().unwrap());
            let got = needed(&real).unwrap().names;
            assert_eq!(got, expected, "{candidate}");
        }
    }

    #[test]
    fn non_elf_returns_none() {
        let path = std::env::temp_dir().join(format!("pkgconv-noelf-{}", std::process::id()));
        std::fs::write(&path, "#!/bin/sh\necho hi\n").unwrap();
        assert!(!is_elf(&path));
        assert!(needed(&path).is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn undersized_program_header_entries_do_not_panic() {
        let Some(real) = ["/usr/bin/true", "/bin/true"]
            .iter()
            .find(|p| std::path::Path::new(p).is_file())
        else {
            return;
        };
        let mut bytes = std::fs::read(real).unwrap();
        bytes[0x36..0x38].copy_from_slice(&4u16.to_le_bytes());
        bytes[0x38..0x3a].copy_from_slice(&3u16.to_le_bytes());
        let path = std::env::temp_dir().join(format!("pkgconv-elf-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let result = needed(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_some_and(|n| n.names.is_empty()));
    }
}
