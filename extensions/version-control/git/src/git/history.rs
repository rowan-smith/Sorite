//! Git history, revision details, annotation (blame) and the commit
//! graph.
//!
//! Everything here reads: `log`, `show -s`, `diff-tree --name-status` and
//! `blame --porcelain` under the hardened read policy (no hooks, filters,
//! text conversion or external diff). History is read a page at a time
//! (`--skip`/`-n`); the cursor carries the skip count, the graph lanes and,
//! for a file, its name before the renames seen so far.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::changes::{Git, HEAD, relative, valid_revision};
use super::files::read_bounded;
use crate::diff;
use crate::history::{
    AnnotateTarget, AnnotatedRevision, Annotation, ChangeCountQuery, ChangeCounts, EMPTY_REVISION,
    GraphRow, HistoryPage, HistoryQuery, HistoryScope, Lanes, MAX_ANNOTATED_LINES,
    MAX_CHANGED_FILES, MAX_COUNTED_REVISIONS, MAX_HISTORY_LINES, MAX_MESSAGE_BYTES, MAX_PAGE,
    RevisionChange, RevisionDetail, RevisionInfo, RevisionRef,
};
use crate::model::{Change, Label, VcsError};

const BRANCH: &str = "git.branch";
const REMOTE: &str = "git.remote";
const TAG: &str = "git.tag";
const DETACHED_HEAD: &str = "git.head";

/// Of the file that names the oldest commits of a shallow copy.
const MAX_SHALLOW_BYTES: u64 = 4 * 1024 * 1024;

/// Record start, field separator.
const RS: u8 = 0x1e;
const FS: char = '\u{1f}';
const INFO_FORMAT: &str = "%H%x1f%h%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%D%x1f%s";

struct Cursor {
    skip: usize,
    lanes: Option<Lanes>,
    /// A followed file's name in the revisions still to come.
    path: Option<String>,
    /// A followed file's next page starts at this revision (Git's rename
    /// following does not survive `--skip`).
    from: Option<String>,
}

impl Cursor {
    fn encode(&self) -> String {
        format!(
            "{};{};{};{}",
            self.skip,
            self.lanes.as_ref().map_or("!".into(), Lanes::encode),
            self.from.as_deref().unwrap_or(""),
            self.path.as_deref().unwrap_or("")
        )
    }

    fn decode(text: &str) -> Option<Self> {
        let mut parts = text.splitn(4, ';');
        let skip = parts.next()?.parse().ok()?;
        let lanes = match parts.next()? {
            "!" => None,
            l => Some(Lanes::decode(l)?),
        };
        let from = parts.next()?;
        if from.len() > 64 || !from.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let path = parts.next()?;
        Some(Self {
            skip,
            lanes,
            path: (!path.is_empty()).then(|| path.to_owned()),
            from: (!from.is_empty()).then(|| from.to_owned()),
        })
    }
}

fn join(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn refs(decoration: &str) -> Vec<RevisionRef> {
    let mut out = Vec::new();
    for part in decoration
        .split(", ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let (part, current) = match part.strip_prefix("HEAD -> ") {
            Some(rest) => (rest, true),
            None => (part, false),
        };
        let r = |name: &str, id: &str, label: &str| RevisionRef {
            name: name.to_owned(),
            kind: Label::new(id, label),
            current,
        };
        if part == "HEAD" {
            out.push(RevisionRef {
                current: true,
                ..r("HEAD", DETACHED_HEAD, "Detached HEAD")
            });
        } else if let Some(tag) = part.strip_prefix("tag: refs/tags/") {
            out.push(r(tag, TAG, "Tag"));
        } else if let Some(branch) = part.strip_prefix("refs/heads/") {
            out.push(r(branch, BRANCH, "Branch"));
        } else if let Some(remote) = part.strip_prefix("refs/remotes/")
            && !remote.ends_with("/HEAD")
        {
            out.push(r(remote, REMOTE, "Remote branch"));
        }
    }
    out
}

