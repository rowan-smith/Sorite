//! `git status --porcelain=v2 -z --branch` into the shared status model.

use std::path::{Path, PathBuf};

use crate::model::{Change, FileStatus, Label, StatusReport};

pub(crate) const STAGED: &str = "git.staged";
pub(crate) const UNSTAGED: &str = "git.unstaged";
pub(crate) const SUBMODULE: &str = "git.submodule";

/// Parse porcelain v2 output (`-z`). Paths are joined to `root`. At most
/// `max_files` changes are kept.
pub fn parse(root: &Path, out: &[u8], max_files: usize) -> StatusReport {
    let mut report = StatusReport::default();
    let mut head: Option<String> = None;
    let mut oid: Option<String> = None;
    let mut fields = out.split(|b| *b == 0).peekable();
    let join = |rel: &str| -> PathBuf {
        let mut path = root.to_path_buf();
        for part in rel.split('/') {
            path.push(part);
        }
        path
    };
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        let entry = String::from_utf8_lossy(entry);
        let push = |status: FileStatus, report: &mut StatusReport| {
            if report.files.len() >= max_files {
                report.truncated = true;
            } else {
                report.files.push(status);
            }
        };
        if let Some(header) = entry.strip_prefix("# ") {
            if let Some(value) = header.strip_prefix("branch.head ") {
                head = Some(value.to_owned());
            } else if let Some(value) = header.strip_prefix("branch.oid ") {
                oid = Some(value.to_owned());
            } else if let Some(value) = header.strip_prefix("branch.ab ") {
                let mut parts = value.split(' ');
                let ahead = parts.next().unwrap_or("+0").trim_start_matches('+');
                let behind = parts.next().unwrap_or("-0").trim_start_matches('-');
                report
                    .details
                    .push(Label::new("git.ahead", format!("{ahead} ahead")));
                report
                    .details
                    .push(Label::new("git.behind", format!("{behind} behind")));
            } else if let Some(value) = header.strip_prefix("branch.upstream ") {
                report
                    .details
                    .push(Label::new("git.upstream", value.to_owned()));
            }
            continue;
        }
        let kind = entry.chars().next().unwrap_or(' ');
        match kind {
            '1' | '2' => {
                // 1 XY sub mH mI mW hH hI path
                // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
                let count = if kind == '1' { 9 } else { 10 };
                let parts: Vec<&str> = entry.splitn(count, ' ').collect();
                if parts.len() < count {
                    continue;
                }
                let xy = parts[1].as_bytes();
                let (x, y) = (xy[0], *xy.get(1).unwrap_or(&b'.'));
                let path = join(parts[count - 1]);
                let from = if kind == '2' {
                    fields.next().map(|f| join(&String::from_utf8_lossy(f)))
                } else {
                    None
                };
                let change = change_of(x, y, from);
                let mut states = Vec::new();
                if x != b'.' {
                    states.push(Label::new(STAGED, "Staged"));
                }
                if y != b'.' {
                    states.push(Label::new(UNSTAGED, "Changed in working tree"));
                }
                if parts[2].starts_with('S') {
                    states.push(Label::new(SUBMODULE, "Submodule"));
                }
                push(
                    FileStatus {
                        path,
                        is_dir: false,
                        change,
                        states,
                    },
                    &mut report,
                );
            }
            'u' => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let parts: Vec<&str> = entry.splitn(11, ' ').collect();
                if parts.len() < 11 {
                    continue;
                }
                let label = match parts[1] {
                    "DD" => "Deleted by both",
                    "AU" => "Added by us",
                    "UD" => "Deleted by them",
                    "UA" => "Added by them",
                    "DU" => "Deleted by us",
                    "AA" => "Added by both",
                    _ => "Modified by both",
                };
                push(
                    FileStatus {
                        path: join(parts[10]),
                        is_dir: false,
                        change: Change::Conflicted,
                        states: vec![Label::new("git.conflict", label)],
                    },
                    &mut report,
                );
            }
            '?' | '!' => {
                let rel = &entry[2..];
                let is_dir = rel.ends_with('/');
                let rel = rel.trim_end_matches('/');
                push(
                    FileStatus {
                        path: join(rel),
                        is_dir,
                        change: if kind == '?' {
                            Change::Untracked
                        } else {
                            Change::Ignored
                        },
                        states: Vec::new(),
                    },
                    &mut report,
                );
            }
            _ => {}
        }
    }
    report.head = oid.clone().filter(|o| o != "(initial)");
    report.revision = match (head.as_deref(), oid.as_deref()) {
        (Some("(detached)"), Some(oid)) => {
            Some(format!("detached at {}", oid.get(..7).unwrap_or(oid)))
        }
        (Some(branch), Some("(initial)")) => Some(format!("{branch} (no commits)")),
        (Some(branch), _) => Some(branch.to_owned()),
        _ => None,
    };
    report
}

fn change_of(x: u8, y: u8, from: Option<PathBuf>) -> Change {
    match (x, from) {
        (b'R', Some(from)) => Change::Renamed { from },
        (b'C', Some(from)) => Change::Copied { from },
        (b'A', _) => {
            if y == b'D' {
                Change::Deleted
            } else {
                Change::Added
            }
        }
        _ if x == b'D' || y == b'D' => Change::Deleted,
        _ if x == b'T' || y == b'T' => Change::TypeChanged,
        _ => Change::Modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_v2_records_become_shared_changes() {
        let root = Path::new("/r");
        let out = b"# branch.oid 1234567890abcdef\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
1 .M N... 100644 100644 100644 aaa aaa src/a b.rs\0\
1 A. N... 000000 100644 100644 000 bbb new.rs\0\
2 R. N... 100644 100644 100644 ccc ccc R100 moved.rs\0old.rs\0\
u UU N... 100644 100644 100644 100644 h1 h2 h3 both.rs\0\
? untracked/\0? loose.txt\0";
        let report = parse(root, out, 100);
        assert_eq!(report.revision.as_deref(), Some("main"));
        assert!(report.details.contains(&Label::new("git.ahead", "2 ahead")));
        // Paths are joined per component, so they use the platform's
        // separator.
        let changes: Vec<(std::path::PathBuf, &str)> = report
            .files
            .iter()
            .map(|f| (f.path.clone(), f.change.id()))
            .collect();
        let at = |rel: &str| rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c));
        assert_eq!(
            changes,
            [
                (at("src/a b.rs"), "modified"),
                (at("new.rs"), "added"),
                (at("moved.rs"), "renamed"),
                (at("both.rs"), "conflicted"),
                (at("untracked"), "untracked"),
                (at("loose.txt"), "untracked"),
            ]
        );
        assert_eq!(
            report.files[2].change,
            Change::Renamed { from: at("old.rs") }
        );
        assert_eq!(report.files[0].states[0].id, UNSTAGED);
        assert_eq!(report.files[1].states[0].id, STAGED);
        assert!(report.files[4].is_dir);
    }

    #[test]
    fn detached_and_unborn_heads_are_labelled_and_lists_bounded() {
        let root = Path::new("/r");
        let detached = parse(
            root,
            b"# branch.oid 0123456789abcdef\0# branch.head (detached)\0? a\0? b\0? c\0",
            2,
        );
        assert_eq!(detached.revision.as_deref(), Some("detached at 0123456"));
        assert_eq!(detached.files.len(), 2);
        assert!(detached.truncated);
        let unborn = parse(root, b"# branch.oid (initial)\0# branch.head main\0", 10);
        assert_eq!(unborn.revision.as_deref(), Some("main (no commits)"));
    }
}
