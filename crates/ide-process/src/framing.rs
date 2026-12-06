//! `Content-Length` framing used by the Language Server Protocol and the
//! Debug Adapter Protocol over a child's stdio.
//!
//! The reader validates every frame before allocating its body:
//! - the header block is limited in bytes and in number of lines;
//! - exactly one `Content-Length` with only decimal digits is required;
//! - the body length is limited;
//! - end of stream inside a frame is a truncation error.
//!
//! Any error means the stream can no longer be trusted to be in sync, so
//! the caller must close the connection.

use std::io::{self, BufRead, Write};

/// Limits for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLimits {
    /// Total bytes of the header block, including line endings.
    pub max_header_bytes: usize,
    /// Header lines per frame (excluding the blank terminator).
    pub max_headers: usize,
    /// Body bytes per frame.
    pub max_body_bytes: usize,
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            max_header_bytes: 4096,
            max_headers: 8,
            // Room for large responses (e.g. semantic tokens or whole-file
            // edits of big files) while bounding a single allocation.
            max_body_bytes: 32 * 1024 * 1024,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("header block exceeds {0} bytes")]
    HeaderTooLarge(usize),
    #[error("more than {0} header lines")]
    TooManyHeaders(usize),
    #[error("malformed header line")]
    MalformedHeader,
    #[error("missing Content-Length")]
    MissingLength,
    #[error("duplicate Content-Length")]
    DuplicateLength,
    #[error("invalid Content-Length")]
    InvalidLength,
    #[error("message of {length} bytes exceeds the {limit} byte limit")]
    BodyTooLarge { length: u64, limit: usize },
    #[error("stream ended inside a message")]
    Truncated,
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// Read one frame body. `Ok(None)` means a clean end of stream between
/// frames.
pub fn read_frame(
    reader: &mut impl BufRead,
    limits: &FrameLimits,
) -> Result<Option<Vec<u8>>, FrameError> {
    match read_frame_header(reader, limits)? {
        Some(length) => read_frame_body(reader, length).map(Some),
        None => Ok(None),
    }
}

/// Read and validate one header block, returning the body length (already
/// checked against the limit). Callers that account memory reserve it
/// before calling [`read_frame_body`].
pub fn read_frame_header(
    reader: &mut impl BufRead,
    limits: &FrameLimits,
) -> Result<Option<usize>, FrameError> {
    let mut header_bytes = 0usize;
    let mut headers = 0usize;
    let mut length: Option<u64> = None;
    let mut line = Vec::new();
    loop {
        line.clear();
        let remaining = limits.max_header_bytes.saturating_sub(header_bytes);
        let read = read_line_bounded(reader, &mut line, remaining)?;
        if read == 0 {
            if header_bytes == 0 {
                return Ok(None);
            }
            return Err(FrameError::Truncated);
        }
        header_bytes += read;
        if line.last() != Some(&b'\n') {
            if header_bytes >= limits.max_header_bytes {
                return Err(FrameError::HeaderTooLarge(limits.max_header_bytes));
            }
            return Err(FrameError::Truncated);
        }
        let content = line
            .strip_suffix(b"\r\n")
            .or_else(|| line.strip_suffix(b"\n"))
            .unwrap_or(&line);
        if content.is_empty() {
            break;
        }
        headers += 1;
        if headers > limits.max_headers {
            return Err(FrameError::TooManyHeaders(limits.max_headers));
        }
        let text = std::str::from_utf8(content).map_err(|_| FrameError::MalformedHeader)?;
        let (name, value) = text.split_once(':').ok_or(FrameError::MalformedHeader)?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(FrameError::DuplicateLength);
            }
            length = Some(parse_length(value.trim())?);
        }
        // Other headers (Content-Type) are accepted and ignored.
    }
    let length = length.ok_or(FrameError::MissingLength)?;
    let limit = u64::try_from(limits.max_body_bytes).unwrap_or(u64::MAX);
    if length > limit {
        return Err(FrameError::BodyTooLarge {
            length,
            limit: limits.max_body_bytes,
        });
    }
    usize::try_from(length)
        .map(Some)
        .map_err(|_| FrameError::InvalidLength)
}

/// Read a body of `length` bytes announced by [`read_frame_header`].
pub fn read_frame_body(reader: &mut impl BufRead, length: usize) -> Result<Vec<u8>, FrameError> {
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).map_err(|err| {
        if err.kind() == io::ErrorKind::UnexpectedEof {
            FrameError::Truncated
        } else {
            FrameError::Io(err)
        }
    })?;
    Ok(body)
}

