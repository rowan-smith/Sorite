//! Git content at a revision (for the shared diff) and staging.
//!
//! Content is read as stored objects (`ls-files`, `ls-tree`, `cat-file
//! blob`): no filters, text conversion or external diff run. Staging the
//! whole file uses `git add` with every filter driver turned off, so a path
//! that a filter attribute converts is refused rather than stored
//! unconverted. Staging part of a file builds the new index content here,
//! from the index and the file on disk as they were previewed, writes it as
//! a blob (`hash-object --no-filters`) and points the index at it
//! (`update-index --index-info`). Hooks never run (`core.hooksPath` is
//! empty), so the index write starts nothing either.

use std::path::Path;
use std::time::Duration;

use super::command;
use crate::diff::{self, Apply, Content, DiffLimits, Snapshot};
use crate::model::{ChangeAction, ChangeRequest, Comparison, Repository, Side, VcsError};
use crate::provider::StatusContext;

/// The revision id of the index.
pub const INDEX: &str = ":index";
pub const HEAD: &str = "HEAD";
pub const STAGE: &str = "git.stage";
pub const UNSTAGE: &str = "git.unstage";

/// Waits between tries while another Git process holds the index, about a
/// second in all.
const INDEX_WAITS: [Duration; 5] = [
    Duration::from_millis(30),
    Duration::from_millis(60),
    Duration::from_millis(120),
    Duration::from_millis(240),
    Duration::from_millis(480),
];

pub fn comparisons() -> Vec<Comparison> {
    let rev = |r: &str| Side::Revision(r.into());
    vec![
        Comparison {
            id: "git.index-working".into(),
            label: "Unstaged changes (index ↔ working tree)".into(),
            left: rev(INDEX),
            right: Side::Working,
        },
        Comparison {
            id: "git.head-index".into(),
            label: "Staged changes (HEAD ↔ index)".into(),
            left: rev(HEAD),
            right: rev(INDEX),
        },
        Comparison {
            id: "git.head-working".into(),
            label: "All changes (HEAD ↔ working tree)".into(),
            left: rev(HEAD),
            right: Side::Working,
        },
    ]
}

pub fn actions() -> Vec<ChangeAction> {
    vec![
        ChangeAction {
            id: STAGE.into(),
            label: "Stage".into(),
            left: Side::Revision(INDEX.into()),
            right: Side::Working,
            apply: Apply::TakeIntoLeft,
            partial: true,
        },
        ChangeAction {
            id: UNSTAGE.into(),
            label: "Unstage".into(),
            left: Side::Revision(HEAD.into()),
            right: Side::Revision(INDEX.into()),
            apply: Apply::RevertInRight,
            partial: true,
        },
    ]
}

/// A revision a person may type: a branch, tag, commit or expression.
/// Never an option, never whitespace or control characters.
pub fn valid_revision(rev: &str) -> bool {
    rev == INDEX
        || (!rev.is_empty()
            && rev.len() <= 256
            && !rev.starts_with('-')
            && !rev.starts_with(':')
            && !rev.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// `path` relative to the repository, with `/`.
pub fn relative(repo: &Repository, path: &Path) -> Result<String, VcsError> {
    let rel = path.strip_prefix(&repo.root).map_err(|_| {
        VcsError::Refused(format!(
            "{} is not in the repository at {}",
            path.display(),
            repo.root.display()
        ))
    })?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        return Err(VcsError::Refused(
            "the repository itself is not a file".into(),
        ));
    }
    Ok(parts.join("/"))
}

/// One Git invocation context for a repository.
pub(super) struct Git<'a> {
    pub git: &'a Path,
    pub repo: &'a Repository,
    pub filters: Vec<String>,
    pub ctx: &'a StatusContext,
    pub operation: u64,
}