/// One `INFO_FORMAT` header.
fn info(header: &str) -> Option<RevisionInfo> {
    let f: Vec<&str> = header.splitn(8, FS).collect();
    let [id, short, parents, author, email, time, decoration, subject] = f.as_slice() else {
        return None;
    };
    Some(RevisionInfo {
        id: (*id).to_owned(),
        short_id: (*short).to_owned(),
        parents: parents.split_whitespace().map(str::to_owned).collect(),
        author: clean(author),
        email: clean(email),
        time: time.parse().unwrap_or(0),
        subject: clean(subject),
        refs: refs(decoration),
        path: None,
    })
}

/// `--name-status -z` fields: `(status, old, new)`.
fn name_status(fields: &[&[u8]]) -> Vec<(String, Option<String>, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < fields.len() {
        let status = String::from_utf8_lossy(fields[i]).trim().to_owned();
        if status.is_empty() {
            i += 1;
            continue;
        }
        let two = status.starts_with('R') || status.starts_with('C');
        let need = if two { 3 } else { 2 };
        if i + need > fields.len() {
            break;
        }
        let path = |n: usize| String::from_utf8_lossy(fields[i + n]).into_owned();
        if two {
            out.push((status, Some(path(1)), path(2)));
        } else {
            out.push((status, None, path(1)));
        }
        i += need;
    }
    out
}

fn change_of(status: &str, from: Option<PathBuf>) -> Change {
    match (status.as_bytes().first(), from) {
        (Some(b'R'), Some(from)) => Change::Renamed { from },
        (Some(b'C'), Some(from)) => Change::Copied { from },
        (Some(b'A'), _) => Change::Added,
        (Some(b'D'), _) => Change::Deleted,
        (Some(b'T'), _) => Change::TypeChanged,
        (Some(b'U'), _) => Change::Conflicted,
        _ => Change::Modified,
    }
}

