//! Extensions' web panels (NF-022): where their pages run.
//!
//! A panel is shown by the preview host program started with
//! `--panel <extension id>` (`ide_preview_channel::panel`), so the
//! workbench never loads a browser engine. The rules this module keeps:
//!
//! * **one process per extension**: an extension's panels share its host;
//!   two extensions never do;
//! * **never shared**: a panel host is not the Markdown preview's host,
//!   and a preview host is never asked to show a panel;
//! * **own data, not kept**: each host's data store is in memory, in that
//!   process, and goes when it ends;
//! * **typed channel only**: what a page says arrives as opaque, bounded
//!   text for its own extension ([`PanelEvent::Message`]); it cannot
//!   reach the core, a command or another panel;
//! * **bounded**: at most [`MAX_PANEL_HOSTS`] at once; a host that breaks
//!   the channel's rules is ended.
//!
//! No extension can declare a panel yet (the manifest has no field for
//! one until the Tier 3 page contract; owner decision, NF-022). Until
//! then nothing in the window opens one, and this boundary is exercised
//! by its tests: here with a fake host, and with the real host and a
//! hostile page in `apps/preview-host/tests/real_host.rs`.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no manifest field declares a web panel until the Tier 3 page contract"
    )
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use ide_preview_channel::{FromHost, Sandbox, ToHost, panel};

use crate::preview_host::{HostEvent, HostTiming, PreviewHost, host_program};

/// Panel hosts at once: each is a WebKit process tree (about 160 MiB
/// measured for a preview in NF-021), so a few at most.
pub(crate) const MAX_PANEL_HOSTS: usize = 4;

/// What became of an extension's panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PanelEvent {
    /// The page of this generation is shown.
    Shown(u64),
    /// The page said this; for its extension only.
    Message(String),
    /// The host refused to load anything (no sandbox): why.
    Refused(String),
    /// The host ended unasked, or was ended for breaking the rules: why.
    Ended(String),
}

struct Panel {
    host: PreviewHost,
    generation: u64,
}

/// Every extension's panel host. Each ends when dropped (`PreviewHost`).
#[derive(Default)]
pub(crate) struct PanelHosts {
    hosts: BTreeMap<String, Panel>,
    supervisor: ide_process::Supervisor,
    /// The host program and its arguments before `--panel` (tests use a
    /// fake host).
    pub(crate) program: Option<(PathBuf, Vec<String>)>,
    pub(crate) timing: HostTiming,
    /// Hosts started, for tests.
    pub(crate) started: u64,
}

