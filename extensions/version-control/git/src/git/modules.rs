//! Git submodules and linked worktrees: what `.gitmodules` declares, the
//! state of each submodule, and which branches are checked out where.
//!
//! Both are Git-only. Each submodule and each linked worktree is a
//! repository of its own in the shared registry (status, staging, history
//! and annotation work there as anywhere); this module adds what only
//! makes sense from the parent: recorded versus checked-out commits and
//! the worktree list. Discovery never initialises or updates anything.

use std::fs;
use std::path::{Path, PathBuf};

use super::changes::Git;
use super::files::{MAX_RULE_FILE_BYTES, read_bounded, resolve};
use super::{DETACHED, GitProvider, UNINITIALISED};
use crate::model::{Repository, VcsError};
use crate::operation::{Choice, MAX_ITEMS};
use crate::provider::{StatusContext, VcsProvider};

/// Submodule levels a recursive inspection descends, at most.
const MAX_DEPTH: usize = 8;

/// One `[submodule]` section of `.gitmodules`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    /// Relative to the repository root, `/`-separated.
    pub path: String,
    pub url: Option<String>,
}

/// A plain relative path inside the repository.
pub fn valid_module_path(relative: &str) -> bool {
    !relative.is_empty()
        && !Path::new(relative).is_absolute()
        && !relative.starts_with('-')
        && !relative.contains('\\')
        && relative
            .split('/')
            .all(|p| !p.is_empty() && p != ".." && p != "." && p != ".git")
}

/// The submodules `root/.gitmodules` declares (files only, bounded).
pub fn declared(root: &Path) -> Vec<Declared> {
    let Some(text) = read_bounded(&root.join(".gitmodules"), MAX_RULE_FILE_BYTES) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&text);
    let mut found: Vec<Declared> = Vec::new();
    let mut current: Option<Declared> = None;
    let finish = |d: Option<Declared>, found: &mut Vec<Declared>| {
        if let Some(d) = d
            && valid_module_path(&d.path)
            && found.len() < super::MAX_SUBMODULES
        {
            found.push(d);
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("[submodule") {
            finish(current.take(), &mut found);
            let name = rest
                .trim_end_matches(']')
                .trim()
                .trim_matches('"')
                .to_owned();
            current = Some(Declared {
                name,
                path: String::new(),
                url: None,
            });
            continue;
        }
        if line.starts_with('[') {
            finish(current.take(), &mut found);
            continue;
        }
        let (Some(d), Some((key, value))) = (current.as_mut(), line.split_once('=')) else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_owned();
        match key.trim().to_ascii_lowercase().as_str() {
            "path" => d.path = value.trim_end_matches('/').to_owned(),
            "url" => d.url = Some(value),
            _ => {}
        }
    }
    finish(current.take(), &mut found);
    found
}

/// `root` joined with a `/`-separated relative path.
pub fn join(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |p, c| p.join(c))
}

/// Branches checked out in the main and linked worktrees that share
/// `common` storage: `(branch, worktree root)`. Files only.
pub fn checked_out(common: &Path) -> Vec<(String, PathBuf)> {
    let branch_of = |git_dir: &Path| -> Option<String> {
        let text = read_bounded(&git_dir.join("HEAD"), 4096)?;
        let text = String::from_utf8_lossy(&text);
        text.trim()
            .strip_prefix("ref:")?
            .trim()
            .strip_prefix("refs/heads/")
            .map(str::to_owned)
    };
    let mut found = Vec::new();
    if common.file_name().is_some_and(|n| n == ".git")
        && let (Some(b), Some(root)) = (branch_of(common), common.parent())
    {
        found.push((b, root.to_path_buf()));
    }
    // A rebase in progress keeps the branch busy too.
    for state in ["rebase-merge/head-name", "rebase-apply/head-name"] {
        if let Some(t) = read_bounded(&common.join(state), 4096)
            && let Some(b) = String::from_utf8_lossy(&t)
                .trim()
                .strip_prefix("refs/heads/")
            && let Some(root) = common.parent()
        {
            found.push((b.to_owned(), root.to_path_buf()));
        }
    }
    if let Ok(entries) = fs::read_dir(common.join("worktrees")) {
        for entry in entries.flatten().take(MAX_ITEMS) {
            let dir = entry.path();
            let Some(branch) = branch_of(&dir) else {
                continue;
            };
            let root = read_bounded(&dir.join("gitdir"), 64 * 1024)
                .map(|t| resolve(&dir, &String::from_utf8_lossy(&t)))
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or(dir);
            found.push((branch, root));
        }
    }
    found
}

