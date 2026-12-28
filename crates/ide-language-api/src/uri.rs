//! `file://` URIs for the paths a provider names to its language server
//! ([`crate::server::ServerStartup`]). Paths are percent-encoded
//! byte-wise so that spaces and non-ASCII names round-trip.

use std::path::Path;

fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':')
}

/// Remove the Windows verbatim prefix that `fs::canonicalize` adds
/// (`\\?\C:\x` → `C:\x`, `\\?\UNC\server\share` → `\\server\share`).
pub fn strip_verbatim_prefix(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}").into();
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => path.into(),
    }
}

/// The `file://` URI of an absolute path. `None` for relative paths or
/// paths that are not valid Unicode.
pub fn file_uri(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let mut raw = strip_verbatim_prefix(path.to_str()?).replace('\\', "/");
    upper_drive(&mut raw, 0);
    Some(encode_file_uri(&raw))
}

/// Uppercase a drive letter at `at` (`c:` → `C:`).
pub fn upper_drive(path: &mut String, at: usize) {
    let bytes = path.as_bytes();
    if bytes.len() > at + 1 && bytes[at].is_ascii_alphabetic() && bytes[at + 1] == b':' {
        path[at..=at].make_ascii_uppercase();
    }
}

/// Build a `file:` URI from a `/`-separated absolute path string.
pub fn encode_file_uri(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len() + 8);
    if let Some(unc) = raw.strip_prefix("//") {
        // UNC path: file://server/share/...
        encoded.push_str("file://");
        encode_into(&mut encoded, unc);
        return encoded;
    }
    encoded.push_str("file://");
    if !raw.starts_with('/') {
        // Windows drive path: file:///C:/...
        encoded.push('/');
    }
    encode_into(&mut encoded, raw);
    encoded
}

fn encode_into(encoded: &mut String, raw: &str) {
    for byte in raw.bytes() {
        if is_unreserved(byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\work\a.rs"), r"C:\work\a.rs");
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\srv\share\a.rs"),
            r"\\srv\share\a.rs"
        );
        assert_eq!(strip_verbatim_prefix("/home/a.rs"), "/home/a.rs");
        assert_eq!(
            strip_verbatim_prefix(r"\\?\Volume{x}\a"),
            r"\\?\Volume{x}\a"
        );
    }
}
