//! Source maps (revision 3): from a generated JavaScript file and
//! position to the source a person wrote, for stack traces, problems and
//! debug launch plans. Read from the generated file's
//! `//# sourceMappingURL=` comment (a file next to it or an inline
//! `data:` URL); never fetched over the network. Bounded in size.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Largest source map read.
pub const MAX_MAP_BYTES: u64 = 16 * 1024 * 1024;
/// Largest number of mapping segments decoded.
pub const MAX_SEGMENTS: usize = 4_000_000;
/// How much of the end of a generated file is searched for the comment.
const TAIL_BYTES: u64 = 64 * 1024;

/// One decoded mapping: generated (line, column) → source index, line,
/// column. All zero-based, as the format stores them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Segment {
    line: u32,
    column: u32,
    source: u32,
    source_line: u32,
    source_column: u32,
}

/// A parsed source map with absolute source paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMap {
    pub sources: Vec<PathBuf>,
    /// Sorted by generated line and column.
    segments: Vec<Segment>,
}

/// A position in an original source, one-based like tools print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Original {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
}

impl SourceMap {
    /// Parse a map whose sources are relative to `base` (the map's folder
    /// joined with its `sourceRoot`).
    pub fn parse(text: &str, base: &Path) -> Result<Self, String> {
        let json: Value = serde_json::from_str(text).map_err(|e| format!("source map: {e}"))?;
        if json.get("version").and_then(Value::as_u64) != Some(3) {
            return Err("source map: only version 3 is supported".into());
        }
        if json.get("sections").is_some() {
            return Err("source map: indexed maps (sections) are not supported".into());
        }
        let root = json.get("sourceRoot").and_then(Value::as_str).unwrap_or("");
        let base = if root.is_empty() || root.contains("://") {
            base.to_path_buf()
        } else {
            base.join(root)
        };
        let sources = json
            .get("sources")
            .and_then(Value::as_array)
            .ok_or("source map: no sources")?
            .iter()
            .map(|s| {
                let s = s.as_str().unwrap_or("");
                let s = s.strip_prefix("file://").unwrap_or(s);
                lexical(&base.join(s))
            })
            .collect();
        let mappings = json
            .get("mappings")
            .and_then(Value::as_str)
            .ok_or("source map: no mappings")?;
        let segments = decode(mappings)?;
        Ok(Self { sources, segments })
    }

    /// The original position of a generated one-based line and column:
    /// the closest mapping at or before it on that line.
    pub fn original(&self, line: u32, column: u32) -> Option<Original> {
        let (line, column) = (line.checked_sub(1)?, column.saturating_sub(1));
        let end = self
            .segments
            .partition_point(|s| (s.line, s.column) <= (line, column));
        let segment = self.segments[..end].last().filter(|s| s.line == line)?;
        Some(Original {
            path: self.sources.get(segment.source as usize)?.clone(),
            line: segment.source_line + 1,
            column: segment.source_column + 1,
        })
    }

    /// The first generated one-based line mapped from an original source
    /// line (for breakpoints set in the source a person wrote).
    pub fn generated(&self, source: &Path, line: u32) -> Option<u32> {
        let index = self.sources.iter().position(|s| s == source)? as u32;
        let wanted = line.checked_sub(1)?;
        self.segments
            .iter()
            .filter(|s| s.source == index && s.source_line == wanted)
            .map(|s| s.line + 1)
            .min()
    }
}

