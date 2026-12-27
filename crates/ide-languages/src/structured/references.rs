//! Values of a structured file that name something else (DS-014): a key of
//! the same file (`depends_on: [db]` names a service), or another file
//! (`dockerfile: web.Dockerfile`). Which ones is data an extension brings;
//! nothing here knows a file format's meaning.

use std::ops::Range;

use super::{Analysis, Kind, Segment};

/// One step of a pattern such as `services/*/depends_on/[]`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Key(String),
    /// `*`: any key.
    AnyKey,
    /// `[]`: any item of a list.
    Item,
    /// `{key}`, only at the end: the key itself is what names something.
    TheKey,
}

/// Where a value stands, as a manifest writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Step>);

/// Most steps of a pattern.
pub const MAX_STEPS: usize = 16;

impl Pattern {
    /// Steps between `/`: a key, `*`, `[]`, and at the end `{key}`.
    pub fn parse(text: &str) -> Result<Self, String> {
        let steps: Vec<Step> = text
            .split('/')
            .map(|step| match step {
                "*" => Ok(Step::AnyKey),
                "[]" => Ok(Step::Item),
                "{key}" => Ok(Step::TheKey),
                "" => Err(format!("`{text}` has an empty step")),
                _ if step.contains(['*', '[', ']', '{', '}']) => {
                    Err(format!("`{step}` is not a key, `*`, `[]` or `{{key}}`"))
                }
                _ => Ok(Step::Key(step.to_owned())),
            })
            .collect::<Result<_, _>>()?;
        if steps.len() > MAX_STEPS {
            return Err(format!("`{text}` has more than {MAX_STEPS} steps"));
        }
        if steps.iter().rev().skip(1).any(|s| *s == Step::TheKey) {
            return Err(format!("`{text}`: `{{key}}` stands only at the end"));
        }
        Ok(Self(steps))
    }

    fn of_key(&self) -> bool {
        self.0.last() == Some(&Step::TheKey)
    }

    /// Whether the value at `path` (or the key that ends it) is meant.
    fn matches(&self, path: &[Segment], key: bool) -> bool {
        self.of_key() == key
            && self.0.len() == path.len()
            && self.0.iter().zip(path).all(|(step, at)| match (step, at) {
                (Step::Key(k), Segment::Key(name)) => k == name,
                (Step::AnyKey | Step::TheKey, Segment::Key(_))
                | (Step::Item, Segment::Index(_)) => true,
                _ => false,
            })
    }
}

/// Which part of a value counts, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    /// Only a value that begins with this; the rest counts.
    pub after: Option<String>,
    /// Only what stands before the first of this.
    pub until: Option<String>,
    /// Not when this key stands beside the value.
    pub unless: Option<String>,
}

/// Values that name a key of the object `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRule {
    pub from: Vec<Pattern>,
    /// Keys from the top of the file.
    pub to: Vec<String>,
    pub part: Part,
}

/// Values that name a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRule {
    pub from: Vec<Pattern>,
    pub part: Part,
    /// The key beside the value that names the folder it is relative to.
    pub folder: Option<String>,
    /// What to open when the value names a folder. `{key}` is the value
    /// of that key beside it.
    pub index: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct References {
    pub names: Vec<NameRule>,
    pub files: Vec<FileRule>,
}

/// A name in the file: which object has the key, and where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name<'a> {
    pub to: &'a [String],
    pub name: String,
    pub range: Range<usize>,
}

/// A value that names a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileValue {
    pub value: String,
    pub folder: Option<String>,
    pub index: Vec<String>,
}