impl PanelHosts {
    /// Show `html` as `extension`'s panel: in its own host, started on
    /// first use. Refused for an id the host would refuse, when the host
    /// program is missing, and past [`MAX_PANEL_HOSTS`].
    pub(crate) fn open(
        &mut self,
        extension: &str,
        html: String,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<(), String> {
        if !panel::valid_extension(extension) {
            return Err(format!("`{extension}` cannot name a panel"));
        }
        if !self.hosts.contains_key(extension) {
            if self.hosts.len() >= MAX_PANEL_HOSTS {
                return Err(format!(
                    "At most {MAX_PANEL_HOSTS} extension panels can be open at once."
                ));
            }
            let (program, mut args) = self
                .program
                .clone()
                .or_else(|| host_program().map(|p| (p, Vec::new())))
                .ok_or(
                    "The panel host program (sorite-preview-host) is not installed beside Sorite.",
                )?;
            args.extend(["--panel".to_owned(), extension.to_owned()]);
            let host = PreviewHost::start(&self.supervisor, &program, &args, self.timing, wake)
                .map_err(|e| format!("the panel host did not start ({e})"))?;
            self.started += 1;
            self.hosts.insert(
                extension.to_owned(),
                Panel {
                    host,
                    generation: 0,
                },
            );
        }
        let panel = self.hosts.get_mut(extension).expect("inserted above");
        panel.generation += 1;
        let message = ToHost::Panel {
            generation: panel.generation,
            html,
        };
        message
            .encode()
            .map_err(|e| format!("the panel was not sent: {e}"))?;
        panel.host.send(ToHost::Visible { shown: true });
        panel.host.send(message);
        Ok(())
    }

    /// Hand `data` to `extension`'s page. Nothing happens without one.
    pub(crate) fn post(&self, extension: &str, data: String) -> Result<(), String> {
        let panel = self
            .hosts
            .get(extension)
            .ok_or_else(|| format!("`{extension}` has no panel open"))?;
        let message = ToHost::PanelMessage { data };
        message.encode().map_err(|e| e.to_string())?;
        panel.host.send(message);
        Ok(())
    }

    /// What happened since the last call, by extension. A host that
    /// ended or refused is forgotten; its extension may open it again.
    pub(crate) fn events(&mut self) -> Vec<(String, PanelEvent)> {
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for (extension, panel) in &self.hosts {
            for event in panel.host.events() {
                let event = match event {
                    HostEvent::Greeted(Sandbox::Enforced { .. }) => continue,
                    HostEvent::Greeted(Sandbox::Refused { reason }) => {
                        gone.push(extension.clone());
                        PanelEvent::Refused(reason)
                    }
                    HostEvent::Message(FromHost::Ready { generation }) => {
                        PanelEvent::Shown(generation)
                    }
                    HostEvent::Message(FromHost::PanelMessage { data }) => {
                        PanelEvent::Message(data)
                    }
                    // A panel host has nothing else to say: a preview's
                    // messages from it are ignored.
                    HostEvent::Message(_) => continue,
                    HostEvent::Ended(why) => {
                        gone.push(extension.clone());
                        PanelEvent::Ended(why)
                    }
                };
                out.push((extension.clone(), event));
            }
        }
        for extension in gone {
            self.close(&extension);
        }
        out
    }

    /// End `extension`'s host (its data goes with it).
    pub(crate) fn close(&mut self, extension: &str) {
        if let Some(panel) = self.hosts.remove(extension) {
            panel.host.end();
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.hosts.len()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;

    fn fake_host() -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap().parent().unwrap();
        let path = dir.join(format!(
            "ide-fake-preview-host{}",
            std::env::consts::EXE_SUFFIX
        ));
        if !path.exists() {
            let status = std::process::Command::new(env!("CARGO"))
                .args([
                    "build",
                    "-p",
                    "ide-preview-channel",
                    "--bin",
                    "ide-fake-preview-host",
                ])
                .status()
                .unwrap();
            assert!(status.success());
        }
        path
    }

    fn hosts(mode: &str, log: &Path) -> PanelHosts {
        PanelHosts {
            program: Some((
                fake_host(),
                vec![mode.to_owned(), log.display().to_string()],
            )),
            ..PanelHosts::default()
        }
    }

    fn wake() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    /// Events until `done` says enough, within ten seconds.
    fn collect(
        hosts: &mut PanelHosts,
        done: impl Fn(&[(String, PanelEvent)]) -> bool,
    ) -> Vec<(String, PanelEvent)> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut all = Vec::new();
        while !done(&all) {
            assert!(Instant::now() < deadline, "only {all:?}");
            all.extend(hosts.events());
            std::thread::sleep(Duration::from_millis(5));
        }
        all
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nf022-panels-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn one_host_per_extension_and_messages_reach_only_their_own() {
        let d = dir("one");
        let mut hosts = hosts("ok", &d.join("host.log"));
        hosts.open("acme.one", "<p>1</p>".into(), wake()).unwrap();
        hosts.open("acme.one", "<p>2</p>".into(), wake()).unwrap();
        hosts.open("acme.two", "<p>a</p>".into(), wake()).unwrap();
        assert_eq!(hosts.started, 2, "the same extension's host is reused");
        assert_eq!(hosts.len(), 2);
        hosts.post("acme.two", "hello".into()).unwrap();
        let got = collect(&mut hosts, |all| {
            all.iter().any(|(_, e)| matches!(e, PanelEvent::Message(_)))
                && all
                    .iter()
                    .any(|(x, e)| x == "acme.one" && *e == PanelEvent::Shown(2))
        });
        let messages: Vec<_> = got
            .iter()
            .filter(|(_, e)| matches!(e, PanelEvent::Message(_)))
            .collect();
        assert_eq!(
            messages,
            [&(
                "acme.two".to_owned(),
                PanelEvent::Message("echo:hello".into())
            )],
            "the answer comes back for its own extension only"
        );
        assert!(hosts.post("acme.three", "x".into()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn bad_ids_extra_hosts_and_oversized_pages_are_refused() {
        let d = dir("bounds");
        let mut hosts = hosts("ok", &d.join("host.log"));
        for bad in ["", "Acme", "a b", "--panel", "a/b"] {
            assert!(hosts.open(bad, String::new(), wake()).is_err(), "{bad:?}");
        }
        for i in 0..MAX_PANEL_HOSTS {
            hosts
                .open(&format!("acme.p{i}"), String::new(), wake())
                .unwrap();
        }
        let err = hosts.open("acme.more", String::new(), wake()).unwrap_err();
        assert!(err.contains("At most"), "{err}");
        hosts.close("acme.p0");
        hosts.open("acme.more", String::new(), wake()).unwrap();
        let huge = "x".repeat(ide_preview_channel::Limits::MAX_HTML + 1);
        assert!(hosts.open("acme.more", huge, wake()).is_err());
        assert_eq!(hosts.started, MAX_PANEL_HOSTS as u64 + 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_host_without_a_sandbox_or_that_breaks_the_rules_is_forgotten() {
        let d = dir("refuse");
        let mut hosts = hosts("refuse", &d.join("host.log"));
        hosts.open("acme.one", String::new(), wake()).unwrap();
        let got = collect(&mut hosts, |all| !all.is_empty());
        assert!(
            matches!(&got[0], (x, PanelEvent::Refused(why)) if x == "acme.one" && why.contains("bubblewrap")),
            "{got:?}"
        );
        assert_eq!(hosts.len(), 0);

        let mut hosts = self::hosts("oversize", &d.join("host.log"));
        hosts.open("acme.one", String::new(), wake()).unwrap();
        let got = collect(&mut hosts, |all| {
            all.iter().any(|(_, e)| matches!(e, PanelEvent::Ended(_)))
        });
        assert!(
            got.iter().any(
                |(_, e)| matches!(e, PanelEvent::Ended(why) if why.contains("broke the channel"))
            ),
            "{got:?}"
        );
        assert_eq!(hosts.len(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
