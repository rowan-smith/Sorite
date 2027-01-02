//! What the editor shows of one file: its faults, outline, folds, and the
//! columns of its examples.

use std::ops::Range;

use ide_language_api::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    CompletionItem, DiagnosticSeverity, FoldKind, FoldRange, FormatOptions, FormatOutcome,
    NamedSymbol, OutlineItem, Skipped,
};

use crate::read::{Block, BlockKind, Feature, languages, read};

/// Shown beside every result.
pub const SOURCE: &str = "gherkin";

/// LSP `SymbolKind` numbers.
mod symbol {
    pub const MODULE: u32 = 2;
    pub const NAMESPACE: u32 = 3;
    pub const METHOD: u32 = 6;
    pub const CONSTRUCTOR: u32 = 9;
    pub const ARRAY: u32 = 18;
}

/// It keeps no state between calls.
#[derive(Debug, Default, Clone, Copy)]
pub struct GherkinAnalyser;

fn language_of<'a>(request: &'a AnalysisRequest<'_>) -> &'a str {
    request.setting("language").unwrap_or("en")
}

impl Analyser for GherkinAnalyser {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: SOURCE.into(),
            completion: true,
            formatting: true,
            navigation: true,
            state_bytes: 0,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        let text = request.text;
        let feature = read(text, language_of(request)).ok_or(AnalysisError::Unsupported)?;
        request.budget.check()?;
        let (names, mut diagnostics) = columns(text, &feature);
        request.budget.check()?;
        diagnostics.extend(feature.faults.iter().map(|f| AnalysisDiagnostic {
            range: f.at.clone(),
            severity: DiagnosticSeverity::Error,
            message: f.message.clone(),
            code: Some("syntax".into()),
            fix: None,
        }));
        diagnostics.sort_by_key(|d| d.range.start);
        Ok(AnalysisResult {
            diagnostics,
            outline: outline(&feature),
            folds: folds(text, &feature),
            names,
            state: None,
            truncated: !feature.complete,
        })
    }

    fn complete(
        &self,
        request: &AnalysisRequest<'_>,
        offset: usize,
    ) -> Result<Vec<CompletionItem>, AnalysisError> {
        let text = request.text;
        if !text.is_char_boundary(offset) {
            return Ok(Vec::new());
        }
        let feature = read(text, language_of(request)).ok_or(AnalysisError::Unsupported)?;
        Ok(complete(text, &feature, offset))
    }

    fn format(
        &self,
        request: &AnalysisRequest<'_>,
        range: Option<Range<usize>>,
        _: FormatOptions,
    ) -> Result<FormatOutcome, AnalysisError> {
        let text = request.text;
        let feature = read(text, language_of(request)).ok_or(AnalysisError::Unsupported)?;
        let range = range.unwrap_or(0..text.len());
        let edits = crate::format::tables(text, &feature, &range);
        Ok(FormatOutcome::from_parts(
            edits,
            Skipped::default(),
            true,
            String::new,
        ))
    }
}

fn outline(feature: &Feature) -> Vec<OutlineItem> {
    let depth = |block: &Block| {
        let mut depth = 0;
        let mut at = block.parent;
        while let Some(parent) = at {
            depth += 1;
            at = feature.blocks[parent].parent;
        }
        depth
    };
    let item = |(n, block): (usize, &Block)| OutlineItem {
        name: match block.name.as_str() {
            "" => block.keyword.clone(),
            name => name.to_owned(),
        },
        detail: (!block.name.is_empty()).then(|| block.keyword.clone()),
        kind: match block.kind {
            BlockKind::Feature => symbol::MODULE,
            BlockKind::Rule => symbol::NAMESPACE,
            BlockKind::Background => symbol::CONSTRUCTOR,
            BlockKind::Scenario => symbol::METHOD,
            BlockKind::Examples => symbol::ARRAY,
        },
        range: block.at.start..end_of(feature, n),
        selection: block.at.clone(),
        depth: depth(block),
    };
    feature.blocks.iter().enumerate().map(item).collect()
}