/// The main worktree and every linked one of `common` (files only).
pub fn worktree_roots(common: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if common.file_name().is_some_and(|n| n == ".git")
        && let Some(root) = common.parent()
    {
        roots.push(root.to_path_buf());
    }
    if let Ok(entries) = fs::read_dir(common.join("worktrees")) {
        for entry in entries.flatten().take(MAX_ITEMS) {
            let dir = entry.path();
            if let Some(root) = read_bounded(&dir.join("gitdir"), 64 * 1024)
                .map(|t| resolve(&dir, &String::from_utf8_lossy(&t)))
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .filter(|r| r.is_dir())
            {
                roots.push(root);
            }
        }
    }
    roots
}

/// The worktree other than `except` that has `branch` checked out.
pub fn checked_out_elsewhere(repo: &Repository, branch: &str) -> Option<PathBuf> {
    let here = super::canonicalize(&repo.root).unwrap_or_else(|_| repo.root.clone());
    checked_out(&repo.common_storage)
        .into_iter()
        .find(|(b, root)| {
            b == branch && super::canonicalize(root).unwrap_or_else(|_| root.clone()) != here
        })
        .map(|(_, root)| root)
}

/// One record of `git worktree list --porcelain -z`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub bare: bool,
    pub detached: bool,
    pub locked: Option<String>,
    pub prunable: Option<String>,
}

pub fn parse_worktrees(out: &[u8]) -> Vec<Worktree> {
    let mut list = Vec::new();
    let mut current: Option<Worktree> = None;
    for field in out.split(|b| *b == 0) {
        let field = String::from_utf8_lossy(field);
        if field.is_empty() {
            if let Some(w) = current.take() {
                list.push(w);
            }
            continue;
        }
        let (key, value) = field.split_once(' ').unwrap_or((&field, ""));
        if key == "worktree" {
            if let Some(w) = current.take() {
                list.push(w);
            }
            current = Some(Worktree {
                path: value.to_owned(),
                ..Worktree::default()
            });
            continue;
        }
        let Some(w) = current.as_mut() else {
            continue;
        };
        match key {
            "HEAD" => w.head = Some(value.to_owned()),
            "branch" => {
                w.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                )
            }
            "bare" => w.bare = true,
            "detached" => w.detached = true,
            "locked" => w.locked = Some(value.to_owned()),
            "prunable" => w.prunable = Some(value.to_owned()),
            _ => {}
        }
    }
    if let Some(w) = current.take() {
        list.push(w);
    }
    list.truncate(MAX_ITEMS);
    list
}

/// Worktrees as inspection items: the path is the value.
pub fn worktree_items(list: &[Worktree], here: &Path) -> Vec<Choice> {
    list.iter()
        .enumerate()
        .map(|(i, w)| {
            let mut detail: Vec<String> = Vec::new();
            if i == 0 {
                detail.push("main worktree".into());
            } else {
                detail.push("linked worktree".into());
            }
            if w.bare {
                detail.push("bare".into());
            }
            match (&w.branch, &w.head) {
                (Some(b), _) => detail.push(format!("branch {b}")),
                (None, Some(h)) if w.detached => {
                    detail.push(format!("detached at {}", &h[..h.len().min(7)]))
                }
                _ => {}
            }
            if Path::new(&w.path) == here {
                detail.push("this folder".into());
            }
            if let Some(reason) = &w.locked {
                detail.push(if reason.is_empty() {
                    "locked".into()
                } else {
                    format!("locked: {reason}")
                });
            }
            if let Some(reason) = &w.prunable {
                detail.push(format!("missing, can be pruned: {reason}"));
            }
            let item = Choice::new(w.path.clone(), w.path.clone()).detail(detail.join(" · "));
            if w.prunable.is_none() && !w.bare {
                item.at(PathBuf::from(&w.path))
            } else {
                item
            }
        })
        .collect()
}