pub(super) fn history(git: &Git<'_>, query: &HistoryQuery) -> Result<HistoryPage, VcsError> {
    query.filter.check()?;
    let limit = query.limit.clamp(1, MAX_PAGE);
    let root = &git.repo.root;
    let mut lines = None;
    let (rel, follow) = match &query.scope {
        HistoryScope::Repository => (None, false),
        HistoryScope::Lines {
            path, start, end, ..
        } => {
            if *start == 0 || end < start || end - start >= MAX_HISTORY_LINES {
                return Err(VcsError::Refused("the line range is not valid".into()));
            }
            let rel = relative(git.repo, path)?;
            // `-L` follows the lines through the file's changes; it does
            // not combine with a path list or `--follow`.
            lines = Some(format!("-L{start},{end}:{rel}"));
            (None, false)
        }
        HistoryScope::Path { path, is_dir } => {
            if path == root {
                (None, false)
            } else {
                (Some(relative(git.repo, path)?), !is_dir)
            }
        }
    };
    let graph = !follow && lines.is_none() && !query.filter.narrows();
    let mut cursor = match &query.cursor {
        Some(text) => Cursor::decode(text)
            .ok_or_else(|| VcsError::Refused("the history cursor is not valid".into()))?,
        None => Cursor {
            skip: 0,
            lanes: graph.then(Lanes::default),
            path: rel.clone().filter(|_| follow),
            from: None,
        },
    };
    let has_head = git.has_head()?;
    if !has_head && !query.filter.all {
        return Ok(HistoryPage::default());
    }
    let format = format!("--format=%x1e{INFO_FORMAT}");
    let skip = format!("--skip={}", cursor.skip);
    let count = format!("-n{}", limit + 1);
    let mut args: Vec<String> = vec![
        "log".into(),
        "--no-color".into(),
        "--decorate=full".into(),
        "-z".into(),
        format,
        skip,
        count,
    ];
    if graph {
        // Children before parents, parents rewritten to listed ones.
        args.push("--topo-order".into());
        args.push("--parents".into());
    }
    if follow {
        args.extend(["--follow", "--name-status", "-M"].map(String::from));
    }
    if let Some(range) = &lines {
        // The revisions only, not the changed lines (Git 2.43+).
        args.push(range.clone());
        args.push("--no-patch".into());
    }
    let text = query.filter.text.trim();
    let author = query.filter.author.trim();
    if !text.is_empty() || !author.is_empty() {
        args.extend(["--regexp-ignore-case", "--fixed-strings"].map(String::from));
    }
    if !text.is_empty() {
        args.push(format!("--grep={text}"));
    }
    if !author.is_empty() {
        args.push(format!("--author={author}"));
    }
    if query.filter.all {
        args.extend(["--branches", "--remotes", "--tags"].map(String::from));
    }
    match &cursor.from {
        // The last revision shown, skipped, under the name it had there.
        Some(from) if follow => args.push(from.clone()),
        _ if has_head => args.push(HEAD.into()),
        _ => {}
    }
    args.push("--".into());
    if follow {
        args.push(cursor.path.clone().unwrap_or_default());
    } else if let Some(rel) = &rel {
        args.push(rel.clone());
    }
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = git.run(&argv)?;

    let mut revisions = Vec::new();
    let mut rows: Option<Vec<GraphRow>> = cursor.lanes.as_ref().map(|_| Vec::new());
    let mut more = false;
    for record in out.split(|b| *b == RS).filter(|r| !r.is_empty()) {
        if revisions.len() == limit {
            more = true;
            break;
        }
        let mut fields = record.split(|b| *b == 0);
        let header = String::from_utf8_lossy(fields.next().unwrap_or_default()).into_owned();
        let Some(mut rev) = info(&header) else {
            continue;
        };
        if follow {
            let rest: Vec<&[u8]> = fields.map(|f| f.strip_prefix(b"\n").unwrap_or(f)).collect();
            let current = cursor.path.clone().unwrap_or_default();
            let mut here = current.clone();
            for (status, old, new) in name_status(&rest) {
                if let Some(old) = old
                    && status.starts_with('R')
                {
                    here = new;
                    cursor.path = Some(old);
                }
            }
            rev.path = Some(join(root, &here));
        }
        if let Some(lanes) = cursor.lanes.as_mut() {
            match lanes.row(&rev.id, &rev.parents) {
                Some(row) => rows.as_mut().expect("with lanes").push(row),
                None => {
                    // Too wide: list the rest without a graph.
                    cursor.lanes = None;
                    rows = None;
                }
            }
        }
        revisions.push(rev);
    }
    if follow {
        cursor.from = revisions.last().map(|r| r.id.clone());
        cursor.skip = 1;
    } else {
        cursor.skip += revisions.len();
    }
    if rows.as_ref().is_some_and(|r| r.len() != revisions.len()) {
        rows = None;
    }
    Ok(HistoryPage {
        graph: rows,
        next: more.then(|| cursor.encode()),
        revisions,
    })
}

/// The first time that Git reads as seconds since 1970, in 1973.
const FIRST_DATE: i64 = 100_000_000;

/// How often files changed, newest revisions first, so that a file counts
/// under the name that it has now.
pub(super) fn change_counts(
    git: &Git<'_>,
    query: &ChangeCountQuery,
) -> Result<ChangeCounts, VcsError> {
    if !git.has_head()? {
        return Ok(ChangeCounts::default());
    }
    let root = &git.repo.root;
    let max = query.max_revisions.clamp(1, MAX_COUNTED_REVISIONS);
    let count = format!("-n{}", max + 1);
    // Git reads a small number as something else than seconds since 1970,
    // `@0` as now. Nothing was under version control then.
    let since = (query.since >= FIRST_DATE).then(|| format!("--since=@{}", query.since));
    let mut args = vec![
        "log",
        "--no-color",
        "--no-merges",
        "-z",
        "--format=%x1e%at",
        "--name-status",
        "-M",
        "-l200",
        &count,
    ];
    args.extend(since.as_deref());
    args.extend([HEAD, "--"]);
    let folder = if query.folder == *root {
        None
    } else {
        Some(relative(git.repo, &query.folder)?)
    };
    args.extend(folder.as_deref());
    let out = git.run(&args)?;

    let mut found = ChangeCounts::default();
    let mut counts: HashMap<String, u32> = HashMap::new();
    // Older names, with the name that the file has now.
    let mut now: HashMap<String, String> = HashMap::new();
    for record in out.split(|b| *b == RS).filter(|r| !r.is_empty()) {
        if found.revisions + found.large == max {
            found.more = true;
            break;
        }
        let mut fields = record.split(|b| *b == 0);
        let time = String::from_utf8_lossy(fields.next().unwrap_or_default());
        found.oldest = time.trim().parse().ok().or(found.oldest);
        let rest: Vec<&[u8]> = fields.map(|f| f.strip_prefix(b"\n").unwrap_or(f)).collect();
        let changes = name_status(&rest);
        let large = changes.len() > query.max_files;
        if large {
            found.large += 1;
        } else {
            found.revisions += 1;
        }
        for (status, old, new) in changes {
            let name = now.get(&new).cloned().unwrap_or_else(|| new.clone());
            if !large {
                *counts.entry(name.clone()).or_default() += 1;
            }
            match old {
                Some(old) if status.starts_with('R') => {
                    now.insert(old, name);
                }
                // Before this, the name was another file's.
                _ if status.starts_with('A') => {
                    now.remove(&new);
                }
                _ => {}
            }
        }
    }
    found.cut = !shallow_commits(git).is_empty();
    found.files = counts
        .into_iter()
        .map(|(name, n)| (join(root, &name), n))
        .collect();
    found.files.sort();
    Ok(found)
}

