//! The build stages of a file and the names it defines: stages, `ARG` and
//! `ENV`, with every place that uses them.

use std::ops::Range;

use ide_language_api::analysis::NamedSymbol;

use crate::parse::{File, Instruction};

/// One `FROM` and what follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// Where its `FROM` stands in [`File::instructions`].
    pub from: usize,
    pub image: Option<Range<usize>>,
    /// The word `AS`, and the name after it.
    pub named: Option<(Range<usize>, Range<usize>)>,
    /// The earlier stage it goes on from.
    pub parent: Option<usize>,
}

/// `NAME=value` of an `ARG`, `ENV` or `LABEL`, or the old `NAME value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub name: Range<usize>,
    pub value: Option<Range<usize>>,
}

/// The stage each instruction belongs to; `None` above the first `FROM`.
pub fn stages(text: &str, file: &File) -> Vec<Stage> {
    let mut out: Vec<Stage> = Vec::new();
    for (i, one) in file.instructions.iter().enumerate() {
        if one.name != "FROM" {
            continue;
        }
        let image = one.words.first().cloned();
        let named = match (one.words.get(1), one.words.get(2)) {
            (Some(r#as), Some(name)) if text[r#as.clone()].eq_ignore_ascii_case("as") => {
                Some((r#as.clone(), name.clone()))
            }
            _ => None,
        };
        let parent = image
            .as_ref()
            .and_then(|image| stage_named(text, &out, &text[image.clone()]));
        out.push(Stage {
            from: i,
            image,
            named,
            parent,
        });
    }
    out
}

/// The last of `stages` with this name. Names differ by more than case.
pub fn stage_named(text: &str, stages: &[Stage], name: &str) -> Option<usize> {
    stages.iter().rposition(|s| {
        s.named
            .as_ref()
            .is_some_and(|(_, n)| text[n.clone()].eq_ignore_ascii_case(name))
    })
}

/// The stage of instruction `at`.
pub fn stage_of(stages: &[Stage], at: usize) -> Option<usize> {
    stages.iter().rposition(|s| s.from <= at)
}

/// What an `ARG`, `ENV` or `LABEL` names. The old form without `=` names
/// one thing, whose value is the rest of the line.
pub fn pairs(text: &str, one: &Instruction) -> Vec<Pair> {
    let Some(first) = one.words.first() else {
        return Vec::new();
    };
    if one.name != "ARG" && !text[first.clone()].contains('=') {
        let value = one
            .words
            .get(1)
            .zip(one.words.last())
            .map(|(a, b)| a.start..b.end);
        return vec![Pair {
            name: first.clone(),
            value,
        }];
    }
    one.words
        .iter()
        .map(|w| match text[w.clone()].find('=') {
            Some(i) => Pair {
                name: w.start..w.start + i,
                value: Some(w.start + i + 1..w.end),
            },
            None => Pair {
                name: w.clone(),
                value: None,
            },
        })
        .filter(|p| !p.name.is_empty())
        .collect()
}

/// `$NAME` and `${NAME…}` in `range`: only the names. Nothing between
/// single quotes, and nothing behind the escape character.
pub fn variables(text: &str, range: Range<usize>, escape: char) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut single = false;
    let mut double = false;
    let mut at = range.start;
    while let Some(c) = text[at..range.end].chars().next() {
        let next = at + c.len_utf8();
        match c {
            _ if c == escape && !single => {
                at = next
                    + text[next..range.end]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf8);
                continue;
            }
            '\'' if !double => single = !single,
            '"' if !single => double = !double,
            '$' if !single => {
                let start = next + usize::from(text[next..range.end].starts_with('{'));
                let len = text[start..range.end]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                if len > 0 && !text.as_bytes()[start].is_ascii_digit() {
                    out.push(start..start + len);
                }
                at = start + len;
                continue;
            }
            _ => {}
        }
        at = next;
    }
    out
}

/// Everything after `from=` that names a stage: `COPY --from=…` and
/// `RUN --mount=type=…,from=…`.
pub fn from_values(text: &str, one: &Instruction) -> Vec<Range<usize>> {
    one.flags
        .iter()
        .filter_map(|flag| match (one.name.as_str(), flag.name.as_str()) {
            ("COPY", "from") => Some(flag.value.clone()),
            ("RUN", "mount") => {
                let mut start = flag.value.start;
                text[flag.value.clone()].split(',').find_map(|part| {
                    let at = start;
                    start += part.len() + 1;
                    let value = part.strip_prefix("from=")?;
                    Some(at + part.len() - value.len()..at + part.len())
                })
            }
            _ => None,
        })
        .filter(|r| !r.is_empty())
        .collect()
}

/// One `ARG` or `ENV` name.
#[derive(Debug, Clone)]
struct Variable {
    stage: Option<usize>,
    /// The instruction that defines it.
    at: usize,
    symbol: NamedSymbol,
}

/// The names of the file with their uses. A name is looked up where Docker
/// looks: in the stage above the use, then in the stages it goes on from.
pub fn names(text: &str, file: &File, stages: &[Stage]) -> Vec<NamedSymbol> {
    let mut out: Vec<NamedSymbol> = Vec::new();
    let mut of_stage: Vec<Option<usize>> = Vec::new();
    for stage in stages {
        of_stage.push(stage.named.as_ref().map(|(_, name)| {
            out.push(NamedSymbol {
                definition: name.clone(),
                uses: Vec::new(),
            });
            out.len() - 1
        }));
    }
    let mut variables_: Vec<Variable> = Vec::new();
    for (i, one) in file.instructions.iter().enumerate() {
        let stage = stage_of(stages, i);
        // A stage goes on from, or copies from, an earlier one.
        let earlier = if one.name == "FROM" {
            stage.unwrap_or(0)
        } else {
            stage.map_or(0, |s| s)
        };
        let mut named = from_values(text, one);
        if one.name == "FROM" {
            named.extend(one.words.first().cloned());
        }
        for range in named {
            let found = stage_named(
                text,
                &stages[..earlier.min(stages.len())],
                &text[range.clone()],
            );
            if let Some(symbol) = found.and_then(|s| of_stage[s]) {
                out[symbol].uses.push(range);
            }
        }
        // `FROM` sees only what stands above the first one.
        let looks_in = if one.name == "FROM" { None } else { stage };
        let mut spans = vec![one.line.clone()];
        spans.extend(one.heredocs.iter().map(|h| h.body.clone()));
        for span in spans {
            for used in variables(text, span, file.escape) {
                if let Some(v) = find(&variables_, stages, looks_in, i, &text[used.clone()], text) {
                    variables_[v].symbol.uses.push(used);
                }
            }
        }
        if matches!(one.name.as_str(), "ARG" | "ENV") {
            for pair in pairs(text, one) {
                // `ARG NAME` in a stage takes the value given above all.
                if one.name == "ARG"
                    && stage.is_some()
                    && let Some(v) =
                        find(&variables_, stages, None, i, &text[pair.name.clone()], text)
                {
                    variables_[v].symbol.uses.push(pair.name.clone());
                }
                variables_.push(Variable {
                    stage,
                    at: i,
                    symbol: NamedSymbol {
                        definition: pair.name,
                        uses: Vec::new(),
                    },
                });
            }
        }
    }
    out.extend(variables_.into_iter().map(|v| v.symbol));
    out
}

fn find(
    all: &[Variable],
    stages: &[Stage],
    mut stage: Option<usize>,
    before: usize,
    name: &str,
    text: &str,
) -> Option<usize> {
    loop {
        let found = all.iter().rposition(|v| {
            v.stage == stage && v.at < before && text[v.symbol.definition.clone()] == *name
        });
        if found.is_some() || stage.is_none() {
            return found;
        }
        // A parent always stands above, so this ends.
        stage = Some(stages[stage?].parent?);
    }
}

/// The names a `$` at instruction `at` can mean.
pub fn in_scope<'a>(text: &'a str, file: &File, stages: &[Stage], at: usize) -> Vec<&'a str> {
    let from = file
        .instructions
        .get(at)
        .is_some_and(|one| one.name == "FROM");
    let mut wanted = vec![if from { None } else { stage_of(stages, at) }];
    while let Some(Some(stage)) = wanted.last() {
        match stages[*stage].parent {
            Some(parent) => wanted.push(Some(parent)),
            None => break,
        }
    }
    let mut out: Vec<&str> = file.instructions[..at.min(file.instructions.len())]
        .iter()
        .enumerate()
        .filter(|(i, one)| {
            matches!(one.name.as_str(), "ARG" | "ENV") && wanted.contains(&stage_of(stages, *i))
        })
        .flat_map(|(_, one)| pairs(text, one))
        .map(|p| &text[p.name])
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}