/// The text of `node` or its key, and where its first char stands.
fn written(a: &Analysis, node: usize, key: bool) -> Option<(&str, Range<usize>)> {
    let n = &a.nodes[node];
    let (text, range) = if key {
        let key = n.key.as_ref()?;
        (key.name.as_str(), key.range.clone())
    } else if n.kind == Kind::String {
        (n.value.as_deref()?, n.range.clone())
    } else {
        return None;
    };
    // In quotes both ends are one char more; with escapes the places
    // inside are unknown and all of it counts.
    let quoted = range.len() == text.chars().count() + 2;
    Some((
        text,
        if quoted {
            range.start + 1..range.end - 1
        } else {
            range
        },
    ))
}

/// The scalar text of the key `name` beside `node`.
fn beside<'a>(a: &'a Analysis, node: usize, name: &str) -> Option<&'a str> {
    let other = a.member(a.nodes[node].parent?, name)?;
    a.nodes[other].value.as_deref()
}

fn part(a: &Analysis, node: usize, key: bool, part: &Part) -> Option<(String, Range<usize>)> {
    if let Some(other) = &part.unless
        && a.nodes[node]
            .parent
            .is_some_and(|p| a.member(p, other).is_some())
    {
        return None;
    }
    let (text, range) = written(a, node, key)?;
    let exact = range.len() == text.chars().count();
    let rest = match &part.after {
        Some(after) => text.strip_prefix(after.as_str())?,
        None => text,
    };
    let name = match &part.until {
        Some(until) => rest.split(until.as_str()).next().unwrap_or(rest),
        None => rest,
    };
    if name.is_empty() {
        return None;
    }
    let start = range.start + text.chars().count() - rest.chars().count();
    let range = if exact {
        start..start + name.chars().count()
    } else {
        range
    };
    Some((name.to_owned(), range))
}

/// Which side of `node` holds `offset`: its key (`true`) or its value.
fn side(a: &Analysis, node: usize, offset: usize) -> bool {
    a.nodes[node]
        .key
        .as_ref()
        .is_some_and(|k| k.range.start <= offset && offset <= k.range.end)
}

/// The object `to` names in the first document.
fn object(a: &Analysis, to: &[String]) -> Option<usize> {
    to.iter()
        .try_fold(*a.documents.first()?, |node, key| a.member(node, key))
        .map(|node| a.resolve(node))
        .filter(|node| a.nodes[*node].kind == Kind::Object)
}