fn parse_length(value: &str) -> Result<u64, FrameError> {
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(FrameError::InvalidLength);
    }
    value.parse().map_err(|_| FrameError::InvalidLength)
}

/// Append bytes up to and including `\n`, reading at most `max` bytes.
fn read_line_bounded(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
    max: usize,
) -> io::Result<usize> {
    let mut total = 0;
    while total < max {
        let buf = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if buf.is_empty() {
            break;
        }
        let window = &buf[..buf.len().min(max - total)];
        let (take, done) = match window.iter().position(|b| *b == b'\n') {
            Some(i) => (i + 1, true),
            None => (window.len(), false),
        };
        line.extend_from_slice(&window[..take]);
        reader.consume(take);
        total += take;
        if done {
            break;
        }
    }
    Ok(total)
}

/// Frame `body` into `out` (header and body), ready to write.
pub fn encode_frame(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// Write an already encoded frame and flush.
pub fn write_frame(writer: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    writer.write_all(frame)?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> FrameLimits {
        FrameLimits {
            max_header_bytes: 128,
            max_headers: 3,
            max_body_bytes: 32,
        }
    }

    fn read_all(input: &[u8]) -> Vec<Result<Vec<u8>, String>> {
        let mut reader = io::BufReader::with_capacity(7, input); // odd size: splits headers
        let mut out = Vec::new();
        loop {
            match read_frame(&mut reader, &limits()) {
                Ok(Some(body)) => out.push(Ok(body)),
                Ok(None) => return out,
                Err(err) => {
                    out.push(Err(err.to_string()));
                    return out;
                }
            }
        }
    }

    #[test]
    fn reads_frames_in_order_with_crlf_and_extra_headers() {
        let mut input = encode_frame(b"{\"a\":1}");
        input.extend_from_slice(
            b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: 2\r\n\r\n{}",
        );
        assert_eq!(
            read_all(&input),
            [Ok(b"{\"a\":1}".to_vec()), Ok(b"{}".to_vec())]
        );
    }

    #[test]
    fn rejects_malformed_frames() {
        let cases: &[(&[u8], &str)] = &[
            (b"Content-Length: 99\r\n\r\n{}", "exceeds the 32 byte limit"),
            (b"Content-Length: -1\r\n\r\n", "invalid"),
            (b"Content-Length: +2\r\n\r\n{}", "invalid"),
            (b"Content-Length: 99999999999999999999\r\n\r\n", "invalid"),
            (
                b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
                "duplicate",
            ),
            (b"Content-Type: x\r\n\r\n{}", "missing"),
            (b"no colon here\r\n\r\n", "malformed"),
            (b"Content-Length: 10\r\n\r\n{}", "ended inside"),
            (b"Content-Length: 2\r\n", "ended inside"),
            (b"A: 1\r\nB: 2\r\nC: 3\r\nD: 4\r\n\r\n", "more than 3"),
        ];
        for (input, expected) in cases {
            let result = read_all(input);
            let Some(Err(message)) = result.last() else {
                panic!("{:?} was accepted", String::from_utf8_lossy(input));
            };
            assert!(message.contains(expected), "{message} for {input:?}");
        }
        // A header line longer than the whole header budget, with no newline.
        let long = [b'x'; 200];
        let result = read_all(&long);
        assert!(matches!(result.last(), Some(Err(m)) if m.contains("header block exceeds")));
    }

    #[test]
    fn arbitrary_bytes_never_panic_or_overallocate() {
        // Deterministic pseudo-random inputs (xorshift), mixed with header
        // fragments so the parser gets past the first line.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let pieces: [&[u8]; 6] = [
            b"Content-Length: ",
            b"\r\n",
            b"\n",
            b"12",
            b"{}",
            b"Content-Type: a\r\n",
        ];
        for _ in 0..5000 {
            let mut input = Vec::new();
            for _ in 0..(next() % 12) {
                if next() % 2 == 0 {
                    input.extend_from_slice(pieces[(next() % 6) as usize]);
                } else {
                    input.push(next() as u8);
                }
            }
            for item in read_all(&input).into_iter().flatten() {
                assert!(item.len() <= limits().max_body_bytes);
            }
        }
    }
}
