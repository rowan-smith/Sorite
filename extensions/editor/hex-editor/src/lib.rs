//! The bytes of a file (P4E-058): a pattern to find, the numbers at a
//! place, and what differs between two files.
//!
//! Everything reads from a [`std::io::Read`] and [`std::io::Seek`] in parts
//! of a fixed size, so a file of any size takes the same memory. Nothing
//! here opens a file or writes one.

pub mod compare;
pub mod find;
pub mod numbers;

use std::io::{self, Read, Seek, SeekFrom};

/// How much of a file is read at once.
pub(crate) const PART: usize = 256 * 1024;

/// Why there is no answer.
#[derive(Debug)]
pub enum Failure {
    Cancelled,
    Read(io::Error),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::Read(e)
    }
}

/// Fill `part` from `at`. A file that ends earlier gives fewer bytes.
pub fn read_at<R: Read + Seek>(file: &mut R, at: u64, part: &mut [u8]) -> io::Result<usize> {
    file.seek(SeekFrom::Start(at))?;
    let mut got = 0;
    while got < part.len() {
        match file.read(&mut part[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}
