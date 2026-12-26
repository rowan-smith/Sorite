//! Project files for an agent run (AW-015): what the picker lists, what the
//! review says, and the files of a run while it works.

use std::path::{Path, PathBuf};

use ide_core::ai::run_guidance::{MAX_RUN_FILE_BYTES, MAX_RUN_FILES};
use ide_core::config::GuidanceChoice;
use ide_core::guidance::{
    GuidanceCatalogue, GuidanceEntry, GuidanceKind, GuidanceOrigin, ReviewedFile, RunReview,
};

/// One file the person may tick, or a personal one that stays here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickRow {
    pub path: PathBuf,
    pub kind: &'static str,
    /// Its path in its folder.
    pub place: String,
    /// Why it cannot be ticked now.
    pub refused: Option<String>,
    /// Chosen for this workspace's conversations: listed first, not ticked.
    pub in_conversations: bool,
}

impl PickRow {
    /// Everything the row says, for a screen reader.
    pub fn spoken(&self) -> String {
        let mut out = format!("{}, {}", self.place, self.kind);
        if self.in_conversations {
            out.push_str(", used in conversations");
        }
        if let Some(why) = &self.refused {
            out.push_str(", ");
            out.push_str(why);
        }
        out
    }
}

/// The rows of the picker: files used in conversations first, then the
/// other project files, then the personal ones, which cannot be ticked.
pub fn pick_rows(
    catalogue: &GuidanceCatalogue,
    choices: &[GuidanceChoice],
    ticked: &[PathBuf],
) -> Vec<PickRow> {
    let definition = catalogue
        .entries
        .iter()
        .find(|e| e.kind() == GuidanceKind::Agent && ticked.contains(&e.path));
    let several = catalogue
        .entries
        .iter()
        .any(|e| e.origin.folder() != catalogue.entries[0].origin.folder());
    let row = |e: &GuidanceEntry| {
        let on = ticked.contains(&e.path);
        let refused = if matches!(e.origin, GuidanceOrigin::Personal(_)) {
            Some("stays on this computer".to_owned())
        } else if on {
            None
        } else if ticked.len() >= MAX_RUN_FILES {
            Some(format!("at most {MAX_RUN_FILES} files"))
        } else if e.kind() == GuidanceKind::Agent && definition.is_some() {
            Some("one agent definition at most".to_owned())
        } else {
            None
        };
        PickRow {
            path: e.path.clone(),
            kind: e.kind().label(),
            place: if several {
                format!("{}/{}", folder_name(e.origin.folder()), e.relative)
            } else {
                e.relative.clone()
            },
            refused,
            in_conversations: choices.iter().any(|c| c.path == e.path),
        }
    };
    let mut rows: Vec<(bool, PickRow)> = catalogue
        .entries
        .iter()
        .map(|e| (matches!(e.origin, GuidanceOrigin::Personal(_)), row(e)))
        .collect();
    rows.sort_by(|(a_personal, a), (b_personal, b)| {
        (a_personal, !a.in_conversations, a.kind, &a.place).cmp(&(
            b_personal,
            !b.in_conversations,
            b.kind,
            &b.place,
        ))
    });
    rows.into_iter().map(|(_, row)| row).collect()
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Said above the picker.
pub fn pick_note() -> String {
    format!(
        "Ticked files go with every request of this run. You review their exact text before anything is sent. At most {MAX_RUN_FILES} files and {} KiB together.",
        MAX_RUN_FILE_BYTES / 1024
    )
}

/// The facts of one file in the review, a line each.
pub fn facts(file: &ReviewedFile) -> Vec<String> {
    let mut kind = file.kind.clone();
    if let Some(first) = kind.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let mut lines = vec![
        format!(
            "{kind}. Applies to: {}. {} bytes, about {} tokens.",
            file.applies_to, file.bytes, file.tokens
        ),
        format!(
            "{}. Text {}{}.",
            file.revision,
            file.digest.get(..12).unwrap_or(&file.digest),
            if file.reviewed_before {
                ", reviewed before"
            } else {
                ""
            }
        ),
    ];
    match file.kind.as_str() {
        "agent definition" => lines.push(
            "Only this text is sent. Sorite does not use its tools, model, permissions, hooks or servers."
                .into(),
        ),
        "skill" => lines
            .push("Scripts and other files it names are not read, sent or run.".into()),
        _ => {}
    }
    lines
}

/// What the files cost, once and at most over the run.
pub fn cost_line(review: &RunReview) -> String {
    format!(
        "The files take about {} tokens in each request. This run may make {} requests, so up to about {} tokens in all. These are estimates.",
        review.tokens,
        review.requests,
        review.tokens_over_run()
    )
}

/// A file of a run, as the run's panel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFileRow {
    pub path: PathBuf,
    pub name: String,
    /// Its text changed since the person reviewed it.
    pub changed: bool,
}

/// The files that go with every request of `run`.
pub fn run_rows(run: &ide_core::ai::agent::AgentRun) -> Vec<RunFileRow> {
    run.guidance()
        .files()
        .iter()
        .map(|f| RunFileRow {
            path: f.path.clone(),
            name: f.name.clone(),
            changed: f.changed,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_say_what_is_sent_and_what_is_not_used() {
        let mut file = ReviewedFile {
            path: "/w/AGENTS.md".into(),
            name: "AGENTS.md".into(),
            kind: "instructions".into(),
            applies_to: "the whole folder".into(),
            digest: "0123456789abcdef".into(),
            revision: "Committed".into(),
            bytes: 10,
            tokens: 4,
            findings: Vec::new(),
            reviewed_before: true,
            shown: "x".into(),
        };
        assert_eq!(
            facts(&file),
            [
                "Instructions. Applies to: the whole folder. 10 bytes, about 4 tokens.",
                "Committed. Text 0123456789ab, reviewed before.",
            ]
        );
        file.kind = "agent definition".into();
        assert!(facts(&file)[2].contains("does not use its tools"));
        let review = RunReview {
            approval: String::new(),
            destination: "x".into(),
            files: vec![file],
            tokens: 4,
            requests: 9,
            request: String::new(),
        };
        assert!(cost_line(&review).contains("up to about 36 tokens in all"));
    }
}
