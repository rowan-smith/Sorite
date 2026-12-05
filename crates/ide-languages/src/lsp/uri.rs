//! `file://` URI conversion. Paths are percent-encoded byte-wise so that
//! spaces and non-ASCII names round-trip.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use lsp_types::Uri;

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
}

/// Convert an absolute path to a `file://` URI. Returns `None` for relative
/// paths or paths that are not valid Unicode on Windows.
pub fn path_to_uri(path: &Path) -> Option<Uri> {
    if !path.is_absolute() {
        return None;
    }
    let raw = path.to_str()?.replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() + 8);
    encoded.push_str("file://");
    if !raw.starts_with('/') {
        // Windows drive path: file:///C:/...
        encoded.push('/');
    }
    for byte in raw.bytes() {
        if is_unreserved(byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    Uri::from_str(&encoded).ok()
}

/// Convert a `file://` URI back to a path. Returns `None` for other schemes
/// or malformed percent-encoding.
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let rest = uri.as_str().strip_prefix("file://")?;
    let rest = rest.split(['?', '#']).next()?;
    let bytes = rest.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let mut path = String::from_utf8(decoded).ok()?;
    // "/C:/x" -> "C:/x" on Windows-style URIs.
    if path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':' {
        path.remove(0);
    }
    Some(PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn round_trips_unusual_paths() {
        let path = Path::new("/tmp/my project/é 😀/main#1.rs");
        let uri = path_to_uri(path).unwrap();
        assert_eq!(
            uri.as_str(),
            "file:///tmp/my%20project/%C3%A9%20%F0%9F%98%80/main%231.rs"
        );
        assert_eq!(uri_to_path(&uri).unwrap(), path);
    }

    #[test]
    fn rejects_relative_paths_and_other_schemes() {
        assert!(path_to_uri(Path::new("relative/x.rs")).is_none());
        let uri = Uri::from_str("https://example.com/a").unwrap();
        assert!(uri_to_path(&uri).is_none());
    }
}