impl Git<'_> {
    pub fn run(&self, args: &[&str]) -> Result<Vec<u8>, VcsError> {
        command::run(
            self.git,
            &self.repo.root,
            &self.repo.storage,
            &self.filters,
            args,
            self.ctx,
            self.operation,
        )
    }

    /// See [`command::confirm_filters`]: after a read that may apply a
    /// filter (status, blame of the working tree).
    pub fn confirm_filters(&self) -> Result<(), VcsError> {
        command::confirm_filters(
            self.git,
            &self.repo.root,
            &self.repo.storage,
            &self.filters,
            self.ctx,
            self.operation,
        )
    }

    pub(super) fn run_input(&self, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, VcsError> {
        command::run_with_input(
            self.git,
            &self.repo.root,
            &self.repo.storage,
            &self.filters,
            args,
            Some(input),
            self.ctx,
            self.operation,
        )
    }

    /// `(mode, object id)` of `rel` at `revision`, `None` when absent.
    pub(super) fn entry(
        &self,
        rel: &str,
        revision: &str,
    ) -> Result<Option<(String, String)>, VcsError> {
        if revision == INDEX {
            let out = self.run(&["ls-files", "-s", "-z", "--", rel])?;
            let entries: Vec<&[u8]> = out.split(|b| *b == 0).filter(|e| !e.is_empty()).collect();
            let Some(first) = entries.first() else {
                return Ok(None);
            };
            // `<mode> <oid> <stage>\t<path>`
            let line = String::from_utf8_lossy(first);
            let (meta, _) = line.split_once('\t').unwrap_or((&line, ""));
            let mut parts = meta.split(' ');
            let (Some(mode), Some(oid), Some(stage)) = (parts.next(), parts.next(), parts.next())
            else {
                return Err(VcsError::Failed(format!("unexpected index entry: {line}")));
            };
            if entries.len() > 1 || stage != "0" {
                return Err(VcsError::Refused(format!(
                    "{rel} has a merge conflict; resolve it first"
                )));
            }
            return Ok(Some((mode.to_owned(), oid.to_owned())));
        }
        if !valid_revision(revision) {
            return Err(VcsError::Refused(format!("`{revision}` is not a revision")));
        }
        let spec = format!("{revision}^{{commit}}");
        let commit = match self.run(&["rev-parse", "--verify", "-q", "--end-of-options", &spec]) {
            Ok(out) => String::from_utf8_lossy(&out).trim().to_owned(),
            // An unborn branch has no HEAD: every file is new.
            Err(VcsError::Failed(_)) if revision == HEAD => return Ok(None),
            Err(VcsError::Failed(_)) => {
                return Err(VcsError::Refused(format!("no revision `{revision}` here")));
            }
            Err(e) => return Err(e),
        };
        let out = self.run(&["ls-tree", "-z", &commit, "--", rel])?;
        let Some(first) = out.split(|b| *b == 0).find(|e| !e.is_empty()) else {
            return Ok(None);
        };
        // `<mode> <type> <oid>\t<path>`
        let line = String::from_utf8_lossy(first);
        let (meta, _) = line.split_once('\t').unwrap_or((&line, ""));
        let mut parts = meta.split(' ');
        let (Some(mode), Some(_kind), Some(oid)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(VcsError::Failed(format!("unexpected tree entry: {line}")));
        };
        if mode == "040000" {
            return Err(VcsError::Refused(format!(
                "{rel} is a folder at {revision}"
            )));
        }
        Ok(Some((mode.to_owned(), oid.to_owned())))
    }

    pub fn content(&self, rel: &str, revision: &str) -> Result<Snapshot, VcsError> {
        let Some((mode, oid)) = self.entry(rel, revision)? else {
            return Ok(Snapshot::missing());
        };
        self.object(&mode, &oid)
    }

    /// The content of one object, bounded (a gitlink reads as Git shows it).
    pub(super) fn object(&self, mode: &str, oid: &str) -> Result<Snapshot, VcsError> {
        let token = format!("{mode}:{oid}");
        if mode == "160000" {
            // A submodule: its recorded commit, as Git shows it.
            return Ok(Snapshot {
                content: Content::Text(format!("Subproject commit {oid}\n")),
                token,
            });
        }
        let size: u64 = String::from_utf8_lossy(&self.run(&["cat-file", "-s", oid])?)
            .trim()
            .parse()
            .map_err(|_| VcsError::Failed("Git reported no object size".into()))?;
        if size > diff::MAX_CONTENT_BYTES as u64 {
            return Ok(Snapshot {
                content: Content::TooLarge { size },
                token,
            });
        }
        let bytes = self.run(&["cat-file", "blob", oid])?;
        Ok(Snapshot {
            content: Content::from_bytes(bytes, size),
            token,
        })
    }

    /// Refuse paths that a filter driver or encoding attribute converts:
    /// staging them here would store unconverted content.
    fn check_unconverted(&self, rel: &str) -> Result<(), VcsError> {
        let out = self.run(&[
            "check-attr",
            "-z",
            "filter",
            "working-tree-encoding",
            "--",
            rel,
        ])?;
        let fields: Vec<String> = out
            .split(|b| *b == 0)
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect();
        for record in fields.chunks(3) {
            if let [_, attr, value] = record
                && value != "unspecified"
                && value != "unset"
            {
                return Err(VcsError::Refused(format!(
                    "{rel} is converted by its `{attr}` attribute ({value}); stage it in a terminal"
                )));
            }
        }
        Ok(())
    }

    pub(super) fn has_head(&self) -> Result<bool, VcsError> {
        match self.run(&["rev-parse", "--verify", "-q", "HEAD^{commit}"]) {
            Ok(_) => Ok(true),
            Err(VcsError::Failed(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Another Git process can hold the index for the moment it writes it.
    /// Then nothing was changed here, so the whole change is made again:
    /// what it was made from is compared again too, because the other
    /// process may have staged something else. A lock that stays belongs to
    /// a longer run, or was left behind; it is reported and never removed.
    pub fn apply(&self, request: &ChangeRequest) -> Result<(), VcsError> {
        for wait in INDEX_WAITS {
            match self.apply_once(request) {
                Err(VcsError::Refused(why)) if why.starts_with(command::LOCKED) => {
                    if self.ctx.cancel.is_cancelled() {
                        return Err(VcsError::Cancelled);
                    }
                    std::thread::sleep(wait);
                }
                done => return done,
            }
        }
        self.apply_once(request)
    }

    fn apply_once(&self, request: &ChangeRequest) -> Result<(), VcsError> {
        let rel = relative(self.repo, &request.path)?;
        let old_rel = match &request.old_path {
            Some(old) => Some(relative(self.repo, old)?),
            None => None,
        };
        let mut paths = vec![rel.as_str()];
        if let Some(old) = &old_rel {
            paths.push(old);
        }
        match (request.action.as_str(), &request.partial) {
            (STAGE, None) => {
                for p in &paths {
                    self.check_unconverted(p)?;
                }
                let mut args = vec!["add", "-A", "--"];
                args.extend(&paths);
                self.run(&args)?;
                Ok(())
            }
            (UNSTAGE, None) => {
                if self.has_head()? {
                    let mut args = vec!["reset", "-q", "--"];
                    args.extend(&paths);
                    // Exit status 1 without a word only says that the
                    // index still differs.
                    match self.run(&args) {
                        Ok(_) => Ok(()),
                        Err(VcsError::Failed(m)) if m == command::QUIET_EXIT_ONE => Ok(()),
                        Err(e) => Err(e),
                    }
                } else {
                    let mut args = vec!["rm", "--cached", "-q", "-r", "--ignore-unmatch", "--"];
                    args.extend(&paths);
                    self.run(&args)?;
                    Ok(())
                }
            }
            (STAGE, Some(part)) => {
                self.check_unconverted(&rel)?;
                let index = self.content(&rel, INDEX)?;
                let working = diff::read_working(&request.path)?;
                let index_entry = self.entry(&rel, INDEX)?;
                let mode = match &index_entry {
                    Some((mode, _)) => mode.clone(),
                    None => working_mode(&request.path),
                };
                let new = self.partial_text(&index, &working, part, Apply::TakeIntoLeft)?;
                self.write_index(&rel, &mode, new, &index.token)
            }
            (UNSTAGE, Some(part)) => {
                let head = self.content(&rel, HEAD)?;
                let index = self.content(&rel, INDEX)?;
                let Some((mode, _)) = self.entry(&rel, INDEX)? else {
                    return Err(VcsError::Refused(format!("{rel} has nothing staged")));
                };
                let new = self.partial_text(&head, &index, part, Apply::RevertInRight)?;
                self.write_index(&rel, &mode, new, &index.token)
            }
            (other, _) => Err(VcsError::Refused(format!("Git has no action `{other}`"))),
        }
    }

    fn partial_text(
        &self,
        left: &Snapshot,
        right: &Snapshot,
        part: &crate::model::PartialChange,
        apply: Apply,
    ) -> Result<String, VcsError> {
        if left.token != part.left_token {
            return Err(VcsError::Stale("the older side".into()));
        }
        if right.token != part.right_token {
            return Err(VcsError::Stale("the newer side".into()));
        }
        let text = |s: &Snapshot| -> Result<String, VcsError> {
            match &s.content {
                Content::Text(t) => Ok(t.clone()),
                Content::Missing => Ok(String::new()),
                Content::Binary { .. } | Content::TooLarge { .. } => Err(VcsError::Refused(
                    "only text can be applied in part; use the whole file".into(),
                )),
            }
        };
        if matches!(right.content, Content::Missing) && apply == Apply::TakeIntoLeft {
            return Err(VcsError::Refused(
                "the file was deleted; stage the whole file".into(),
            ));
        }
        let (left, right) = (text(left)?, text(right)?);
        let computed = diff::diff_texts(&left, &right, DiffLimits::default(), &self.ctx.cancel)?;
        if !computed.exact || computed.hunks != part.hunks {
            return Err(VcsError::Stale("the changes".into()));
        }
        if part.selection.is_empty() || !part.selection.within(&computed.hunks) {
            return Err(VcsError::Refused("the selection holds no change".into()));
        }
        Ok(diff::apply_selection(
            &left,
            &right,
            &computed.hunks,
            &part.selection,
            apply,
        ))
    }

    /// Store `text` as `rel`'s index content, if the index entry is still
    /// the one previewed (`expected` token).
    fn write_index(
        &self,
        rel: &str,
        mode: &str,
        text: String,
        expected: &str,
    ) -> Result<(), VcsError> {
        let oid = String::from_utf8_lossy(&self.run_input(
            &["hash-object", "-w", "--no-filters", "--stdin"],
            text.into_bytes(),
        )?)
        .trim()
        .to_owned();
        if oid.is_empty() || !oid.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(VcsError::Failed("Git returned no object id".into()));
        }
        // The index may have changed while the blob was written.
        if self.content(rel, INDEX)?.token != expected {
            return Err(VcsError::Stale("the index".into()));
        }
        let mut info = format!("{mode} {oid}\t{rel}").into_bytes();
        info.push(0);
        self.run_input(&["update-index", "--add", "-z", "--index-info"], info)?;
        Ok(())
    }
}

#[cfg(unix)]
fn working_mode(path: &Path) -> String {
    use std::os::unix::fs::PermissionsExt;
    let exec = std::fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false);
    if exec { "100755" } else { "100644" }.into()
}

#[cfg(not(unix))]
fn working_mode(_path: &Path) -> String {
    "100644".into()
}
