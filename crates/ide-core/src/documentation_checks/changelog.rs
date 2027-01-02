//! What changed between two releases, from the first lines of revisions.
//! A release holds what its tag reaches and no earlier tag does, so work
//! that was merged later is in the release that it came with.

use std::collections::HashMap;

use ide_vcs::RevisionInfo;

/// What a change is for the people who use the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Added,
    Changed,
    Removed,
    Fixed,
    /// The first line names no kind.
    Other,
    /// Documentation, tests, builds: nothing that users of a program see.
    Internal,
}

/// A revision as a line of a changelog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    /// What it is about: `parser` in `fix(parser): …`.
    pub scope: Option<String>,
    pub text: String,
    /// Marked with `!`.
    pub breaking: bool,
    pub id: String,
    pub short_id: String,
    pub time: i64,
}

/// A tag, or what came after the last one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// `None` after the last tag.
    pub name: Option<String>,
    pub time: i64,
    /// The newest first. Merges are not among them.
    pub entries: Vec<Entry>,
}

/// The first line of a revision by the rules of Conventional Commits.
pub fn entry(revision: &RevisionInfo) -> Entry {
    let subject = revision.subject.trim();
    let (kind, scope, breaking, text) =
        conventional(subject).unwrap_or((Kind::Other, None, false, subject));
    Entry {
        kind,
        scope: scope.map(str::to_owned),
        text: text.to_owned(),
        breaking,
        id: revision.id.clone(),
        short_id: revision.short_id.clone(),
        time: revision.time,
    }
}

fn conventional(subject: &str) -> Option<(Kind, Option<&str>, bool, &str)> {
    let (head, text) = subject.split_once(": ")?;
    let (head, breaking) = match head.strip_suffix('!') {
        Some(h) => (h, true),
        None => (head, false),
    };
    let (word, scope) = match head.split_once('(') {
        Some((word, scope)) => (word, Some(scope.strip_suffix(')')?)),
        None => (head, None),
    };
    let kind = match word.to_ascii_lowercase().as_str() {
        "feat" | "feature" | "add" => Kind::Added,
        "fix" | "bugfix" | "hotfix" => Kind::Fixed,
        "perf" | "refactor" | "change" | "revert" => Kind::Changed,
        "remove" => Kind::Removed,
        "docs" | "doc" | "test" | "tests" | "chore" | "ci" | "build" | "style" => Kind::Internal,
        _ => return None,
    };
    let scope = scope.map(str::trim).filter(|s| !s.is_empty());
    Some((kind, scope, breaking, text.trim()))
}

/// `revisions`, the newest first, by release. The first has no name when
/// something came after the last tag.
pub fn releases(revisions: &[RevisionInfo]) -> Vec<Release> {
    let at: HashMap<&str, usize> = (revisions.iter().enumerate())
        .map(|(n, r)| (r.id.as_str(), n))
        .collect();
    let tag = |r: &RevisionInfo| {
        let tags = r.refs.iter().filter(|f| f.kind.id.ends_with(".tag"));
        let names: Vec<&str> = tags.map(|f| f.name.as_str()).collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let mut of: Vec<Option<usize>> = vec![None; revisions.len()];
    let mut out = Vec::new();
    // The oldest tag first: what it reaches is its own.
    for (n, revision) in revisions.iter().enumerate().rev() {
        let Some(name) = tag(revision) else {
            continue;
        };
        let mut open = vec![n];
        while let Some(n) = open.pop() {
            if of[n].is_none() {
                of[n] = Some(out.len());
                let parents = revisions[n].parents.iter();
                open.extend(parents.filter_map(|p| at.get(p.as_str())));
            }
        }
        out.push(Release {
            name: Some(name),
            time: revision.time,
            entries: Vec::new(),
        });
    }
    let mut after = Release {
        name: None,
        time: revisions.first().map_or(0, |r| r.time),
        entries: Vec::new(),
    };
    for (revision, of) in revisions.iter().zip(of) {
        if revision.parents.len() > 1 {
            continue;
        }
        let release = of.map_or(&mut after, |n| &mut out[n]);
        release.entries.push(entry(revision));
    }
    if !after.entries.is_empty() {
        out.push(after);
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn revision(id: &str, parents: &[&str], subject: &str, tags: &[&str]) -> RevisionInfo {
        let tag = |t: &&str| ide_vcs::RevisionRef {
            name: (*t).into(),
            kind: ide_vcs::Label::new("git.tag", "tag"),
            current: false,
        };
        RevisionInfo {
            id: id.into(),
            short_id: id.into(),
            parents: parents.iter().map(|p| (*p).into()).collect(),
            author: String::new(),
            email: String::new(),
            time: 7,
            subject: subject.into(),
            refs: tags.iter().map(tag).collect(),
            path: None,
        }
    }

    #[test]
    fn a_release_has_what_its_tag_reaches() {
        // `side` is older than the tag and was merged after it.
        let all = [
            revision("m", &["t2", "side"], "Merge side", &[]),
            revision("t2", &["t1"], "feat: two", &["v1", "latest"]),
            revision("side", &["first"], "fix(api)!: side", &[]),
            revision("t1", &["first"], "Words", &[]),
            revision("first", &[], "feat: one", &["v0"]),
        ];
        let found = releases(&all);
        let said: Vec<(Option<&str>, Vec<&str>)> = (found.iter())
            .map(|r| {
                let texts = r.entries.iter().map(|e| e.text.as_str()).collect();
                (r.name.as_deref(), texts)
            })
            .collect();
        assert_eq!(
            said,
            [
                (None, vec!["side"]),
                (Some("v1, latest"), vec!["two", "Words"]),
                (Some("v0"), vec!["one"]),
            ]
        );
        let side = &found[0].entries[0];
        assert_eq!((side.kind, side.breaking), (Kind::Fixed, true));
        assert_eq!(side.scope.as_deref(), Some("api"));
        assert_eq!(found[1].entries[1].kind, Kind::Other);
    }

    #[test]
    fn first_lines_are_read_by_the_rules() {
        let of = |s: &str| {
            let e = entry(&revision("a", &[], s, &[]));
            (e.kind, e.scope, e.text)
        };
        assert_eq!(of("docs: x"), (Kind::Internal, None, "x".into()));
        assert_eq!(
            of("PERF(a b): x"),
            (Kind::Changed, Some("a b".into()), "x".into())
        );
        for plain in ["Note: x", "fix it", "feat(x: y", "http://a: b", ""] {
            assert_eq!(of(plain), (Kind::Other, None, plain.into()));
        }
    }
}