/// What a linked worktree shares, for the inspection's message.
pub fn sharing_note(repo: &Repository) -> String {
    let per_worktree = read_bounded(&repo.common_storage.join("config"), MAX_RULE_FILE_BYTES)
        .and_then(|t| {
            super::files::config_bool(&String::from_utf8_lossy(&t), "extensions", "worktreeConfig")
        })
        .unwrap_or(false);
    format!(
        "Worktrees share commits, branches, tags, stashes and configuration ({}); each has its own HEAD, index and working tree{}",
        repo.common_storage.display(),
        if per_worktree {
            ", and its own config.worktree settings"
        } else {
            ""
        }
    )
}

/// State of one declared submodule, for people.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleState {
    pub declared: Declared,
    /// Relative to the repository the inspection started from.
    pub display_path: String,
    pub root: PathBuf,
    pub initialised: bool,
    /// The commit the parent records (index gitlink).
    pub recorded: Option<String>,
    /// The commit checked out in the submodule.
    pub checked_out: Option<String>,
    pub detached: bool,
    pub modified: bool,
    pub untracked: bool,
    pub depth: usize,
}

impl SubmoduleState {
    pub fn item(&self) -> Choice {
        let short = |s: &Option<String>| {
            s.as_deref()
                .map(|s| s[..s.len().min(7)].to_owned())
                .unwrap_or_else(|| "none".into())
        };
        let mut detail = vec![format!("recorded {}", short(&self.recorded))];
        if !self.initialised {
            detail.push("not initialised".into());
        } else {
            if self.checked_out != self.recorded {
                detail.push(format!(
                    "checked out {} (differs)",
                    short(&self.checked_out)
                ));
            }
            if self.detached {
                detail.push("detached HEAD".into());
            }
            if self.modified {
                detail.push("modified".into());
            }
            if self.untracked {
                detail.push("untracked files".into());
            }
        }
        if let Some(url) = &self.declared.url {
            detail.push(ide_process::redact(url));
        }
        let label = format!("{}{}", "  ".repeat(self.depth), self.display_path);
        Choice::new(self.display_path.clone(), label)
            .detail(detail.join(" · "))
            .at(self.root.clone())
    }
}

/// Recorded gitlinks of `paths` in the index of `git`'s repository.
fn recorded(git: &Git<'_>, paths: &[&str]) -> Result<Vec<(String, String)>, VcsError> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec!["ls-files", "-s", "-z", "--"];
    args.extend_from_slice(paths);
    let out = git.run(&args)?;
    Ok(out
        .split(|b| *b == 0)
        .filter_map(|e| {
            let line = String::from_utf8_lossy(e);
            let (meta, path) = line.split_once('\t')?;
            let mut p = meta.split(' ');
            (p.next()? == "160000").then(|| (path.to_owned(), p.next().unwrap_or("").to_owned()))
        })
        .collect())
}

impl GitProvider {
    /// Every declared submodule of `repo` with its state; nested ones too
    /// when `recursive`. Runs only hardened reads in each repository.
    pub fn submodules(
        &self,
        repo: &Repository,
        recursive: bool,
        ctx: &StatusContext,
    ) -> Result<Vec<SubmoduleState>, VcsError> {
        let mut out = Vec::new();
        self.collect_submodules(repo, "", 0, recursive, ctx, &mut out)?;
        Ok(out)
    }