/// The source map of a generated file, if it names one that can be read.
pub fn for_generated(file: &Path) -> Option<Result<SourceMap, String>> {
    let url = mapping_url(file)?;
    let dir = file.parent().unwrap_or(Path::new("."));
    if let Some(data) = url.strip_prefix("data:") {
        let (meta, payload) = data.split_once(',')?;
        let bytes = if meta.ends_with(";base64") {
            match base64(payload) {
                Some(b) => b,
                None => return Some(Err("source map: bad base64".into())),
            }
        } else {
            payload.as_bytes().to_vec()
        };
        if bytes.len() as u64 > MAX_MAP_BYTES {
            return Some(Err("source map: too large".into()));
        }
        let text = String::from_utf8_lossy(&bytes);
        return Some(SourceMap::parse(&text, dir));
    }
    if url.contains("://") {
        return Some(Err(format!("source map `{url}` is not a local file")));
    }
    let path = dir.join(url.split(['?', '#']).next().unwrap_or(&url));
    let size = std::fs::metadata(&path).ok()?.len();
    if size > MAX_MAP_BYTES {
        return Some(Err(format!("{} is too large", path.display())));
    }
    let text = std::fs::read_to_string(&path).ok()?;
    Some(SourceMap::parse(&text, path.parent().unwrap_or(dir)))
}

/// The last `sourceMappingURL` comment of a generated file.
pub fn mapping_url(file: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(file).ok()?;
    let len = f.metadata().ok()?.len();
    // An inline map can be large: read the whole file when it is small
    // enough, else only the tail.
    let start = if len > MAX_MAP_BYTES {
        len - TAIL_BYTES
    } else {
        0
    };
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut text = String::new();
    f.take(MAX_MAP_BYTES + TAIL_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    text.lines().rev().find_map(|l| {
        let l = l.trim();
        let rest = l
            .strip_prefix("//# sourceMappingURL=")
            .or_else(|| l.strip_prefix("//@ sourceMappingURL="))
            .or_else(|| {
                l.strip_prefix("/*# sourceMappingURL=")
                    .map(|r| r.trim_end_matches("*/"))
            })?;
        Some(rest.trim().to_owned())
    })
}

/// The last `sourceMappingURL` comment in generated text.
pub fn url_in(text: &str) -> Option<String> {
    text.lines().rev().find_map(|l| {
        let l = l.trim();
        let rest = l
            .strip_prefix("//# sourceMappingURL=")
            .or_else(|| l.strip_prefix("//@ sourceMappingURL="))
            .or_else(|| {
                l.strip_prefix("/*# sourceMappingURL=")
                    .map(|r| r.trim_end_matches("*/"))
            })?;
        Some(rest.trim().to_owned())
    })
}

/// The map text of an inline `data:` URL (`None` when it is not one).
pub fn inline_map(url: &str) -> Option<Result<String, String>> {
    let data = url.strip_prefix("data:")?;
    let Some((meta, payload)) = data.split_once(',') else {
        return Some(Err("source map: bad data URL".into()));
    };
    let bytes = if meta.ends_with(";base64") {
        match base64(payload) {
            Some(b) => b,
            None => return Some(Err("source map: bad base64".into())),
        }
    } else {
        payload.as_bytes().to_vec()
    };
    if bytes.len() as u64 > MAX_MAP_BYTES {
        return Some(Err("source map: too large".into()));
    }
    Some(Ok(String::from_utf8_lossy(&bytes).into_owned()))
}

/// One mapping of a recorded map: generated line and column, source
/// index, source line (all zero-based).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedSegment {
    pub line: u32,
    pub column: u32,
    pub source: u32,
    pub source_line: u32,
}

/// A source map as written: source paths as recorded (joined with
/// `sourceRoot`, relative ones kept relative to the map), embedded
/// contents and segments. For inspecting a generated file without
/// touching the file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedMap {
    pub file: Option<String>,
    pub sources: Vec<String>,
    pub contents: Vec<Option<String>>,
    pub names: usize,
    /// Sorted by generated line and column.
    pub segments: Vec<RecordedSegment>,
}

