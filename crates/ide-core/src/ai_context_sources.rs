//! Context sources added in Phase 3 036: version control (status and an
//! opened history view, through the provider-neutral interfaces), test
//! results, coverage and profiles.
//!
//! Every source reads state the core already holds (nothing is run or
//! fetched for it), is bounded, names its provenance in the text
//! (provider, repository, revision, run), and shares a path only when
//! [`Ide::share_path`] allows it: ignored, secret, excluded and
//! restricted files are counted, never named. Email addresses from
//! version control are never shared. Text says what is measured or
//! observed (a run's results, a sampled profile) and never draws
//! conclusions.

use std::fmt::Write as _;
use std::path::Path;

use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};

use crate::Ide;
use crate::ai_host::wrong_source;

/// Changed files listed per repository.
const MAX_CHANGES: usize = 200;
/// Most diff lines (both sides) the changes context carries.
const MAX_DIFF_LINES: usize = 600;
/// Longest diff line carried.
const MAX_DIFF_LINE: usize = 400;
/// Repositories listed.
const MAX_REPOSITORIES: usize = 8;
/// Revisions of a history view shared.
const MAX_REVISIONS: usize = 100;
/// Failing tests listed.
const MAX_FAILURES: usize = 50;
/// Characters of a test's failure message.
const MAX_MESSAGE: usize = 500;
/// Files listed for a coverage result (least covered first).
const MAX_COVERAGE_FILES: usize = 40;
/// Functions listed for a profile.
const MAX_HOTSPOTS: usize = 30;

pub(crate) fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn percent(covered: u64, total: u64) -> String {
    if total == 0 {
        "n/a".into()
    } else {
        format!(
            "{:.1}% ({covered}/{total})",
            covered as f64 * 100.0 / total as f64
        )
    }
}

impl Ide {
    /// The display path of `path` when it may be shared, else `None`.
    pub(crate) fn shared_display(&self, path: &Path) -> Option<String> {
        self.share_path(path).ok()?;
        self.relative_display(path)
    }