    fn collect_submodules(
        &self,
        repo: &Repository,
        prefix: &str,
        depth: usize,
        recursive: bool,
        ctx: &StatusContext,
        out: &mut Vec<SubmoduleState>,
    ) -> Result<(), VcsError> {
        if ctx.cancel.is_cancelled() {
            return Err(VcsError::Cancelled);
        }
        let list = declared(&repo.root);
        let paths: Vec<&str> = list.iter().map(|d| d.path.as_str()).collect();
        let gitlinks = recorded(&self.session(repo, ctx)?, &paths)?;
        for d in list {
            if out.len() >= MAX_ITEMS {
                return Ok(());
            }
            let root = join(&repo.root, &d.path);
            let sub = super::probe(&root)
                .into_iter()
                .find(|r| r.root == root && r.initialised && !r.has_label(UNINITIALISED));
            let mut state = SubmoduleState {
                display_path: format!("{prefix}{}", d.path),
                root: root.clone(),
                initialised: sub.is_some(),
                recorded: gitlinks
                    .iter()
                    .find(|(p, _)| *p == d.path)
                    .map(|(_, oid)| oid.clone()),
                checked_out: None,
                detached: false,
                modified: false,
                untracked: false,
                depth,
                declared: d,
            };
            if let Some(sub) = &sub {
                state.detached = sub.has_label(DETACHED);
                let git = self.session(sub, ctx)?;
                state.checked_out = git
                    .run(&["rev-parse", "--verify", "-q", "HEAD^{commit}"])
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o).trim().to_owned());
                let report = self.status(
                    sub,
                    &StatusContext {
                        max_files: 1000,
                        ..ctx.clone()
                    },
                )?;
                state.modified = report
                    .files
                    .iter()
                    .any(|f| f.change != crate::model::Change::Untracked);
                state.untracked = report
                    .files
                    .iter()
                    .any(|f| f.change == crate::model::Change::Untracked);
            }
            let nested_prefix = format!("{}/", state.display_path);
            out.push(state);
            if recursive
                && depth + 1 < MAX_DEPTH
                && let Some(sub) = sub
            {
                self.collect_submodules(&sub, &nested_prefix, depth + 1, recursive, ctx, out)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitmodules_sections_are_read_and_unsafe_paths_dropped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(".gitmodules"),
            "[submodule \"lib\"]\n\tpath = libs/lib\n\turl = ../lib.git\n[submodule \"bad\"]\n\tpath = ../outside\n\turl = x\n[submodule \"opt\"]\n\tpath = -opt\n[core]\n\tpath = nope\n",
        )
        .unwrap();
        let d = declared(dir.path());
        assert_eq!(
            d,
            vec![Declared {
                name: "lib".into(),
                path: "libs/lib".into(),
                url: Some("../lib.git".into())
            }]
        );
    }

    #[test]
    fn worktree_records_are_parsed() {
        let out = b"worktree /r\0HEAD 1111111111\0branch refs/heads/main\0\0worktree /w\0HEAD 2222222222\0detached\0locked moving\0\0worktree /gone\0HEAD 3\0branch refs/heads/x\0prunable gitdir file points to non-existent location\0\0";
        let list = parse_worktrees(out);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].branch.as_deref(), Some("main"));
        assert!(list[1].detached);
        assert_eq!(list[1].locked.as_deref(), Some("moving"));
        let items = worktree_items(&list, Path::new("/w"));
        assert!(
            items[0]
                .detail
                .as_deref()
                .unwrap()
                .starts_with("main worktree · branch main")
        );
        assert!(
            items[1]
                .detail
                .as_deref()
                .unwrap()
                .contains("detached at 2222222")
        );
        assert!(items[1].detail.as_deref().unwrap().contains("this folder"));
        assert!(
            items[2]
                .detail
                .as_deref()
                .unwrap()
                .contains("can be pruned")
        );
    }
}