/// Join `root` and `source` as text, resolving `.` and `..` while
/// keeping leading `..` of a relative path.
fn join_recorded(root: &str, source: &str) -> String {
    let source = source.strip_prefix("file://").unwrap_or(source);
    let joined = if root.is_empty() || source.starts_with('/') || root.contains("://") {
        source.to_owned()
    } else {
        format!("{}/{source}", root.trim_end_matches('/'))
    };
    let absolute = joined.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let body = parts.join("/");
    if absolute { format!("/{body}") } else { body }
}

/// Parse a map for inspection, keeping at most `max_segments` segments.
pub fn parse_recorded(text: &str, max_segments: usize) -> Result<RecordedMap, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("source map: {e}"))?;
    if json.get("version").and_then(Value::as_u64) != Some(3) {
        return Err("source map: only version 3 is supported".into());
    }
    if json.get("sections").is_some() {
        return Err("source map: indexed maps (sections) are not supported".into());
    }
    let root = json.get("sourceRoot").and_then(Value::as_str).unwrap_or("");
    let sources: Vec<String> = json
        .get("sources")
        .and_then(Value::as_array)
        .ok_or("source map: no sources")?
        .iter()
        .map(|s| join_recorded(root, s.as_str().unwrap_or("")))
        .collect();
    let mut contents: Vec<Option<String>> = json
        .get("sourcesContent")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|c| c.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    contents.resize(sources.len(), None);
    let mappings = json
        .get("mappings")
        .and_then(Value::as_str)
        .ok_or("source map: no mappings")?;
    let mut segments: Vec<RecordedSegment> = decode(mappings)?
        .into_iter()
        .filter(|s| (s.source as usize) < sources.len())
        .map(|s| RecordedSegment {
            line: s.line,
            column: s.column,
            source: s.source,
            source_line: s.source_line,
        })
        .collect();
    if segments.len() > max_segments {
        return Err(format!("source map: more than {max_segments} mappings"));
    }
    segments.sort_by_key(|s| (s.line, s.column));
    Ok(RecordedMap {
        file: json.get("file").and_then(Value::as_str).map(str::to_owned),
        sources,
        contents,
        names: json
            .get("names")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        segments,
    })
}

fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn decode(mappings: &str) -> Result<Vec<Segment>, String> {
    let mut out = Vec::new();
    let (mut source, mut source_line, mut source_column) = (0i64, 0i64, 0i64);
    for (line, text) in mappings.split(';').enumerate() {
        let mut column = 0i64;
        for segment in text.split(',').filter(|s| !s.is_empty()) {
            let fields = vlq(segment).ok_or("source map: bad mapping")?;
            if fields.is_empty() {
                continue;
            }
            column += fields[0];
            if fields.len() >= 4 {
                source += fields[1];
                source_line += fields[2];
                source_column += fields[3];
                if out.len() >= MAX_SEGMENTS {
                    return Err("source map: too many mappings".into());
                }
                let n = |v: i64| u32::try_from(v).map_err(|_| "source map: bad mapping");
                out.push(Segment {
                    line: n(line as i64)?,
                    column: n(column)?,
                    source: n(source)?,
                    source_line: n(source_line)?,
                    source_column: n(source_column)?,
                });
            }
        }
    }
    out.sort_by_key(|s| (s.line, s.column));
    Ok(out)
}

/// Base64 VLQ fields of one segment.
fn vlq(text: &str) -> Option<Vec<i64>> {
    let mut out = Vec::with_capacity(5);
    let (mut value, mut shift) = (0i64, 0u32);
    for c in text.bytes() {
        let digit = base64_digit(c)? as i64;
        value |= (digit & 31) << shift;
        if digit & 32 != 0 {
            shift += 5;
            if shift > 60 {
                return None;
            }
            continue;
        }
        let negative = value & 1 == 1;
        let magnitude = value >> 1;
        out.push(if negative { -magnitude } else { magnitude });
        value = 0;
        shift = 0;
    }
    (shift == 0).then_some(out)
}