fn commit_id(git: &Git<'_>, id: &str) -> Result<String, VcsError> {
    if !valid_revision(id) || id.starts_with(':') {
        return Err(VcsError::Refused(format!("`{id}` is not a revision")));
    }
    let spec = format!("{id}^{{commit}}");
    match git.run(&["rev-parse", "--verify", "-q", "--end-of-options", &spec]) {
        Ok(out) => Ok(String::from_utf8_lossy(&out).trim().to_owned()),
        Err(VcsError::Failed(_)) => Err(VcsError::Refused(format!("no revision `{id}` here"))),
        Err(e) => Err(e),
    }
}

pub(super) fn revision(git: &Git<'_>, id: &str) -> Result<RevisionDetail, VcsError> {
    let full = commit_id(git, id)?;
    let format = format!("--format={INFO_FORMAT}%x1f%cn%x1f%ct%x1f%B");
    let out = git.run(&[
        "show",
        "-s",
        "--no-color",
        "--decorate=full",
        &format,
        &full,
    ])?;
    let text = String::from_utf8_lossy(&out);
    let mut parts = text.splitn(11, FS);
    let header: Vec<&str> = parts.by_ref().take(8).collect();
    let info = info(&header.join("\u{1f}"))
        .ok_or_else(|| VcsError::Failed("Git described no revision".into()))?;
    let committer = clean(parts.next().unwrap_or_default());
    let commit_time = parts.next().unwrap_or_default().parse().unwrap_or(0);
    let mut message = parts.next().unwrap_or_default().trim_end().to_owned();
    let message_truncated = message.len() > MAX_MESSAGE_BYTES;
    if message_truncated {
        let mut end = MAX_MESSAGE_BYTES;
        while !message.is_char_boundary(end) {
            end -= 1;
        }
        message.truncate(end);
    }
    let compared_with = info
        .parents
        .first()
        .cloned()
        .unwrap_or_else(|| EMPTY_REVISION.to_owned());
    let diff_out = if info.parents.is_empty() {
        git.run(&[
            "diff-tree",
            "-r",
            "-z",
            "--root",
            "--no-commit-id",
            "--name-status",
            &full,
        ])?
    } else {
        git.run(&[
            "diff-tree",
            "-r",
            "-z",
            "-M",
            "--no-commit-id",
            "--name-status",
            &compared_with,
            &full,
        ])?
    };
    let fields: Vec<&[u8]> = diff_out.split(|b| *b == 0).collect();
    let root = &git.repo.root;
    let mut changes: Vec<RevisionChange> = name_status(&fields)
        .into_iter()
        .map(|(status, old, new)| {
            let old_path = old.map(|o| join(root, &o));
            RevisionChange {
                path: join(root, &new),
                change: change_of(&status, old_path.clone()),
                old_path,
            }
        })
        .collect();
    let changes_truncated = changes.len() > MAX_CHANGED_FILES;
    changes.truncate(MAX_CHANGED_FILES);
    Ok(RevisionDetail {
        info,
        committer,
        commit_time,
        message,
        message_truncated,
        compared_with,
        changes,
        changes_truncated,
    })
}

