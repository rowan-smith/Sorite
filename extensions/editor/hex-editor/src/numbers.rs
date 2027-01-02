//! What the bytes at a place are as numbers.

/// Bytes that [`read`] looks at, at most.
pub const WIDTH: usize = 10;

/// One way to read the bytes: its name and its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub name: &'static str,
    pub value: String,
    /// How many bytes it took.
    pub bytes: usize,
}

/// Read the bytes at a place. What needs more of them than there are is
/// left out.
pub fn read(bytes: &[u8], big: bool) -> Vec<Reading> {
    let mut out = Vec::new();
    let mut add = |name, value: String, bytes| out.push(Reading { name, value, bytes });
    macro_rules! number {
        ($($name:literal $kind:ty),*) => {$({
            const N: usize = size_of::<$kind>();
            if let Some(b) = bytes.first_chunk::<N>() {
                let n = if big { <$kind>::from_be_bytes(*b) } else { <$kind>::from_le_bytes(*b) };
                add($name, n.to_string(), N);
            }
        })*};
    }
    number!("unsigned 8" u8, "signed 8" i8, "unsigned 16" u16, "signed 16" i16);
    number!("unsigned 32" u32, "signed 32" i32, "unsigned 64" u64, "signed 64" i64);
    macro_rules! float {
        ($($name:literal $kind:ty),*) => {$({
            const N: usize = size_of::<$kind>();
            if let Some(b) = bytes.first_chunk::<N>() {
                let n = if big { <$kind>::from_be_bytes(*b) } else { <$kind>::from_le_bytes(*b) };
                // Very large and very small ones would fill the window.
                let plain = n == 0.0 || !n.is_finite() || (1e-5..1e16).contains(&n.abs());
                add($name, if plain { n.to_string() } else { format!("{n:e}") }, N);
            }
        })*};
    }
    float!("float 32" f32, "float 64" f64);
    if let Some((n, used)) = leb128(bytes) {
        add("LEB128", n.to_string(), used);
    }
    if let Some(c) = character(bytes) {
        let shown = match c.is_control() {
            true => format!("U+{:04X}", c as u32),
            false => format!("{c}  U+{:04X}", c as u32),
        };
        add("UTF-8", shown, c.len_utf8());
    }
    out
}

/// An unsigned number of any length, as DWARF and WebAssembly write it.
fn leb128(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut n = 0_u64;
    for (i, b) in bytes.iter().take(WIDTH).enumerate() {
        let part = u64::from(b & 0x7F);
        let shift = 7 * i as u32;
        // The tenth byte has room for one bit.
        if i == WIDTH - 1 && part > 1 {
            return None;
        }
        n |= part << shift;
        if b & 0x80 == 0 {
            return Some((n, i + 1));
        }
    }
    None
}

fn character(bytes: &[u8]) -> Option<char> {
    let bytes = &bytes[..bytes.len().min(4)];
    let good = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?,
    };
    good.chars().next()
}