impl References {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.files.is_empty()
    }

    /// The name at `offset`: where it is used, or its key.
    pub fn name_at(&self, a: &Analysis, offset: usize) -> Option<Name<'_>> {
        let node = a.node_at(offset)?;
        let key = side(a, node, offset);
        if let Some(used) = self.name_of(a, node, key)
            && used.range.start <= offset
            && offset <= used.range.end
        {
            return Some(used);
        }
        // Its own key, in the object the rules look in.
        let own = a.nodes[node].key.as_ref().filter(|_| key)?;
        let parent = a.nodes[node].parent?;
        let rule = self
            .names
            .iter()
            .find(|r| object(a, &r.to) == Some(parent))?;
        Some(Name {
            to: &rule.to,
            name: own.name.clone(),
            range: own.range.clone(),
        })
    }

    fn name_of(&self, a: &Analysis, node: usize, key: bool) -> Option<Name<'_>> {
        let path = a.path_of(node);
        self.names
            .iter()
            .filter(|r| r.from.iter().any(|p| p.matches(&path, key)))
            .find_map(|r| {
                let (name, range) = part(a, node, key, &r.part)?;
                Some(Name {
                    to: &r.to,
                    name,
                    range,
                })
            })
    }

    /// Where the key `name` of the object `to` is written.
    pub fn definition(a: &Analysis, to: &[String], name: &str) -> Option<Range<usize>> {
        let node = a.member(object(a, to)?, name)?;
        a.nodes[node].key.as_ref().map(|k| k.range.clone())
    }

    /// Everywhere the key `name` of `to` is used, in the file's order.
    pub fn uses(&self, a: &Analysis, to: &[String], name: &str) -> Vec<Range<usize>> {
        let mut out: Vec<Range<usize>> = (0..a.nodes.len())
            .flat_map(|node| [(node, true), (node, false)])
            // Cheap first: most nodes do not have the name in them.
            .filter(|&(node, key)| written(a, node, key).is_some_and(|(t, _)| t.contains(name)))
            .filter_map(|(node, key)| self.name_of(a, node, key))
            .filter(|used| used.to == to && used.name == name)
            .map(|used| used.range)
            .collect();
        out.sort_by_key(|r| r.start);
        out
    }

    /// The file named at `offset`.
    pub fn file_at(&self, a: &Analysis, offset: usize) -> Option<FileValue> {
        let node = a.node_at(offset)?;
        if side(a, node, offset) {
            return None;
        }
        let path = a.path_of(node);
        self.files
            .iter()
            .filter(|r| r.from.iter().any(|p| p.matches(&path, false)))
            .find_map(|r| {
                let (value, _) = part(a, node, false, &r.part)?;
                let index = r.index.iter().filter_map(|name| {
                    match name.strip_prefix('{').and_then(|n| n.strip_suffix('}')) {
                        Some(key) => beside(a, node, key).map(str::to_owned),
                        None => Some(name.clone()),
                    }
                });
                Some(FileValue {
                    value,
                    folder: r
                        .folder
                        .as_ref()
                        .and_then(|key| beside(a, node, key))
                        .map(str::to_owned),
                    index: index.collect(),
                })
            })
    }

    /// The names that fit at `path`: a value there, or a new key of the
    /// object there. `line` is the line up to what is being typed, whose
    /// end must hold a rule's `after`.
    pub fn proposals(
        &self,
        a: &Analysis,
        path: &[Segment],
        key: bool,
        before: &str,
    ) -> Vec<String> {
        let mut path = path.to_vec();
        if key {
            path.push(Segment::Key(String::new()));
        }
        // A list item that is only begun may not be in the path yet.
        let mut item = path.clone();
        item.push(Segment::Index(0));
        let mut out = Vec::new();
        for rule in &self.names {
            let fits = rule
                .from
                .iter()
                .any(|p| p.matches(&path, key) || (!key && p.matches(&item, false)));
            let after = rule.part.after.as_deref().unwrap_or_default();
            if !fits || !before.ends_with(after) {
                continue;
            }
            let Some(object) = object(a, &rule.to) else {
                continue;
            };
            for child in &a.nodes[object].children {
                if let Some(k) = &a.nodes[*child].key
                    && !out.contains(&k.name)
                {
                    out.push(k.name.clone());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structured::{Format, Limits, analyze};

    fn patterns(from: &[&str]) -> Vec<Pattern> {
        from.iter().map(|p| Pattern::parse(p).unwrap()).collect()
    }

    fn rule(from: &[&str], to: &str, part: Part) -> NameRule {
        NameRule {
            from: patterns(from),
            to: to.split('/').map(str::to_owned).collect(),
            part,
        }
    }

    fn rules() -> References {
        let text = |t: &str| Some(t.to_owned());
        References {
            names: vec![
                rule(
                    &["jobs/*/needs", "jobs/*/needs/[]", "jobs/*/when/{key}"],
                    "jobs",
                    Part::default(),
                ),
                rule(
                    &["jobs/*/share"],
                    "jobs",
                    Part {
                        after: text("job:"),
                        until: text("@"),
                        unless: text("other"),
                    },
                ),
            ],
            files: vec![FileRule {
                from: patterns(&["jobs/*/script"]),
                part: Part::default(),
                folder: text("in"),
                index: vec!["{main}".into(), "main.txt".into()],
            }],
        }
    }

    fn read(text: &str) -> Analysis {
        analyze(Format::Yaml, text, Limits::default())
    }

    /// The char after the first `before`.
    fn after(text: &str, before: &str) -> usize {
        text[..text.find(before).unwrap() + before.len()]
            .chars()
            .count()
    }

    #[test]
    fn a_pattern_says_what_is_wrong_with_it() {
        for bad in ["", "a//b", "a/b*", "a/{key}/b", "a/{x}"] {
            assert!(Pattern::parse(bad).is_err(), "{bad}");
        }
        assert!(Pattern::parse(&["a"; MAX_STEPS].join("/")).is_ok());
        assert!(Pattern::parse(&["a"; MAX_STEPS + 1].join("/")).is_err());
    }

    #[test]
    fn a_name_is_found_where_it_is_used_and_where_it_is_written() {
        // Two bytes in one char before the names: places count chars.
        let text = "\
# é
jobs:
  build: {}
  test:
    needs: [build, 'build', gone]
    when:
      build: done
    share: job:build@2
  pack:
    needs: build
    share: job:build
    other: x
  label: build
";
        let (r, a) = (rules(), read(text));
        let chars: Vec<char> = text.chars().collect();
        let written = |range: &Range<usize>| -> String { chars[range.clone()].iter().collect() };
        for caret in [
            "needs: [bu",
            "'bu",
            "when:\n      bu",
            "share: job:bu",
            "jobs:\n  bu",
        ] {
            let name = r.name_at(&a, after(text, caret)).expect(caret);
            assert_eq!(
                (name.name.as_str(), written(&name.range).as_str()),
                ("build", "build")
            );
            let to = References::definition(&a, name.to, &name.name).unwrap();
            assert_eq!(to.start, after(text, "jobs:\n  "));
        }
        // Not in the part that counts, and not where a rule says nothing.
        for caret in ["share: jo", "label: bu", "nee"] {
            let name = r.name_at(&a, after(text, caret));
            assert!(name.is_none_or(|n| n.name != "build"), "{caret}");
        }
        // The last `share` stands beside `other`.
        let to = ["jobs".to_owned()];
        let uses = r.uses(&a, &to, "build");
        assert_eq!(uses.len(), 5);
        assert!(uses.iter().all(|u| written(u) == "build"));
        assert_eq!(References::definition(&a, &to, "gone"), None);
        assert_eq!(r.uses(&a, &to, "gone").len(), 1);
    }

    #[test]
    fn a_file_carries_what_stands_beside_it() {
        let text =
            "jobs:\n  a:\n    script: run\n    in: sub\n    main: go.txt\n  b:\n    script: ./x\n";
        let (r, a) = (rules(), read(text));
        let first = r.file_at(&a, after(text, "script: ru")).unwrap();
        assert_eq!(first.value, "run");
        assert_eq!(first.folder.as_deref(), Some("sub"));
        assert_eq!(first.index, ["go.txt", "main.txt"]);
        let second = r.file_at(&a, after(text, "script: ./")).unwrap();
        assert_eq!(
            (second.folder, second.index),
            (None, vec!["main.txt".into()])
        );
        assert_eq!(r.file_at(&a, after(text, "scri")), None);
    }

    #[test]
    fn names_are_proposed_where_a_rule_looks() {
        let a = read("jobs:\n  build: {}\n  test:\n    needs: build\n");
        let r = rules();
        let key = |k: &str| Segment::Key(k.into());
        let needs = [key("jobs"), key("test"), key("needs")];
        assert_eq!(r.proposals(&a, &needs, false, ""), ["build", "test"]);
        let item = [&needs[..], &[Segment::Index(0)]].concat();
        assert_eq!(r.proposals(&a, &item, false, ""), ["build", "test"]);
        let when = [key("jobs"), key("test"), key("when")];
        assert_eq!(r.proposals(&a, &when, true, ""), ["build", "test"]);
        assert!(r.proposals(&a, &when, false, "").is_empty());
        let share = [key("jobs"), key("test"), key("share")];
        assert!(r.proposals(&a, &share, false, "    share: ").is_empty());
        assert_eq!(r.proposals(&a, &share, false, "    share: job:").len(), 2);
    }
}
