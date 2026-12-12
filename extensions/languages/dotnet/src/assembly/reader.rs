//! Bounds-checked reading of untrusted bytes: every read returns an error
//! instead of panicking past the end.

use std::fmt;

/// Why an assembly or PDB could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub String);

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub type Result<T> = std::result::Result<T, Malformed>;

pub fn bad<T>(what: impl Into<String>) -> Result<T> {
    Err(Malformed(what.into()))
}

/// A cursor over a byte slice.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    pub fn at(bytes: &'a [u8], pos: usize) -> Result<Self> {
        if pos > bytes.len() {
            return bad("an offset points past the end of the file");
        }
        Ok(Self { bytes, pos })
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|e| *e <= self.bytes.len())
            .ok_or_else(|| Malformed("the data ends early".into()))?;
        let out = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> Result<u64> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }

    pub fn i8(&mut self) -> Result<i8> {
        Ok(i8::from_le_bytes([self.u8()?]))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    pub fn i64(&mut self) -> Result<i64> {
        Ok(self.u64()? as i64)
    }

    /// An index of 2 or 4 bytes.
    pub fn index(&mut self, wide: bool) -> Result<u32> {
        if wide {
            self.u32()
        } else {
            self.u16().map(u32::from)
        }
    }

    /// ECMA-335 II.23.2 compressed unsigned integer.
    pub fn compressed(&mut self) -> Result<u32> {
        let first = self.u8()?;
        if first & 0x80 == 0 {
            Ok(u32::from(first))
        } else if first & 0xC0 == 0x80 {
            Ok((u32::from(first & 0x3F) << 8) | u32::from(self.u8()?))
        } else if first & 0xE0 == 0xC0 {
            let rest = self.take(3)?;
            Ok((u32::from(first & 0x1F) << 24)
                | (u32::from(rest[0]) << 16)
                | (u32::from(rest[1]) << 8)
                | u32::from(rest[2]))
        } else {
            bad("a compressed integer is invalid")
        }
    }

    /// ECMA-335 II.23.2 compressed signed integer.
    pub fn compressed_signed(&mut self) -> Result<i32> {
        let first = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| Malformed("the data ends early".into()))?;
        let bits = if first & 0x80 == 0 {
            7
        } else if first & 0xC0 == 0x80 {
            14
        } else {
            29
        };
        let value = self.compressed()?;
        let magnitude = (value >> 1) as i32;
        Ok(if value & 1 == 0 {
            magnitude
        } else {
            magnitude - (1 << (bits - 1))
        })
    }

    /// A NUL-terminated string within `max` bytes, then padded to 4.
    pub fn padded_name(&mut self, max: usize) -> Result<String> {
        let start = self.pos;
        let limit = (start + max).min(self.bytes.len());
        let end = self.bytes[start..limit]
            .iter()
            .position(|b| *b == 0)
            .map(|p| start + p)
            .ok_or_else(|| Malformed("a stream name is not terminated".into()))?;
        let name = String::from_utf8_lossy(&self.bytes[start..end]).into_owned();
        let consumed = (end + 1 - start).div_ceil(4) * 4;
        self.pos = start;
        self.skip(consumed)?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_integers_follow_the_standard() {
        // Examples from ECMA-335 II.23.2.
        for (bytes, value) in [
            (&[0x03][..], 3),
            (&[0x7F], 0x7F),
            (&[0x80, 0x80], 0x80),
            (&[0xAE, 0x57], 0x2E57),
            (&[0xBF, 0xFF], 0x3FFF),
            (&[0xC0, 0x00, 0x40, 0x00], 0x4000),
            (&[0xDF, 0xFF, 0xFF, 0xFF], 0x1FFF_FFFF),
        ] {
            assert_eq!(Reader::new(bytes).compressed().unwrap(), value);
        }
        for (bytes, value) in [
            (&[0x06][..], 3),
            (&[0x7B], -3),
            (&[0x80, 0x80], 64),
            (&[0x01], -64),
            (&[0xC0, 0x00, 0x40, 0x00], 8192),
            (&[0x80, 0x01], -8192),
            (&[0xDF, 0xFF, 0xFF, 0xFE], 268_435_455),
            (&[0xC0, 0x00, 0x00, 0x01], -268_435_456),
        ] {
            assert_eq!(
                Reader::new(bytes).compressed_signed().unwrap(),
                value,
                "{bytes:02x?}"
            );
        }
        assert!(Reader::new(&[0xFF]).compressed().is_err());
        assert!(Reader::new(&[0x80]).compressed().is_err());
    }
}