pub(super) fn annotate(
    git: &Git<'_>,
    path: &Path,
    target: &AnnotateTarget,
) -> Result<Annotation, VcsError> {
    let rel = relative(git.repo, path)?;
    let not_committed = |text: &str| -> Result<Annotation, VcsError> {
        let lines = line_count(text);
        if lines > MAX_ANNOTATED_LINES {
            return Err(VcsError::Refused("the file is too long to annotate".into()));
        }
        Ok(Annotation {
            lines: vec![None; lines],
            revisions: Vec::new(),
        })
    };
    let out = match target {
        AnnotateTarget::Working(contents) => {
            if let Some(text) = contents
                && text.len() > diff::MAX_CONTENT_BYTES
            {
                return Err(VcsError::Refused(
                    "the file is too large to annotate".into(),
                ));
            }
            let committed = git.has_head()? && git.entry(&rel, HEAD)?.is_some();
            if !committed {
                let text = match contents {
                    Some(t) => t.clone(),
                    None => match diff::read_working(path)?.content {
                        diff::Content::Text(t) => t,
                        diff::Content::Missing => String::new(),
                        _ => return Err(VcsError::Refused("the file is not text".into())),
                    },
                };
                return not_committed(&text);
            }
            match contents {
                Some(text) => git.run_input(
                    &[
                        "blame",
                        "--porcelain",
                        "--no-textconv",
                        "--contents",
                        "-",
                        "--",
                        &rel,
                    ],
                    text.clone().into_bytes(),
                )?,
                None => {
                    if std::fs::metadata(path)
                        .is_ok_and(|m| m.len() > diff::MAX_CONTENT_BYTES as u64)
                    {
                        return Err(VcsError::Refused(
                            "the file is too large to annotate".into(),
                        ));
                    }
                    git.run(&["blame", "--porcelain", "--no-textconv", "--", &rel])?
                }
            }
        }
        AnnotateTarget::Revision(rev) => {
            let full = commit_id(git, rev)?;
            if let Some((_, oid)) = git.entry(&rel, &full)? {
                let size: u64 = String::from_utf8_lossy(&git.run(&["cat-file", "-s", &oid])?)
                    .trim()
                    .parse()
                    .unwrap_or(u64::MAX);
                if size > diff::MAX_CONTENT_BYTES as u64 {
                    return Err(VcsError::Refused(
                        "the file is too large to annotate".into(),
                    ));
                }
            } else {
                return Err(VcsError::Refused(format!("{rel} is not in {rev}")));
            }
            git.run(&["blame", "--porcelain", "--no-textconv", &full, "--", &rel])?
        }
    };
    // Blaming the working tree reads it through any filter it names.
    git.confirm_filters()?;
    let mut annotation = parse_blame(&git.repo.root, &out)?;
    // Git gives the oldest commits of a shallow copy every line that is
    // older, in the same words as a first commit's own.
    let oldest = shallow_commits(git);
    for r in &mut annotation.revisions {
        r.cut_off = oldest.contains(&r.id);
    }
    Ok(annotation)
}

/// The oldest commits of a shallow copy; none when it is whole.
fn shallow_commits(git: &Git<'_>) -> HashSet<String> {
    let shallow = git.repo.common_storage.join("shallow");
    let oldest = read_bounded(&shallow, MAX_SHALLOW_BYTES).unwrap_or_default();
    let oldest = String::from_utf8_lossy(&oldest);
    oldest.lines().map(|l| l.trim().to_owned()).collect()
}

fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// `blame --porcelain` output.
fn parse_blame(root: &Path, out: &[u8]) -> Result<Annotation, VcsError> {
    #[derive(Default)]
    struct Meta {
        author: String,
        time: i64,
        subject: String,
        path: String,
        previous: Option<(String, String)>,
    }
    let mut order: Vec<String> = Vec::new();
    let mut meta: HashMap<String, Meta> = HashMap::new();
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut current: Option<String> = None;
    let mut expect_header = true;
    for raw in out.split(|b| *b == b'\n') {
        if raw.first() == Some(&b'\t') {
            expect_header = true;
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        if expect_header {
            let mut parts = line.split(' ');
            let (Some(sha), Some(_orig), Some(final_line)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(final_line) = final_line.parse::<usize>() else {
                continue;
            };
            if !meta.contains_key(sha) {
                order.push(sha.to_owned());
                meta.insert(sha.to_owned(), Meta::default());
            }
            lines.push((final_line, sha.to_owned()));
            if lines.len() > MAX_ANNOTATED_LINES {
                return Err(VcsError::Refused("the file is too long to annotate".into()));
            }
            current = Some(sha.to_owned());
            expect_header = false;
            continue;
        }
        let Some(m) = current.as_ref().and_then(|c| meta.get_mut(c)) else {
            continue;
        };
        let (key, value) = line.split_once(' ').unwrap_or((&line, ""));
        match key {
            "author" => m.author = clean(value),
            "author-time" => m.time = value.parse().unwrap_or(0),
            "summary" => m.subject = clean(value),
            "filename" => m.path = value.to_owned(),
            "previous" => {
                m.previous = value
                    .split_once(' ')
                    .map(|(s, p)| (s.to_owned(), p.to_owned()))
            }
            _ => {}
        }
    }
    let zero = |sha: &str| sha.bytes().all(|b| b == b'0');
    let mut index: HashMap<&str, u32> = HashMap::new();
    let mut revisions = Vec::new();
    for sha in order.iter().filter(|s| !zero(s)) {
        let m = &meta[sha];
        index.insert(sha, revisions.len() as u32);
        revisions.push(AnnotatedRevision {
            id: sha.clone(),
            short_id: sha.chars().take(7).collect(),
            author: m.author.clone(),
            time: m.time,
            subject: m.subject.clone(),
            path: join(root, &m.path),
            previous: m.previous.as_ref().map(|(s, p)| (s.clone(), join(root, p))),
            cut_off: false,
        });
    }
    let total = lines.iter().map(|(n, _)| *n).max().unwrap_or(0);
    let mut out = vec![None; total];
    for (n, sha) in &lines {
        out[n - 1] = index.get(sha.as_str()).copied();
    }
    Ok(Annotation {
        lines: out,
        revisions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decorations_become_refs() {
        let r = refs(
            "HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/stash",
        );
        let names: Vec<(&str, &str, bool)> = r
            .iter()
            .map(|r| (r.name.as_str(), r.kind.id.as_str(), r.current))
            .collect();
        assert_eq!(
            names,
            [
                ("main", BRANCH, true),
                ("v1", TAG, false),
                ("origin/main", REMOTE, false)
            ]
        );
        let detached = refs("HEAD");
        assert_eq!(detached[0].kind.id, DETACHED_HEAD);
    }

    #[test]
    fn cursors_round_trip_and_refuse_garbage() {
        let c = Cursor {
            skip: 200,
            lanes: Some(Lanes::decode("abc,-,def").unwrap()),
            path: Some("dir/a;b.txt".into()),
            from: Some("abc123".into()),
        };
        let again = Cursor::decode(&c.encode()).unwrap();
        assert_eq!(
            (again.skip, again.lanes, again.path, again.from),
            (200, c.lanes.clone(), c.path.clone(), c.from.clone())
        );
        assert!(Cursor::decode("1;!;--all;a").is_none());
        assert!(Cursor::decode("x;;").is_none());
        assert!(Cursor::decode("1;a b;").is_none());
    }

    #[test]
    fn porcelain_blame_is_parsed() {
        let out = b"aaaaaaa1 1 1 2\nauthor A\nauthor-time 10\nsummary first\nfilename a.txt\n\tx\naaaaaaa1 2 2\n\ty\n0000000000000000000000000000000000000000 3 3 1\nauthor Not Committed Yet\nfilename b.txt\n\tz\n";
        let a = parse_blame(Path::new("/r"), out).unwrap();
        assert_eq!(a.lines, vec![Some(0), Some(0), None]);
        assert_eq!(a.revisions.len(), 1);
        assert_eq!(a.revisions[0].subject, "first");
        assert_eq!(a.revisions[0].path, Path::new("/r").join("a.txt"));
    }
}
