//! TODO Highlights (`sorite.todo-highlights/markers`, P4E-035): words such
//! as `TODO` that a person left in a comment for later.
//!
//! Comments are told from code and text in quotes by the shared lexer, in
//! the languages it reads, and by the language's comment marks elsewhere.
//! In a file without comments, such as plain text, a word counts wherever
//! it stands, and the marker says that it is a guess. The list of a whole
//! folder asks this same provider.

use ide_contracts::decorations::{
    Comments, ComputedDecoration, ComputedKind, Line, MAX_PER_LINE, ScanContext, ScanProvider,
    ScanState, Unresolved, Urgency,
};

use crate::lexical::{self, Event, Reading};

pub const ID: &str = "sorite.todo-highlights/markers";

/// Most words a setting names, and the longest of them.
pub const MAX_WORDS: usize = 32;
pub const MAX_WORD_CHARS: usize = 32;
/// The longest name in the brackets after a word.
const MAX_OWNER_CHARS: usize = 64;

/// The settings that name words, most urgent first, with what they name
/// while unset.
const LISTS: [(&str, Urgency, &str); 3] = [
    ("urgent", Urgency::High, "FIXME"),
    ("words", Urgency::Normal, "TODO, HACK"),
    ("notes", Urgency::Low, ""),
];

const SAMPLE: &str =
    "// TODO(sam): round to the cent\nlet net = 10; // FIXME: no tax\nlet label = \"TODO\";\n";

#[derive(Debug, Default)]
pub struct Markers;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The words looked for. Of two that are the same the more urgent counts.
/// What is not a word of letters, digits, `-` and `_` is left out.
fn words(cx: &ScanContext) -> Vec<(Vec<char>, Urgency)> {
    let any_case = cx.bool("anycase", false);
    let mut found: Vec<(Vec<char>, Urgency)> = Vec::new();
    for (setting, urgency, unset) in LISTS {
        let list = cx.text(setting).unwrap_or_else(|| unset.to_owned());
        for word in list
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|w| !w.is_empty())
            .take(MAX_WORDS)
        {
            let word: Vec<char> = word.chars().take(MAX_WORD_CHARS + 1).collect();
            let fits = word.len() <= MAX_WORD_CHARS
                && word.iter().all(|c| is_word(*c) || *c == '-')
                && word.iter().any(|c| is_word(*c));
            if fits && !found.iter().any(|(w, _)| same(w, &word, any_case)) {
                found.push((word, urgency));
            }
        }
    }
    // `TODO-LATER` before `TODO`.
    found.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    found
}

fn same(a: &[char], b: &[char], any_case: bool) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a == b || (any_case && a.to_lowercase().eq(b.to_lowercase())))
}

/// The end of `(name)` at `at`, or `at`.
fn owner(chars: &[char], at: usize) -> usize {
    if chars.get(at) != Some(&'(') {
        return at;
    }
    let rest = chars[at + 1..].iter().take(MAX_OWNER_CHARS + 1);
    match rest.clone().position(|c| *c == ')') {
        Some(n) if n > 0 => at + n + 2,
        _ => at,
    }
}

/// Where the comments of a line stand, in a language known by its comment
/// marks alone. A text in quotes ends on its line; a quote without an end
/// is an apostrophe.
fn comments(chars: &[char], marks: &Comments, in_block: &mut bool) -> Vec<(usize, usize)> {
    let at = |i: usize, mark: &str| {
        let mut n = 0;
        let fits = mark.chars().enumerate().all(|(k, c)| {
            n += 1;
            chars.get(i + k) == Some(&c)
        });
        (fits && n > 0).then_some(n)
    };
    let mut found = Vec::new();
    let mut from = in_block.then_some(0);
    let mut i = 0;
    while i < chars.len() {
        if let Some(start) = from {
            match marks.block.and_then(|(_, close)| at(i, close)) {
                Some(n) => {
                    i += n;
                    found.push((start, i));
                    from = None;
                }
                None => i += 1,
            }
            continue;
        }
        if let Some(mark) = marks.line
            && at(i, mark).is_some()
            // `a#b` and `https://` are no comments.
            && (i == 0 || (mark != "#" || chars[i - 1].is_whitespace()) && chars[i - 1] != ':')
        {
            found.push((i, chars.len()));
            return found;
        }
        if let Some(n) = marks.block.and_then(|(open, _)| at(i, open)) {
            from = Some(i);
            i += n;
            continue;
        }
        if marks.line.is_some() && matches!(chars[i], '"' | '\'') {
            let quote = chars[i];
            let mut j = i + 1;
            while j < chars.len() && chars[j] != quote {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            if j < chars.len() {
                i = j;
            }
        }
        i += 1;
    }
    *in_block = from.is_some();
    found.extend(from.map(|start| (start, chars.len())));
    found
}

fn rules(language: &str) -> Option<&'static lexical::Rules> {
    lexical::rules(match language {
        "javascriptreact" => "javascript",
        "typescriptreact" => "typescript",
        other => other,
    })
}

