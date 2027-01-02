//! C and C++ after the preprocessor, as a listing that the host makes with
//! the compiler that it knows.

use ide_artifacts::{
    ArtifactError, BuildProfile, DocumentEntry, Inspection, LISTING_KEY, Limits, ListingInput,
    ListingKindInfo, ListingOutput, ListingPlan, ListingProvider, ListingRequest, Mapping,
    MappingTarget, Provenance, SourceAnchor, ToolArg, VirtualDocument,
};

use crate::Lines;
use crate::lines::marks_system;

/// The id of the one kind of listing.
pub const PREPROCESSED: &str = "preprocessed";

const C: [&str; 2] = [".c", ".h"];
const CPP: [&str; 9] = [
    ".cc", ".cpp", ".cxx", ".c++", ".hh", ".hpp", ".hxx", ".ixx", ".cppm",
];

/// `Some(true)` for C++.
fn language(name: &str) -> Option<bool> {
    let name = name.to_ascii_lowercase();
    if CPP.iter().any(|e| name.ends_with(e)) {
        return Some(true);
    }
    C.iter().any(|e| name.ends_with(e)).then_some(false)
}

/// Shows what the preprocessor makes of a file.
#[derive(Debug, Default)]
pub struct Preprocessor;

impl ListingProvider for Preprocessor {
    fn id(&self) -> &str {
        "preprocessor"
    }

    fn label(&self) -> &str {
        "C preprocessor"
    }

    fn kinds(&self, file_name: &str) -> Vec<ListingKindInfo> {
        let kind = || ListingKindInfo {
            id: PREPROCESSED.into(),
            label: "preprocessed source".into(),
            profiles: false,
        };
        language(file_name).map(|_| kind()).into_iter().collect()
    }

    fn plan(&self, input: &ListingInput<'_>) -> Result<Vec<ListingPlan>, String> {
        let cpp = language(input.file_name).ok_or("only C and C++ have a preprocessor")?;
        let plan = |tool: &str| ListingPlan {
            tool: tool.into(),
            args: vec![
                ToolArg::Text("-E".into()),
                ToolArg::Text(if cpp { "-xc++" } else { "-xc" }.into()),
                ToolArg::Input,
            ],
            env_prefixes: Vec::new(),
            facts: vec![("Listing".into(), "preprocessed source".into())],
        };
        Ok(["clang", "gcc"].map(plan).to_vec())
    }

    fn read(
        &self,
        _request: &ListingRequest,
        output: ListingOutput,
        limits: &Limits,
    ) -> Result<(Inspection, VirtualDocument), ArtifactError> {
        Ok(listing(output, limits))
    }
}

/// The request for [`Preprocessor`].
pub fn request() -> ListingRequest {
    ListingRequest::new(PREPROCESSED, BuildProfile::Debug)
}

/// Whether a marker just before the line `first` left the headers of the
/// system: the next header is then another one that a person included.
fn left_system(source: &[&str], first: u32) -> bool {
    let before = source[..first as usize - 1].iter().rev();
    before.map_while(|l| marks_system(l)).any(|system| !system)
}

/// The text without the markers, and with one line in place of each header
/// of the system: nobody reads 30,000 lines of those for a macro.
fn listing(output: ListingOutput, limits: &Limits) -> (Inspection, VirtualDocument) {
    let lines = Lines::read(&output.text, "");
    let mut text = String::new();
    let mut mappings = Vec::new();
    let mut anchors = Vec::new();
    let mut number = 0u32;
    let mut left_out = 0usize;
    let mut blank = false;
    let source: Vec<&str> = output.text.lines().collect();
    let mut system: Option<(&str, usize)> = None;
    let mut line = |text: &mut String, what: &str| {
        text.push_str(what);
        text.push('\n');
        number += 1;
        number
    };
    let fold = |text: &mut String,
                system: &mut Option<(&str, usize)>,
                line: &mut dyn FnMut(&mut String, &str) -> u32| {
        if let Some((name, count)) = system.take().filter(|(_, count)| *count > 0) {
            let s = if count == 1 { "" } else { "s" };
            line(text, &format!("/* {count} line{s} of {name} */"));
        }
    };
    for span in &lines.spans {
        let file = &lines.files[span.file as usize];
        let of = &source[span.first as usize - 1..span.last as usize];
        if system.is_some() && left_system(&source, span.first) {
            fold(&mut text, &mut system, &mut line);
        }
        if span.system {
            let count = of.iter().filter(|l| !l.trim().is_empty()).count();
            left_out += count;
            // Headers that it includes belong to the first one.
            system.get_or_insert((file, 0)).1 += count;
            continue;
        }
        for (i, l) in of.iter().enumerate() {
            if l.trim().is_empty() {
                // One blank line says as much as the ten that a comment left.
                if !blank && !text.is_empty() && system.is_none() {
                    line(&mut text, "");
                }
                blank = true;
                continue;
            }
            fold(&mut text, &mut system, &mut line);
            blank = false;
            let at = line(&mut text, l);
            if mappings.len() < limits.max_mappings {
                let there = span.line + i as u32;
                mappings.push(Mapping {
                    line: at,
                    target: MappingTarget::Source {
                        path: file.clone(),
                        line: there,
                    },
                });
                anchors.push(SourceAnchor {
                    path: file.clone(),
                    line: there,
                    document: LISTING_KEY.into(),
                    document_line: at,
                });
            }
        }
    }
    fold(&mut text, &mut system, &mut line);
    let mut summary = output.facts;
    if left_out > 0 {
        summary.push((
            "Left out".into(),
            format!("{left_out} lines of system headers"),
        ));
    }
    let mut inspection = Inspection {
        kind: "Preprocessed source".into(),
        summary,
        anchors,
        ..Inspection::default()
    };
    inspection.documents.push(DocumentEntry {
        key: LISTING_KEY.into(),
        title: output.title.clone(),
        provenance: Provenance::Generated,
        tool: None,
    });
    if output.truncated || lines.cut {
        inspection.truncated = true;
        inspection
            .warnings
            .push("the text is longer than the document limit and was cut".into());
    }
    let unmapped = mappings
        .is_empty()
        .then(|| "the preprocessor recorded no lines".to_owned());
    let document = VirtualDocument {
        key: LISTING_KEY.into(),
        title: output.title,
        language: Some("cpp".into()),
        text,
        provenance: Provenance::Generated,
        mappings,
        unmapped,
        truncated: output.truncated,
        addresses: Vec::new(),
    };
    (inspection, document)
}