    /// Context source `sorite.context.vcs_changes`: uncommitted changes per
    /// repository, from the status the version-control subsystem holds.
    pub(crate) fn vcs_changes_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::VcsChanges = request else {
            return Err(wrong_source());
        };
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        if !self.vcs_active() {
            return Err(HostError::Unavailable(
                "version control is not active in this session".into(),
            ));
        }
        let repositories: Vec<_> = self
            .vcs_repositories()
            .into_iter()
            .filter(|r| self.share_path(&r.root).is_ok())
            .collect();
        if repositories.is_empty() {
            return Err(HostError::Unavailable(
                "no repository in a shared folder".into(),
            ));
        }
        let mut text = String::new();
        for repo in repositories.iter().take(MAX_REPOSITORIES) {
            let shown_root = self
                .relative_display(&repo.root)
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| ".".into());
            let _ = writeln!(
                text,
                "repository {shown_root} (provider: {}, revision: {})",
                repo.provider_label,
                repo.revision.as_deref().unwrap_or("none")
            );
            let changes = self.vcs_changes(&repo.provider, &repo.root);
            let mut listed = 0;
            let mut withheld = 0;
            for (path, status) in &changes {
                if status.change == ide_vcs::Change::Ignored {
                    continue;
                }
                let Some(shown) = self.shared_display(path) else {
                    withheld += 1;
                    continue;
                };
                if listed == MAX_CHANGES {
                    withheld += 1;
                    continue;
                }
                listed += 1;
                let mut line = format!("  {} {shown}", status.change.id());
                if let ide_vcs::Change::Renamed { from } | ide_vcs::Change::Copied { from } =
                    &status.change
                    && let Some(from) = self.shared_display(from)
                {
                    let _ = write!(line, " (from {from})");
                }
                // Provider-specific states (Git: staged) only through the
                // provider's own labels.
                if !status.states.is_empty() {
                    let labels: Vec<&str> =
                        status.states.iter().map(|l| l.label.as_str()).collect();
                    let _ = write!(line, " [{}]", labels.join(", "));
                }
                text.push_str(&line);
                text.push('\n');
            }
            if listed == 0 {
                text.push_str("  no changes\n");
            }
            if withheld > 0 {
                let _ = writeln!(
                    text,
                    "  {withheld} more not listed (not shared or over the limit)"
                );
            }
        }
        if repositories.len() > MAX_REPOSITORIES {
            let _ = writeln!(
                text,
                "{} more repositories not listed",
                repositories.len() - MAX_REPOSITORIES
            );
        }
        self.open_document_diffs(&mut text);
        Ok(ContextItem {
            file_name: Some("uncommitted changes".into()),
            path: None,
            language: "vcs-status".into(),
            text,
            revision: self.vcs_version(),
            lines: None,
        })
    }

    /// The changed lines of open documents, against each one's provider
    /// base (what the gutter shows), for shared files only and bounded.
    /// Files that are not open are listed above by status only.
    fn open_document_diffs(&self, text: &mut String) {
        let mut budget = MAX_DIFF_LINES;
        let mut cut = 0usize;
        let mut docs: Vec<_> = self.editor_documents().collect();
        docs.sort_by(|a, b| a.path.cmp(&b.path));
        let mut header = false;
        for doc in docs {
            let Some(changes) = self.current_document_changes(doc.id) else {
                continue;
            };
            if changes.hunks.is_empty() {
                continue;
            }
            let Some(shown) = self.shared_display(&doc.path) else {
                continue;
            };
            if budget == 0 {
                cut += 1;
                continue;
            }
            if !header {
                text.push_str("\nchanged lines of open files (unified diff):\n");
                header = true;
            }
            let _ = writeln!(text, "--- {shown} ({})", changes.base_label);
            let _ = writeln!(text, "+++ {shown} (working copy)");
            for (hunk, base) in changes.hunks.iter().zip(&changes.base_lines) {
                if budget == 0 {
                    break;
                }
                let _ = writeln!(
                    text,
                    "@@ -{},{} +{},{} @@",
                    hunk.old_start + 1,
                    hunk.old_len,
                    hunk.new_start + 1,
                    hunk.new_len
                );
                let lines = base
                    .iter()
                    .map(|l| ('-', l.trim_end_matches(['\n', '\r']).to_owned()));
                let new = (hunk.new_start..hunk.new_start + hunk.new_len)
                    .filter_map(|l| doc.text.line(l))
                    .map(|line| {
                        let line = line.to_string();
                        ('+', line.trim_end_matches(['\n', '\r']).to_owned())
                    });
                for (sign, line) in lines.chain(new) {
                    if budget == 0 {
                        cut += 1;
                        break;
                    }
                    budget -= 1;
                    let _ = writeln!(text, "{sign}{}", clip(&line, MAX_DIFF_LINE));
                }
            }
        }
        if cut > 0 {
            text.push_str("more changed lines not shown (over the limit)\n");
        }
    }

    /// Context source `sorite.context.vcs_history`: an opened history
    /// view's revisions as loaded (no email addresses).
    pub(crate) fn vcs_history_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::VcsHistory { history } = request else {
            return Err(wrong_source());
        };
        let view = self
            .vcs_history(*history)
            .ok_or_else(|| HostError::Unavailable("that history view is closed".into()))?;
        self.share_path(&view.repo_root)?;
        let scope = match &view.scope {
            ide_vcs::history::HistoryScope::Repository => "the whole repository".to_owned(),
            ide_vcs::history::HistoryScope::Path { path, .. } => {
                self.share_path(path)?;
                self.relative_display(path).unwrap_or_default()
            }
            ide_vcs::history::HistoryScope::Lines {
                path,
                start,
                end,
                name,
            } => {
                self.share_path(path)?;
                format!(
                    "{name} (lines {start}-{end} of {})",
                    self.relative_display(path).unwrap_or_default()
                )
            }
        };
        let provider = self
            .vcs_owner(&view.repo_root)
            .map(|r| r.provider_label)
            .unwrap_or_else(|| view.provider.clone());
        let root = self
            .relative_display(&view.repo_root)
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| ".".into());
        let mut text = format!("history of {scope} in repository {root} (provider: {provider})\n");
        for revision in view.revisions.iter().take(MAX_REVISIONS) {
            let _ = writeln!(
                text,
                "{} {} {} {}",
                revision.short_id,
                time_label(revision.time),
                clip(&revision.author, 60),
                clip(&revision.subject, 200)
            );
        }
        if view.revisions.len() > MAX_REVISIONS || view.more {
            text.push_str("older revisions not included\n");
        }
        Ok(ContextItem {
            file_name: Some("history".into()),
            path: None,
            language: "vcs-history".into(),
            text,
            revision: view.generation,
            lines: None,
        })
    }

    /// Context source `sorite.context.tests`: the newest finished run's
    /// totals and the failing tests with their messages.
    pub(crate) fn tests_source(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        let ContextRequest::TestResults { project } = request else {
            return Err(wrong_source());
        };
        let projects: Vec<_> = self
            .test_projects()
            .into_iter()
            .filter(|p| project.as_ref().is_none_or(|id| *id == p.id))
            .filter(|p| self.share_path(&p.root).is_ok())
            .collect();
        if projects.is_empty() {
            return Err(HostError::Unavailable(
                "no test project in a shared folder".into(),
            ));
        }
        let mut text = String::new();
        let mut any = false;
        for p in &projects {
            let Some(run) = self.test_runs().into_iter().rev().find(|r| {
                r.project == p.id && r.state != crate::test_explorer::TestRunState::Running
            }) else {
                continue;
            };
            any = true;
            let _ = writeln!(
                text,
                "project {} (run {}, {:?}): {} passed, {} failed, {} errored, {} skipped{}",
                p.id,
                run.id.0,
                run.state,
                run.passed,
                run.failed,
                run.errored,
                run.skipped,
                if run.dropped > 0 {
                    " (some results were not kept)"
                } else {
                    ""
                }
            );
            let failing: Vec<_> = self
                .test_nodes(&p.id)
                .into_iter()
                .filter(|n| {
                    matches!(
                        n.status,
                        crate::test_explorer::TestStatus::Failed
                            | crate::test_explorer::TestStatus::Errored
                    )
                })
                .collect();
            for node in failing.iter().take(MAX_FAILURES) {
                let location = node
                    .location
                    .as_ref()
                    .and_then(|(path, line)| Some(format!("{}:{line}", self.shared_display(path)?)))
                    .unwrap_or_default();
                let _ = writeln!(
                    text,
                    "  {} {} {location}{}",
                    node.status.label(),
                    node.item.id,
                    if node.stale {
                        " (file changed since)"
                    } else {
                        ""
                    }
                );
                if let Some(message) = &node.message {
                    let (message, _) = ide_ai::context::redact(&clip(message, MAX_MESSAGE));
                    let _ = writeln!(text, "    {}", message.replace('\n', "\n    "));
                }
            }
            if failing.len() > MAX_FAILURES {
                let _ = writeln!(
                    text,
                    "  {} more failing tests",
                    failing.len() - MAX_FAILURES
                );
            }
        }
        if !any {
            return Err(HostError::Unavailable("no test run has finished".into()));
        }
        Ok(ContextItem {
            file_name: Some("test results".into()),
            path: None,
            language: "test-results".into(),
            text,
            revision: self.test_runs().last().map_or(0, |r| r.id.0),
            lines: None,
        })
    }

    /// Context source `sorite.context.coverage`: a ready result's totals
    /// and its least-covered shared files.
    pub(crate) fn coverage_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Coverage { run } = request else {
            return Err(wrong_source());
        };
        let ready = crate::coverage::CoverageRunState::Ready;
        let result = match run {
            Some(id) => self.coverage_run(crate::coverage::CoverageRunId(*id)),
            None => self
                .coverage_runs()
                .into_iter()
                .rev()
                .find(|r| r.state == ready),
        }
        .filter(|r| r.state == ready)
        .ok_or_else(|| HostError::Unavailable("no coverage result is ready".into()))?;
        let mut files: Vec<_> = self
            .coverage_files(result.id)
            .into_iter()
            .filter_map(|f| Some((self.shared_display(&f.path)?, f)))
            .collect();
        if files.is_empty() {
            return Err(HostError::Unavailable(
                "the coverage result has no shared file".into(),
            ));
        }
        files.sort_by(|(a, x), (b, y)| {
            let ratio = |t: &ide_coverage::Totals| {
                if t.lines.total == 0 {
                    1.0
                } else {
                    t.lines.covered as f64 / t.lines.total as f64
                }
            };
            ratio(&x.totals)
                .total_cmp(&ratio(&y.totals))
                .then_with(|| a.cmp(b))
        });
        let t = &result.totals;
        let mut text = format!(
            "coverage result {} ({}): lines {}, branches {}, functions {}{}\n",
            result.id.0,
            result.label,
            percent(t.lines.covered, t.lines.total),
            percent(t.branches.covered, t.branches.total),
            percent(t.functions.covered, t.functions.total),
            if result.exact_counts {
                ""
            } else {
                " (covered or not; no counts)"
            }
        );
        text.push_str("least covered files:\n");
        for (shown, f) in files.iter().take(MAX_COVERAGE_FILES) {
            let _ = writeln!(
                text,
                "  {shown}: lines {}{}",
                percent(f.totals.lines.covered, f.totals.lines.total),
                if f.stale { " (changed since)" } else { "" }
            );
        }
        if files.len() > MAX_COVERAGE_FILES {
            let _ = writeln!(text, "  {} more files", files.len() - MAX_COVERAGE_FILES);
        }
        Ok(ContextItem {
            file_name: Some(format!("coverage {}", result.id.0)),
            path: None,
            language: "coverage".into(),
            text,
            revision: result.id.0,
            lines: None,
        })
    }

    /// Context source `sorite.context.profile`: a ready profile's summary
    /// and hottest functions by self weight, as sampled.
    pub(crate) fn profile_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Profile { profile } = request else {
            return Err(wrong_source());
        };
        let id = crate::profiling::ProfileId(*profile);
        let entry = self
            .performance_profiles()
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| HostError::Unavailable("that profile is gone".into()))?;
        let (Some(summary), Some(data)) = (&entry.summary, self.performance_profile(id)) else {
            return Err(HostError::Unavailable("that profile is not ready".into()));
        };
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        self.sharing_allowed()?;
        let total = data.total().max(1);
        let mut text = format!(
            "profile {} ({}, {}): {} {} total over {} stacks, {} functions{}\n",
            id.0,
            entry.label,
            entry.profiler,
            summary.total,
            summary.unit.label(),
            summary.stacks,
            summary.frames,
            if summary.dropped > 0 {
                "; incomplete (bounds reached)"
            } else {
                ""
            }
        );
        text.push_str("hottest functions (self, total; sampled, not exact):\n");
        for hot in data.hotspots(MAX_HOTSPOTS) {
            let frame = data.frame(hot.frame);
            // A frame's file is named only when it is a shared workspace
            // file; other paths (libraries, the runtime) stay unnamed.
            let place = frame
                .file
                .as_deref()
                .map(Path::new)
                .filter(|p| p.is_absolute())
                .and_then(|p| self.shared_display(p))
                .map(|p| match frame.line {
                    Some(line) => format!(" at {p}:{line}"),
                    None => format!(" at {p}"),
                })
                .unwrap_or_default();
            let _ = writeln!(
                text,
                "  {:5.1}% {:5.1}% {}{place}",
                hot.self_weight as f64 * 100.0 / total as f64,
                hot.total_weight as f64 * 100.0 / total as f64,
                clip(&frame.name, 200)
            );
        }
        Ok(ContextItem {
            file_name: Some(format!("profile {}", id.0)),
            path: None,
            language: "profile".into(),
            text,
            revision: id.0,
            lines: None,
        })
    }
}

/// `YYYY-MM-DD` (UTC) of a Unix time.
pub(crate) fn time_label(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{m:02}-{d:02}", if m <= 2 { y + 1 } else { y })
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_and_clipping() {
        assert_eq!(super::time_label(0), "1970-01-01");
        assert_eq!(super::time_label(1_797_356_056), "2026-12-15");
        assert_eq!(super::clip("abcdef", 3), "abc…");
        assert_eq!(super::percent(1, 4), "25.0% (1/4)");
        assert_eq!(super::percent(0, 0), "n/a");
    }
}
