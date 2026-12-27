//! Dockerfiles (`sorite.container-files`): checks, outline, folding,
//! completion, navigation and colours, all from the text of one file.
//!
//! It asks no engine, reads no other file and runs nothing, so it works
//! without Docker and in a folder that may not run programs. What needs
//! the images themselves (their variables, folders and users) is not
//! reported. The language server a person installs answers more; the
//! extension declares it, and choosing it replaces these answers.

use std::ops::Range;
use std::sync::Arc;

use ide_language_api::analysis::{
    Analyser, AnalyserInfo, AnalysisError, AnalysisRequest, AnalysisResult, CompletionItem,
    FoldKind, FoldRange, OutlineItem,
};
use ide_language_api::provider::{LanguageProvider, ProviderId, ProviderRole};

mod checks;
mod complete;
pub mod highlight;
pub mod parse;
pub mod stages;

use parse::{File, Instruction};
use stages::Stage;

/// The diagnostic source shown beside every result.
pub const SOURCE: &str = "dockerfile";

/// LSP `SymbolKind` numbers.
mod symbol {
    pub const MODULE: u32 = 2;
    pub const CONSTANT: u32 = 14;
    pub const EVENT: u32 = 24;
}

/// The providers, registered under `sorite.container-files`.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![Arc::new(AnalysisProvider::new())]
}

#[derive(Debug)]
pub struct AnalysisProvider {
    id: ProviderId,
}

impl AnalysisProvider {
    pub fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.container-files/analysis")
                .expect("bundled provider ids are valid"),
        }
    }
}

impl Default for AnalysisProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for AnalysisProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }

    fn highlighter(&self) -> Option<Arc<dyn ide_contracts::decorations::ScanProvider>> {
        Some(Arc::new(highlight::Highlighter))
    }

    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(DockerfileAnalyser))
    }
}

/// It keeps no state between calls.
#[derive(Debug, Default, Clone, Copy)]
pub struct DockerfileAnalyser;

impl Analyser for DockerfileAnalyser {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: SOURCE.into(),
            completion: true,
            formatting: false,
            navigation: true,
            state_bytes: 0,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        let text = request.text;
        let file = parse::parse(text, request.budget)?;
        let stages = stages::stages(text, &file);
        request.budget.check()?;
        let diagnostics = checks::check(text, &file, &stages);
        request.budget.check()?;
        Ok(AnalysisResult {
            diagnostics,
            outline: outline(text, &file, &stages),
            folds: folds(text, &file, &stages),
            names: stages::names(text, &file, &stages),
            state: None,
            truncated: file.truncated,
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
        let file = parse::parse(text, request.budget)?;
        let stages = stages::stages(text, &file);
        Ok(complete::complete(text, &file, &stages, offset))
    }
}

/// Where a stage ends: at the end of its last instruction.
fn end_of_stage(file: &File, stages: &[Stage], stage: usize) -> usize {
    let next = stages
        .get(stage + 1)
        .map_or(file.instructions.len(), |s| s.from);
    file.instructions[next - 1].range.end
}

fn outline(text: &str, file: &File, stages: &[Stage]) -> Vec<OutlineItem> {
    let mut out = Vec::new();
    let mut stage = 0;
    for (i, one) in file.instructions.iter().enumerate() {
        if let Some(found) = stages.get(stage)
            && found.from == i
        {
            let image = found.image.clone().map(|r| text[r].to_owned());
            let (name, detail, selection) = match &found.named {
                Some((_, name)) => (text[name.clone()].to_owned(), image, name.clone()),
                None => (
                    image.unwrap_or_else(|| "FROM".into()),
                    None,
                    found.image.clone().unwrap_or_else(|| one.keyword.clone()),
                ),
            };
            out.push(OutlineItem {
                name,
                detail,
                kind: symbol::MODULE,
                range: one.range.start..end_of_stage(file, stages, stage),
                selection,
                depth: 0,
            });
            stage += 1;
            continue;
        }
        let depth = u32::from(stage > 0);
        if matches!(one.name.as_str(), "ARG" | "ENV") {
            out.extend(
                stages::pairs(text, one)
                    .into_iter()
                    .map(|pair| OutlineItem {
                        name: text[pair.name.clone()].to_owned(),
                        detail: Some(one.name.clone()),
                        kind: symbol::CONSTANT,
                        range: one.range.clone(),
                        selection: pair.name,
                        depth,
                    }),
            );
        } else {
            out.push(OutlineItem {
                name: one.name.clone(),
                detail: first_line(text, one),
                kind: symbol::EVENT,
                range: one.range.clone(),
                selection: one.keyword.clone(),
                depth,
            });
        }
    }
    out
}

/// What an instruction does, as far as its first line says.
fn first_line(text: &str, one: &Instruction) -> Option<String> {
    const MOST: usize = 80;
    let rest = &text[one.words.first()?.start..one.line.end];
    let line = rest.lines().next()?.trim_end_matches(['\\', '`', ' ']);
    let mut shown: String = line.chars().take(MOST).collect();
    if shown.len() < line.len() {
        shown.push('…');
    }
    Some(shown)
}

/// Stages, instructions over several lines and blocks of comments.
fn folds(text: &str, file: &File, stages: &[Stage]) -> Vec<FoldRange> {
    let several = |r: &Range<usize>| text[r.clone()].contains('\n');
    let mut out = Vec::new();
    for (i, stage) in stages.iter().enumerate() {
        let range = file.instructions[stage.from].range.start..end_of_stage(file, stages, i);
        if stages.len() > 1
            && end_of_stage(file, stages, i) > file.instructions[stage.from].range.end
        {
            out.push(FoldRange { range, kind: None });
        }
    }
    out.extend(
        file.instructions
            .iter()
            .filter(|one| several(&one.range))
            .map(|one| FoldRange {
                range: one.range.clone(),
                kind: None,
            }),
    );
    let mut block: Option<Range<usize>> = None;
    for comment in &file.comments {
        match &mut block {
            Some(b) if text[b.end..comment.start].trim_matches([' ', '\t', '\r']) == "\n" => {
                b.end = comment.end;
            }
            _ => {
                if let Some(b) = block.replace(comment.clone()).filter(several) {
                    out.push(FoldRange {
                        range: b,
                        kind: Some(FoldKind::Comment),
                    });
                }
            }
        }
    }
    if let Some(b) = block.filter(several) {
        out.push(FoldRange {
            range: b,
            kind: Some(FoldKind::Comment),
        });
    }
    out.sort_by_key(|f| (f.range.start, f.range.end));
    out
}