impl ScanProvider for Markers {
    fn id(&self) -> &str {
        ID
    }

    fn applies_to(&self, _language: &str) -> bool {
        true
    }

    fn preview(&self) -> Option<(&'static str, &'static str)> {
        Some(("rust", SAMPLE))
    }

    fn initial(&self, _cx: &ScanContext) -> ScanState {
        ScanState::default()
    }

    fn scan(
        &self,
        cx: &ScanContext,
        line: Line,
        state: &mut ScanState,
        out: Option<&mut Vec<ComputedDecoration>>,
    ) -> Result<(), Unresolved> {
        let chars: Vec<char> = line.text.chars().collect();
        let mut sure = true;
        let places = if let Some(rules) = rules(cx.language) {
            let readings = lexical::decode(state.bytes()).ok_or(Unresolved)?;
            let (next, events) = match lexical::line(rules, &chars, &readings, [false; 3]) {
                Some(read) => read,
                // Too many ways to read it: this line counts as it stands,
                // and the next begins as code.
                None => {
                    sure = false;
                    let all = Event::Comment {
                        from: 0,
                        to: chars.len(),
                    };
                    (vec![Reading::start()], vec![all])
                }
            };
            *state = ScanState::new(lexical::encode(&next).ok_or(Unresolved)?)?;
            events
                .iter()
                .filter_map(|e| match e {
                    Event::Comment { from, to } => Some((*from, *to)),
                    _ => None,
                })
                .collect()
        } else if cx.comments.line.is_some() || cx.comments.block.is_some() {
            let mut in_block = !state.bytes().is_empty();
            let found = comments(&chars, &cx.comments, &mut in_block);
            *state = ScanState::new(vec![1; usize::from(in_block)])?;
            found
        } else {
            sure = false;
            vec![(0, chars.len())]
        };
        let Some(out) = out else {
            return Ok(());
        };
        let anywhere = cx.bool("anywhere", false);
        if places.is_empty() && !anywhere {
            return Ok(());
        }
        let (words, any_case) = (words(cx), cx.bool("anycase", false));
        let mut i = 0;
        let mut count = 0;
        while i < chars.len() && count < MAX_PER_LINE {
            if !is_word(chars[i]) || (i > 0 && is_word(chars[i - 1])) {
                i += 1;
                continue;
            }
            let found = words.iter().find(|(w, _)| {
                chars
                    .get(i..i + w.len())
                    .is_some_and(|c| same(c, w, any_case))
                    && !chars.get(i + w.len()).is_some_and(|c| is_word(*c))
            });
            let Some((word, urgency)) = found else {
                i += 1;
                continue;
            };
            let end = i + word.len();
            let place = places.iter().find(|(from, to)| (*from..*to).contains(&i));
            if place.is_some() || anywhere {
                let to = owner(&chars, end);
                let (first, last) = *place.unwrap_or(&(0, chars.len()));
                let count_of = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
                out.push(ComputedDecoration {
                    range: line.start + i..line.start + to,
                    kind: ComputedKind::Marker {
                        urgency: *urgency,
                        sure: sure && place.is_some(),
                        before: count_of(i - first),
                        after: count_of(last.saturating_sub(to)),
                    },
                });
                count += 1;
            }
            i = end;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    /// The markers of `text` as `line:words`, `!` urgent, `-` a note, `?` a
    /// guess.
    fn found(language: &str, marks: Comments, set: &[(&str, &str)], text: &str) -> Vec<String> {
        let settings = |key: &str| {
            let value = set.iter().find(|(k, _)| *k == key)?.1;
            Some(match value {
                "true" => SettingValue::Bool(true),
                text => SettingValue::Text(text.into()),
            })
        };
        let cx = ScanContext {
            language,
            tab_size: 4,
            comments: marks,
            settings: &settings,
        };
        let mut state = Markers.initial(&cx);
        let mut all = Vec::new();
        for (number, line) in text.lines().enumerate() {
            let mut out = Vec::new();
            let text = Line {
                number,
                text: line,
                start: 0,
            };
            Markers.scan(&cx, text, &mut state, Some(&mut out)).unwrap();
            for d in out {
                let ComputedKind::Marker { urgency, sure, .. } = d.kind else {
                    panic!("{d:?}")
                };
                let word: String = line.chars().take(d.range.end).skip(d.range.start).collect();
                let mark = match urgency {
                    Urgency::High => "!",
                    Urgency::Normal => "",
                    Urgency::Low => "-",
                };
                all.push(format!(
                    "{number}:{word}{mark}{}",
                    if sure { "" } else { "?" }
                ));
            }
        }
        all
    }

    const NONE: Comments = Comments {
        line: None,
        block: None,
    };

    #[test]
    fn only_comments_count_in_code() {
        let rust = "// TODO(sam): a\nlet todo = \"TODO\"; // FIXME\n/* x\n  HACK y */ let TODO = 1;\nlet s = r#\"// TODO\"#;\n";
        assert_eq!(
            found("rust", NONE, &[], rust),
            ["0:TODO(sam)", "1:FIXME!", "3:HACK"]
        );
        let all = found("rust", NONE, &[("anywhere", "true")], rust);
        assert_eq!(
            all,
            [
                "0:TODO(sam)",
                "1:TODO?",
                "1:FIXME!",
                "3:HACK",
                "3:TODO?",
                "4:TODO?"
            ]
        );
        let js = "const a = `\n// TODO\n${ b /* TODO */ }`; // TODO\nconst r = /\\/\\/ TODO/;\n";
        assert_eq!(
            found("typescriptreact", NONE, &[], js),
            ["2:TODO", "2:TODO"]
        );
        let python = "x = '# TODO'  # TODO\n\"\"\"\n# TODO\n\"\"\"\n";
        assert_eq!(found("python", NONE, &[], python), ["0:TODO"]);
    }

    #[test]
    fn comment_marks_decide_where_no_lexer_reads() {
        let hash = Comments {
            line: Some("#"),
            block: None,
        };
        let yaml = "a: 'x # TODO'\nb: don't # TODO\nc: a#TODO\n# FIXME\nurl: \"TODO\" # HACK\n";
        assert_eq!(
            found("yaml", hash, &[], yaml),
            ["1:TODO", "3:FIXME!", "4:HACK"]
        );
        let html = Comments {
            line: None,
            block: Some(("<!--", "-->")),
        };
        let page = "<p>TODO \"</p> <!-- TODO\n HACK --> TODO <!-- FIXME --><b>\n";
        assert_eq!(
            found("html", html, &[], page),
            ["0:TODO", "1:HACK", "1:FIXME!"]
        );
        let scss = Comments {
            line: Some("//"),
            block: Some(("/*", "*/")),
        };
        let style = "a { b: url(https://TODO) } // TODO\n/* TODO */ c {} \n";
        assert_eq!(found("scss", scss, &[], style), ["0:TODO", "1:TODO"]);
    }

    #[test]
    fn plain_text_is_a_guess() {
        assert_eq!(
            found("plaintext", NONE, &[], "TODO: buy\nTODOS\nmy_TODO\n"),
            ["0:TODO?"]
        );
    }

    #[test]
    fn words_are_the_persons_and_bounded() {
        let set = [
            ("urgent", "BUG, FIXME"),
            ("words", "TODO TODO-LATER, bad!word"),
            ("notes", "NOTE,TODO"),
            ("anycase", "true"),
        ];
        let text = "// bug todo-later Todo Note bad!word (x) HACK\n";
        assert_eq!(
            found("rust", NONE, &set, text),
            ["0:bug!", "0:todo-later", "0:Todo", "0:Note-"]
        );
        let long = "X".repeat(MAX_WORD_CHARS + 1);
        let set = [("words", long.as_str())];
        assert!(found("rust", NONE, &set, &format!("// {long}\n")).is_empty());
        // No words at all is a choice too.
        let none = [("urgent", ""), ("words", "")];
        assert!(found("rust", NONE, &none, "// TODO FIXME\n").is_empty());
    }

    #[test]
    fn an_owner_is_a_short_name_in_brackets() {
        let text = format!(
            "// TODO(a.b@c #12): x\n// TODO() x\n// TODO (sam)\n// TODO(open\n// TODO({})\n",
            "n".repeat(MAX_OWNER_CHARS + 1)
        );
        assert_eq!(
            found("rust", NONE, &[], &text),
            ["0:TODO(a.b@c #12)", "1:TODO", "2:TODO", "3:TODO", "4:TODO"]
        );
    }
}
