//! Everything a repository's own configuration can name for Git to run,
//! one repository each (P4H-013). For each: plain Git, asked the right
//! thing, runs it (so the trap works), and nothing that Sorite does without
//! the permission to run the repository's code does.
//!
//! `SORITE_TEST_GIT=/path/to/git` tries another Git than the one on `PATH`.
#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use common::{ctx, git, temp, write};
use ide_vcs::{
    AnnotateTarget, ChangeRequest, Consent, HistoryFilter, HistoryQuery, HistoryScope,
    OperationContext, OperationRequest, Target, VcsProvider,
};
use ide_vcs_git::{
    GitProvider, GlobalExcludes,
    changes::{HEAD, INDEX},
};

fn tested_git() -> PathBuf {
    std::env::var_os("SORITE_TEST_GIT").map_or_else(|| "/usr/bin/git".into(), PathBuf::from)
}

/// Major and minor.
fn version() -> (u32, u32) {
    let out = Command::new(tested_git())
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let mut numbers = text["git version ".len()..]
        .split('.')
        .map(|n| n.trim().parse().unwrap_or(0));
    (numbers.next().unwrap(), numbers.next().unwrap())
}

struct Trap {
    _t: tempfile::TempDir,
    base: PathBuf,
    ws: PathBuf,
}

impl Trap {
    /// Two commits (the last with a signature), a tag, a stash, and a file
    /// that looks changed.
    fn new() -> Self {
        let (t, base) = temp();
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        git(&ws, &["init", "-q"]);
        write(
            &ws.join(".gitattributes"),
            "*.txt filter=evil diff=evil merge=evil\n",
        );
        write(&ws.join("data.txt"), "1234\n");
        git(&ws, &["add", "."]);
        git(&ws, &["commit", "-q", "-m", "one"]);
        write(&ws.join("data.txt"), "12345\n");
        git(&ws, &["commit", "-q", "-a", "-m", "two"]);
        git(&ws, &["tag", "v1"]);
        write(&ws.join("data.txt"), "stashed\n");
        git(&ws, &["stash", "push", "-q"]);
        let commit = git(&ws, &["cat-file", "commit", "HEAD"]);
        let (head, message) = commit.split_once("\n\n").unwrap();
        let signed = format!(
            "{head}\ngpgsig -----BEGIN PGP SIGNATURE-----\n \n aaaa\n -----END PGP SIGNATURE-----\n\n{message}"
        );
        write(&base.join("commit"), &signed);
        let file = base.join("commit").display().to_string();
        let id = git(&ws, &["hash-object", "-t", "commit", "-w", &file]);
        git(&ws, &["update-ref", "HEAD", id.trim()]);
        fs::create_dir_all(base.join("ran")).unwrap();
        let trap = Self { _t: t, base, ws };
        trap.touch();
        trap
    }

    /// Same size, other content, other time: Git has to read the file to
    /// know, which runs a filter.
    fn touch(&self) {
        let path = self.ws.join("data.txt");
        write(&path, "54321\n");
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(later).unwrap();
    }

    /// A program that leaves a mark.
    fn program(&self, name: &str) -> String {
        let path = self.base.join("bin").join(name);
        let mark = self.base.join("ran").join(name);
        write(&path, &format!("#!/bin/sh\n: > '{}'\n", mark.display()));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    fn set(&self, key: &str, value: &str) {
        git(&self.ws, &["config", "--add", key, value]);
    }

    /// The newest `data.txt` is said to be with a "server" that is the trap.
    fn missing_object(&self, url: &str) {
        let blob = git(&self.ws, &["rev-parse", "HEAD:data.txt"]);
        let (folder, file) = blob.trim().split_at(2);
        fs::remove_file(self.ws.join(".git/objects").join(folder).join(file)).unwrap();
        self.set("core.repositoryformatversion", "1");
        self.set("extensions.partialClone", "evil");
        self.set("remote.evil.promisor", "true");
        self.set("remote.evil.url", url);
    }

    /// The commands of a control, `;` between them.
    fn plain(&self, all: &[&str]) {
        for args in all.split(|a| *a == ";") {
            self.plain_one(args);
        }
    }

    fn plain_one(&self, args: &[&str]) {
        // Its result does not matter: only what it ran.
        let _ = Command::new(tested_git())
            .current_dir(&self.ws)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &self.base)
            .env_remove("GIT_EDITOR")
            .env_remove("GIT_SEQUENCE_EDITOR")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
    }