/// Where a block ends with what is in it.
fn end_of(feature: &Feature, block: usize) -> usize {
    let inside = feature.blocks.iter().skip(block + 1).take_while(|b| {
        // What is in it follows it.
        let mut at = b.parent;
        while let Some(parent) = at {
            if parent == block {
                return true;
            }
            at = feature.blocks[parent].parent;
        }
        false
    });
    let ends = inside.map(|b| b.end);
    ends.fold(feature.blocks[block].end, usize::max)
}

fn folds(text: &str, feature: &Feature) -> Vec<FoldRange> {
    let several = |r: &Range<usize>| text[r.clone()].contains('\n');
    let fold = |range, kind| FoldRange { range, kind };
    let mut out = Vec::new();
    for (n, block) in feature.blocks.iter().enumerate() {
        out.push(fold(block.at.start..end_of(feature, n), None));
        let tables = block.steps.iter().filter_map(|s| s.table.as_ref());
        for rows in tables {
            if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                out.push(fold(first.at.start..last.at.end, None));
            }
        }
    }
    let mut comments: Vec<Range<usize>> = Vec::new();
    for comment in &feature.comments {
        match comments.last_mut() {
            Some(b) if text[b.end..comment.start].trim_matches([' ', '\t', '\r']) == "\n" => {
                b.end = comment.end;
            }
            _ => comments.push(comment.clone()),
        }
    }
    out.extend(
        comments
            .into_iter()
            .map(|c| fold(c, Some(FoldKind::Comment))),
    );
    out.retain(|f| several(&f.range));
    out.sort_by_key(|f| (f.range.start, f.range.end));
    out
}

/// `<name>` in a text, with its place. Also one that is no column.
fn holes(text: &str, at: &Range<usize>) -> Vec<(String, Range<usize>)> {
    let said = &text[at.clone()];
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = said[from..].find('<').map(|n| from + n) {
        let Some(close) = said[open..].find('>').map(|n| open + n) else {
            break;
        };
        // `<a<b>`: the last one counts.
        let open = said[..close].rfind('<').unwrap_or(open);
        let name = &said[open + 1..close];
        if !name.is_empty() && !name.contains('\n') {
            out.push((name.to_owned(), at.start + open + 1..at.start + close));
        }
        from = close + 1;
    }
    out
}

/// The columns of the examples: where each is used, and which are not.
fn columns(text: &str, feature: &Feature) -> (Vec<NamedSymbol>, Vec<AnalysisDiagnostic>) {
    let (mut names, mut out) = (Vec::new(), Vec::new());
    for (n, block) in feature.blocks.iter().enumerate() {
        if block.kind != BlockKind::Scenario {
            continue;
        }
        let examples = (feature.blocks.iter())
            .filter(|b| b.kind == BlockKind::Examples && b.parent == Some(n));
        let heads: Vec<_> = examples.filter_map(|e| e.rows.first()).collect();
        // In the name and in everything below: steps, tables and texts.
        let used = holes(text, &(block.at.start..block.end));
        if heads.is_empty() {
            continue;
        }
        let mut said: Vec<&str> = Vec::new();
        for cell in heads.iter().flat_map(|h| &h.cells) {
            if said.contains(&cell.text.as_str()) || cell.at.is_empty() {
                continue;
            }
            said.push(&cell.text);
            let uses = used.iter().filter(|(name, _)| *name == cell.text);
            let uses: Vec<Range<usize>> = uses.map(|(_, at)| at.clone()).collect();
            if uses.is_empty() {
                out.push(AnalysisDiagnostic {
                    range: cell.at.clone(),
                    severity: DiagnosticSeverity::Information,
                    message: format!("No step uses <{}>.", cell.text),
                    code: Some("unused-column".into()),
                    fix: None,
                });
            }
            names.push(NamedSymbol {
                definition: cell.at.clone(),
                uses,
            });
        }
        for (name, at) in &used {
            let missing = heads
                .iter()
                .any(|h| !h.cells.iter().any(|c| c.text == *name));
            // `<b>` can also be text, when no table has it.
            let meant = said.contains(&name.as_str());
            if missing {
                out.push(AnalysisDiagnostic {
                    range: at.clone(),
                    severity: match meant {
                        true => DiagnosticSeverity::Warning,
                        false => DiagnosticSeverity::Information,
                    },
                    message: match meant {
                        true => format!("Not all examples have a column {name}."),
                        false => format!("No column of the examples is called {name}."),
                    },
                    code: Some("unknown-column".into()),
                    fix: None,
                });
            }
        }
    }
    names.sort_by_key(|n| n.definition.start);
    (names, out)
}

