//! The architectures of an executable, read from its header (ELF,
//! Mach-O, universal Mach-O, PE). Nothing is run. Scripts and unknown
//! formats give no answer.

use std::io::Read;
use std::path::Path;

use crate::model::Arch;

/// Bytes read from the start of a file.
const HEADER_BYTES: usize = 4096;

/// The architectures `path` was built for; `None` for scripts and
/// formats this does not read. `Err` when it cannot be read.
pub fn of_file(path: &Path) -> std::io::Result<Option<Vec<Arch>>> {
    let mut head = Vec::with_capacity(HEADER_BYTES);
    std::fs::File::open(path)?
        .take(HEADER_BYTES as u64)
        .read_to_end(&mut head)?;
    Ok(of_header(&head))
}

/// [`of_file`] on the first bytes of a file.
pub fn of_header(b: &[u8]) -> Option<Vec<Arch>> {
    let u16le = |at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u16be = |at: usize| Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let u32le = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let u32be = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    // ELF: e_machine at 18, in the file's byte order.
    if b.starts_with(b"\x7fELF") {
        let machine = if b.get(5) == Some(&2) {
            u16be(18)?
        } else {
            u16le(18)?
        };
        return Some(elf(machine).into_iter().collect());
    }
    // Mach-O, 64- and 32-bit, little-endian (as on every supported Mac).
    if let Some(magic) = u32le(0)
        && (magic == 0xfeed_facf || magic == 0xfeed_face)
    {
        return Some(mach(u32le(4)?).into_iter().collect());
    }
    // Universal binary (big-endian header). Java class files share the
    // magic; their next field (a version) is at least 45, while a
    // universal binary lists few architectures.
    if u32be(0) == Some(0xcafe_babe) {
        let count = u32be(4)? as usize;
        if count == 0 || count > 16 {
            return None;
        }
        let mut archs: Vec<Arch> = (0..count)
            .filter_map(|i| mach(u32be(8 + i * 20)?))
            .collect();
        archs.sort();
        archs.dedup();
        return Some(archs);
    }
    // PE: "MZ", then the PE header at e_lfanew.
    if b.starts_with(b"MZ") {
        let at = u32le(0x3c)? as usize;
        if b.get(at..at + 4) != Some(b"PE\0\0") {
            return None;
        }
        return Some(
            match u16le(at + 4)? {
                0x8664 => Some(Arch::X86_64),
                0xaa64 => Some(Arch::Aarch64),
                0x014c => Some(Arch::X86),
                0x01c4 => Some(Arch::Arm),
                _ => None,
            }
            .into_iter()
            .collect(),
        );
    }
    None
}

fn elf(machine: u16) -> Option<Arch> {
    match machine {
        0x3e => Some(Arch::X86_64),
        0xb7 => Some(Arch::Aarch64),
        0x03 => Some(Arch::X86),
        0x28 => Some(Arch::Arm),
        _ => None,
    }
}

fn mach(cpu: u32) -> Option<Arch> {
    match cpu {
        0x0100_0007 => Some(Arch::X86_64),
        0x0100_000c => Some(Arch::Aarch64),
        7 => Some(Arch::X86),
        12 => Some(Arch::Arm),
        _ => None,
    }
}

/// Whether a machine of architecture `host` on `os` can run code built
/// for `archs`, and how.
pub fn runs_on(archs: &[Arch], host: Arch, os: crate::model::Os) -> Runs {
    if archs.is_empty() || archs.contains(&host) {
        return Runs::Natively;
    }
    let emulated = match (os, host) {
        // Rosetta 2.
        (crate::model::Os::Macos, Arch::Aarch64) => archs.contains(&Arch::X86_64),
        // Windows on Arm emulates x64 and x86.
        (crate::model::Os::Windows, Arch::Aarch64) => {
            archs.contains(&Arch::X86_64) || archs.contains(&Arch::X86)
        }
        // 64-bit Windows runs 32-bit x86.
        (crate::model::Os::Windows, Arch::X86_64) => archs.contains(&Arch::X86),
        _ => false,
    };
    if emulated { Runs::Emulated } else { Runs::No }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    Natively,
    Emulated,
    No,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Os;

    fn elf_header(machine: u16) -> Vec<u8> {
        let mut b = b"\x7fELF\x02\x01\x01".to_vec();
        b.resize(18, 0);
        b.extend_from_slice(&machine.to_le_bytes());
        b
    }

    #[test]
    fn headers_name_their_architectures() {
        assert_eq!(of_header(&elf_header(0x3e)), Some(vec![Arch::X86_64]));
        assert_eq!(of_header(&elf_header(0xb7)), Some(vec![Arch::Aarch64]));
        let mut macho = 0xfeed_facfu32.to_le_bytes().to_vec();
        macho.extend_from_slice(&0x0100_000cu32.to_le_bytes());
        assert_eq!(of_header(&macho), Some(vec![Arch::Aarch64]));
        let mut fat = 0xcafe_babeu32.to_be_bytes().to_vec();
        fat.extend_from_slice(&2u32.to_be_bytes());
        for cpu in [0x0100_0007u32, 0x0100_000c] {
            fat.extend_from_slice(&cpu.to_be_bytes());
            fat.extend_from_slice(&[0; 16]);
        }
        assert_eq!(of_header(&fat), Some(vec![Arch::X86_64, Arch::Aarch64]));
        // A Java class file is not a universal binary.
        let mut class = 0xcafe_babeu32.to_be_bytes().to_vec();
        class.extend_from_slice(&[0, 0, 0, 61]);
        assert_eq!(of_header(&class), None);
        let mut pe = b"MZ".to_vec();
        pe.resize(0x3c, 0);
        pe.extend_from_slice(&0x40u32.to_le_bytes());
        pe.extend_from_slice(b"PE\0\0");
        pe.extend_from_slice(&0xaa64u16.to_le_bytes());
        assert_eq!(of_header(&pe), Some(vec![Arch::Aarch64]));
        assert_eq!(of_header(b"#!/bin/sh\n"), None);
        assert_eq!(of_header(b""), None);
    }

    #[test]
    fn emulation_is_known_per_platform() {
        assert_eq!(
            runs_on(&[Arch::X86_64], Arch::Aarch64, Os::Macos),
            Runs::Emulated
        );
        assert_eq!(runs_on(&[Arch::X86_64], Arch::Aarch64, Os::Linux), Runs::No);
        assert_eq!(runs_on(&[Arch::Aarch64], Arch::X86_64, Os::Macos), Runs::No);
        assert_eq!(
            runs_on(&[Arch::X86], Arch::X86_64, Os::Windows),
            Runs::Emulated
        );
        assert_eq!(runs_on(&[], Arch::X86_64, Os::Linux), Runs::Natively);
    }
}