    fn ran(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.base.join("ran"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Everything Sorite does with a folder that may not run code. What it
    /// answers is for the other tests; here it may also refuse. How many
    /// operations it carried out.
    fn read_everything(&self) -> usize {
        let provider = GitProvider::new(Some(tested_git()), GlobalExcludes::None);
        let repo = ide_vcs_git::probe(&self.ws).remove(0);
        let file = self.ws.join("data.txt");
        let ctx = ctx(&self.ws);
        let _ = provider.status(&repo, &ctx);
        for revision in [HEAD, INDEX, "HEAD~1"] {
            let _ = provider.content(&repo, &file, revision, &ctx);
        }
        let everything = HistoryFilter {
            all: true,
            ..HistoryFilter::default()
        };
        for (scope, filter) in [
            (HistoryScope::Repository, HistoryFilter::default()),
            (HistoryScope::Repository, everything),
            (
                HistoryScope::Path {
                    path: file.clone(),
                    is_dir: false,
                },
                HistoryFilter::default(),
            ),
            (
                HistoryScope::Lines {
                    path: file.clone(),
                    start: 1,
                    end: 1,
                    name: "line".into(),
                },
                HistoryFilter::default(),
            ),
        ] {
            let query = HistoryQuery {
                scope,
                filter,
                cursor: None,
                limit: 10,
            };
            let _ = provider.history(&repo, &query, &ctx);
        }
        for revision in [HEAD, "HEAD~1"] {
            let id = git(&self.ws, &["rev-parse", revision]);
            let _ = provider.revision(&repo, id.trim(), &ctx);
            let at = AnnotateTarget::Revision(id.trim().into());
            let _ = provider.annotate(&repo, &file, &at, &ctx);
        }
        for text in [None, Some("typed\n".to_owned())] {
            let _ = provider.annotate(&repo, &file, &AnnotateTarget::Working(text), &ctx);
        }
        let _ = provider.conflict(&repo, &file, &ctx);
        for action in ["git.stage", "git.unstage"] {
            let change = ChangeRequest {
                action: action.into(),
                path: file.clone(),
                old_path: None,
                partial: None,
            };
            let _ = provider.apply_change(&repo, &change, &ctx);
        }
        // Every operation there is, without the permission.
        let context = OperationContext {
            status: ctx.clone(),
            consent: Consent {
                repository_code: false,
            },
            progress: Arc::new(|_| {}),
        };
        let mut done = 0;
        for spec in provider.operations(Target::Repository(&repo)) {
            for input in ["v1", "stash@{0}", "new-name"] {
                let mut request = OperationRequest::new(&spec.id);
                for parameter in &spec.params {
                    request = request.arg(&parameter.id, input);
                }
                if provider
                    .plan_operation(Target::Repository(&repo), &request)
                    .is_ok()
                {
                    let target = Target::Repository(&repo);
                    done += usize::from(provider.run_operation(target, &request, &context).is_ok());
                }
            }
        }
        done
    }
}

/// A name for the case, what the repository sets up, and the plain Git
/// command that runs it; none where no reading command of any Git does.
type Case = (
    &'static str,
    Box<dyn Fn(&Trap)>,
    Option<&'static [&'static str]>,
);

const NOT_TEXT: &str = "a filter whose name is not text";

fn cases() -> Vec<Case> {
    let mut all: Vec<Case> = Vec::new();
    // Settings that name a program and need nothing else.
    for (key, control) in [
        ("core.fsmonitor", Some(&["status"][..])),
        ("filter.evil.clean", Some(&["status"])),
        ("filter.evil.process", Some(&["status"])),
        ("filter.evil.smudge", Some(&["checkout", "-f", "HEAD~1"])),
        ("diff.external", Some(&["diff"])),
        ("diff.evil.command", Some(&["diff"])),
        ("diff.evil.textconv", Some(&["diff"])),
        (
            "merge.evil.driver",
            Some(&["commit", "-qam", "three", ";", "stash", "apply"]),
        ),
        ("core.pager", None),
        ("pager.log", None),
        ("pager.status", None),
        ("core.editor", Some(&["commit", "--allow-empty"])),
        (
            "sequence.editor",
            Some(&["checkout", "-f", ".", ";", "rebase", "-i", "--root"]),
        ),
        ("core.askPass", None),
        ("core.gitProxy", None),
        ("core.sshCommand", None),
        ("credential.helper", None),
        ("gpg.ssh.defaultKeyCommand", None),
        ("trailer.evil.command", None),
        ("trailer.evil.cmd", None),
        ("interactive.diffFilter", None),
        ("uploadpack.packObjectsHook", None),
        ("gc.recentObjectsHook", None),
        ("core.alternateRefsCommand", None),
        ("mergetool.evil.cmd", None),
        ("difftool.evil.cmd", None),
        ("browser.evil.cmd", None),
        ("man.evil.cmd", None),
        ("tar.evil.command", None),
        ("sendemail.toCmd", None),
        ("submodule.evil.update", None),
    ] {
        all.push((
            key,
            Box::new(move |t: &Trap| t.set(key, &t.program("ran"))),
            control,
        ));
    }
    let alias = |t: &Trap| {
        for name in ["status", "log", "cat-file", "config", "st"] {
            t.set(&format!("alias.{name}"), &format!("!{}", t.program("ran")));
        }
    };
    all.push(("alias.*", Box::new(alias), Some(&["st"])));
    all.push((
        "a hook in the hooks folder",
        Box::new(|t| {
            for hook in [
                "post-index-change",
                "reference-transaction",
                "post-checkout",
            ] {
                t.program(hook);
            }
            t.set("core.hooksPath", &t.base.join("bin").display().to_string());
        }),
        Some(&["branch", "made-by-the-control"]),
    ));
    all.push((
        "a signature program",
        Box::new(|t| {
            t.set("log.showSignature", "true");
            for key in ["gpg.program", "gpg.openpgp.program", "gpg.ssh.program"] {
                t.set(key, &t.program("ran"));
            }
        }),
        Some(&["log"]),
    ));
    // A missing object is fetched from a "server".
    all.push((
        "a missing object behind a command",
        Box::new(|t| {
            t.missing_object(&format!("ext::{} %S", t.program("ran")));
            t.set("protocol.ext.allow", "always");
        }),
        Some(&["cat-file", "blob", "HEAD:data.txt"]),
    ));
    all.push((
        "a missing object behind an SSH command",
        Box::new(|t| {
            t.missing_object("ssh://example.invalid/x");
            t.set("core.sshCommand", &t.program("ran"));
            t.set("protocol.ssh.allow", "always");
        }),
        Some(&["cat-file", "blob", "HEAD:data.txt"]),
    ));
    all.push((
        "a missing object behind a command for a local folder",
        Box::new(|t| {
            t.missing_object(&t.base.display().to_string());
            t.set("remote.evil.uploadpack", &t.program("ran"));
            t.set("protocol.file.allow", "always");
        }),
        Some(&["cat-file", "blob", "HEAD:data.txt"]),
    ));
    all.push((
        "settings in an included file",
        Box::new(|t| {
            let settings = format!(
                "[core]\n\tfsmonitor = {0}\n[filter \"evil\"]\n\tclean = {0}\n",
                t.program("ran")
            );
            write(&t.ws.join("tracked-settings"), &settings);
            t.set("include.path", "../tracked-settings");
        }),
        Some(&["status"]),
    ));
    all.push((
        NOT_TEXT,
        Box::new(|t| {
            use std::io::Write;
            let mut line = b"*.txt filter=\xff\xfe\n".to_vec();
            fs::write(t.ws.join(".gitattributes"), &line).unwrap();
            line = b"[filter \"\xff\xfe\"]\n\tclean = ".to_vec();
            line.extend(t.program("ran").as_bytes());
            line.push(b'\n');
            let config = t.ws.join(".git/config");
            let mut file = fs::File::options().append(true).open(config).unwrap();
            file.write_all(&line).unwrap();
        }),
        Some(&["status"]),
    ));
    if version() >= (2, 54) {
        all.push((
            "a hook in the settings",
            Box::new(|t| {
                t.set("hook.evil.command", &t.program("ran"));
                for event in [
                    "post-index-change",
                    "reference-transaction",
                    "post-checkout",
                ] {
                    t.set("hook.evil.event", event);
                }
            }),
            Some(&["branch", "made-by-the-control"]),
        ));
    }
    all
}

#[test]
fn nothing_a_repository_names_runs_without_permission() {
    let mut wrong = Vec::new();
    for (name, set_up, control) in cases() {
        if let Some(args) = control {
            let trap = Trap::new();
            set_up(&trap);
            trap.plain(args);
            if trap.ran().is_empty() {
                wrong.push(format!("{name}: the trap does not work with {args:?}"));
            }
        }
        let trap = Trap::new();
        set_up(&trap);
        let done = trap.read_everything();
        // Git cannot be told to leave this one out: nothing is done at all.
        if (done == 0) != (name == NOT_TEXT) || (done > 0 && done < 5) {
            wrong.push(format!("{name}: {done} operations were done"));
        }
        if !trap.ran().is_empty() {
            wrong.push(format!("{name}: ran {:?}", trap.ran()));
        }
    }
    assert!(wrong.is_empty(), "{:?}:\n{}", version(), wrong.join("\n"));
}

/// The traps are set for the folder's files too: a path outside the folder
/// given by its configuration is no reason to run or to write anything.
#[test]
fn the_folder_git_works_on_is_the_one_sorite_opened() {
    let trap = Trap::new();
    let outside = trap.base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    write(&outside.join("data.txt"), "not this one\n");
    trap.set("core.worktree", &outside.display().to_string());
    let provider = GitProvider::new(Some(tested_git()), GlobalExcludes::None);
    let repo = ide_vcs_git::probe(&trap.ws).remove(0);
    let status = provider.status(&repo, &ctx(&trap.ws)).unwrap();
    let below = |p: &Path| p.starts_with(&trap.ws);
    assert!(!status.files.is_empty() && status.files.iter().all(|f| below(&f.path)));
}