fn base64_digit(c: u8) -> Option<u8> {
    Some(match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    })
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        buffer = (buffer << 6) | u32::from(base64_digit(c)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// For tests of this crate: TypeScript 5.9 `--sourceMap` output (CommonJS) for:
/// ```ts
/// export function addVat(net: number, rate = 0.2): number {
///   return Math.round(net * (1 + rate) * 100) / 100;
/// }
///
/// export function failing(): never {
///   throw new Error("core failed");
/// }
/// ```
/// The generated `return` is on line 6 and the `throw` on line 9.
#[cfg(test)]
pub(crate) const TEST_MAP: &str = r#"{"version":3,"file":"index.js","sourceRoot":"","sources":["../src/index.ts"],"names":[],"mappings":";;AAAA,wBAEC;AAED,0BAEC;AAND,SAAgB,MAAM,CAAC,GAAW,EAAE,IAAI,GAAG,GAAG;IAC5C,OAAO,IAAI,CAAC,KAAK,CAAC,GAAG,GAAG,CAAC,CAAC,GAAG,IAAI,CAAC,GAAG,GAAG,CAAC,GAAG,GAAG,CAAC;AAClD,CAAC;AAED,SAAgB,OAAO;IACrB,MAAM,IAAI,KAAK,CAAC,aAAa,CAAC,CAAC;AACjC,CAAC"}"#;

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = TEST_MAP;

    #[test]
    fn the_map_is_tsc_output() {
        assert!(MAP.starts_with("{\"version\":3"));
    }

    #[test]
    fn generated_positions_map_back_and_forth() {
        let map = SourceMap::parse(MAP, Path::new("/p/dist")).unwrap();
        let source = Path::new("/p/src/index.ts");
        assert_eq!(map.sources, [source]);
        let at = |line, column| {
            let o = map.original(line, column).unwrap();
            assert_eq!(o.path, source);
            (o.line, o.column)
        };
        assert_eq!(at(6, 5), (2, 3), "the return statement");
        assert_eq!(at(9, 5), (6, 3), "the throw statement");
        assert_eq!(map.generated(source, 6), Some(9));
        assert_eq!(map.original(99, 1), None);
    }

    #[test]
    fn vlq_and_base64_decode() {
        assert_eq!(vlq("AAAA"), Some(vec![0, 0, 0, 0]));
        assert_eq!(vlq("D"), Some(vec![-1]));
        assert_eq!(vlq("gB"), Some(vec![16]));
        assert_eq!(vlq("g"), None, "a continuation with no end");
        assert_eq!(base64("aGk=").unwrap(), b"hi");
        assert!(SourceMap::parse(r#"{"version":2}"#, Path::new("/")).is_err());
        assert!(
            SourceMap::parse(
                r#"{"version":3,"sources":[],"mappings":"!"}"#,
                Path::new("/")
            )
            .is_err()
        );
    }

    #[test]
    fn inline_and_file_maps_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let js = dir.path().join("a.js");
        let encoded = "eyJ2ZXJzaW9uIjozLCJzb3VyY2VzIjpbImEudHMiXSwibWFwcGluZ3MiOiJBQUFBIn0=";
        std::fs::write(
            &js,
            format!("x;\n//# sourceMappingURL=data:application/json;base64,{encoded}\n"),
        )
        .unwrap();
        let map = for_generated(&js).unwrap().unwrap();
        assert_eq!(map.sources, [dir.path().join("a.ts")]);
        std::fs::write(&js, "x;\n//# sourceMappingURL=a.js.map\n").unwrap();
        std::fs::write(dir.path().join("a.js.map"), MAP).unwrap();
        assert!(for_generated(&js).unwrap().is_ok());
        std::fs::write(&js, "x;\n//# sourceMappingURL=https://example.com/a.map\n").unwrap();
        assert!(for_generated(&js).unwrap().is_err(), "never fetched");
        std::fs::write(&js, "x;\n").unwrap();
        assert!(for_generated(&js).is_none());
    }
}