/// LSP `CompletionItemKind` numbers.
const KEYWORD: u32 = 14;
const VARIABLE: u32 = 6;
const TAG: u32 = 20;

fn complete(text: &str, feature: &Feature, offset: usize) -> Vec<CompletionItem> {
    let begin = text[..offset].rfind('\n').map_or(0, |n| n + 1);
    let before = text[begin..offset].trim_start();
    let item = |label: &str, kind, detail: Option<&str>, insert: String| CompletionItem {
        label: label.to_owned(),
        kind,
        detail: detail.map(str::to_owned),
        insert,
    };
    // The block that the line is in.
    let block = feature.blocks.iter().rposition(|b| b.at.start < offset);
    if let Some(open) = before.rfind('<')
        && !before[open..].contains('>')
        && let Some(block) = block
    {
        let scenario = match feature.blocks[block].kind {
            BlockKind::Examples => feature.blocks[block].parent,
            _ => Some(block),
        };
        let mut names: Vec<&str> = (feature.blocks.iter())
            .filter(|b| b.kind == BlockKind::Examples && b.parent == scenario)
            .filter_map(|e| e.rows.first())
            .flat_map(|h| h.cells.iter().map(|c| c.text.as_str()))
            .collect();
        names.sort_unstable();
        names.dedup();
        return (names.iter())
            .map(|n| item(n, VARIABLE, Some("column"), format!("{n}>")))
            .collect();
    }
    if before.starts_with('@') {
        let word = before.rsplit(char::is_whitespace).next().unwrap_or("");
        let mut tags: Vec<&str> = (feature.blocks.iter())
            .flat_map(|b| b.tags.iter().filter(|t| !(t.at.contains(&(offset - 1)))))
            .map(|t| t.name.as_str())
            .filter(|t| t.starts_with(word))
            .collect();
        tags.sort_unstable();
        tags.dedup();
        // The word before the caret begins after its @.
        return (tags.iter())
            .map(|t| item(t, TAG, Some("tag"), t[1..].to_owned()))
            .collect();
    }
    if before.contains(char::is_whitespace) || before.starts_with(['|', '"', '#', '`']) {
        return Vec::new();
    }
    let Some(words) = languages().get(&feature.language) else {
        return Vec::new();
    };
    let (blocks, steps) = words.all();
    let lower = before.to_lowercase();
    let fits = |w: &&str| w.to_lowercase().starts_with(&lower);
    let mut out: Vec<CompletionItem> = blocks
        .filter(fits)
        .map(|w| item(w, KEYWORD, None, format!("{w}: ")))
        .collect();
    let in_steps = block.is_some_and(|b| {
        matches!(
            feature.blocks[b].kind,
            BlockKind::Background | BlockKind::Scenario
        )
    });
    if in_steps {
        let steps = steps.filter(fits).filter(|w| *w != "*");
        out.extend(steps.map(|w| item(w, KEYWORD, None, format!("{w} "))));
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out.dedup_by(|a, b| a.label == b.label);
    out
}
