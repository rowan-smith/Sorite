//! Installer tests: a local HTTP fixture (plain HTTP on loopback standing
//! in for `https://fixture.test`), archive fixtures, crash injection,
//! concurrency and offline runs.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::catalogue::{Archive, Catalogue};
use super::fetch::{FetchError, HttpFetcher};
use super::store::{Key, Layout, Manifest};
use super::unpack::{UnpackError, UnpackLimits, unpack};
use super::*;
use crate::model::{Arch, Os};

const HOST: &str = "fixture.test";

#[derive(Clone)]
enum Route {
    Serve(Vec<u8>),
    /// Serve, but close the first response after this many bytes.
    TruncateOnce(Vec<u8>, usize),
    /// Send this many bytes, then nothing for a long time.
    Stall(Vec<u8>, usize),
    Redirect(String),
}

#[derive(Default)]
struct Server {
    routes: Mutex<HashMap<String, Route>>,
    requests: Mutex<Vec<(String, u64)>>,
    truncated: Mutex<Vec<String>>,
}

struct Fixture {
    server: Arc<Server>,
    port: u16,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = Arc::new(Server::default());
        let s = Arc::clone(&server);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let s = Arc::clone(&s);
                std::thread::spawn(move || serve(&s, stream));
            }
        });
        Self { server, port }
    }

    fn route(&self, path: &str, route: Route) {
        self.server
            .routes
            .lock()
            .unwrap()
            .insert(path.into(), route);
    }

    fn fetcher(&self) -> HttpFetcher {
        HttpFetcher::new().with_loopback_origin(HOST, self.port)
    }

    fn requests(&self, path: &str) -> Vec<u64> {
        let r = self.server.requests.lock().unwrap();
        r.iter()
            .filter(|(p, _)| p == path)
            .map(|(_, from)| *from)
            .collect()
    }
}

fn serve(server: &Server, mut stream: TcpStream) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut from = 0u64;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("range: bytes=") {
            from = v.trim().trim_end_matches('-').parse().unwrap_or(0);
        }
    }
    server.requests.lock().unwrap().push((path.clone(), from));
    let route = server.routes.lock().unwrap().get(&path).cloned();
    let body_response = |stream: &mut TcpStream, body: &[u8], limit: Option<usize>, stall: bool| {
        let from = (from as usize).min(body.len());
        let rest = &body[from..];
        let head = if from > 0 {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n",
                rest.len(),
                body.len() - 1,
                body.len()
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                rest.len()
            )
        };
        let _ = stream.write_all(head.as_bytes());
        let n = limit.unwrap_or(rest.len()).min(rest.len());
        let _ = stream.write_all(&rest[..n]);
        let _ = stream.flush();
        if stall {
            std::thread::sleep(Duration::from_secs(30));
        }
    };
    match route {
        Some(Route::Serve(body)) => body_response(&mut stream, &body, None, false),
        Some(Route::TruncateOnce(body, n)) => {
            let first = {
                let mut t = server.truncated.lock().unwrap();
                let first = !t.contains(&path);
                t.push(path.clone());
                first
            };
            body_response(&mut stream, &body, first.then_some(n), false);
        }
        Some(Route::Stall(body, n)) => body_response(&mut stream, &body, Some(n), true),
        Some(Route::Redirect(to)) => {
            let _ = stream.write_all(
                format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            );
        }
        None => {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct TarEntry<'a> {
    name: &'a [u8],
    kind: tar::EntryType,
    mode: u32,
    data: &'a [u8],
    link: Option<&'a str>,
}

fn file<'a>(name: &'a str, data: &'a [u8]) -> TarEntry<'a> {
    TarEntry {
        name: name.as_bytes(),
        kind: tar::EntryType::Regular,
        mode: 0o755,
        data,
        link: None,
    }
}

/// A tar.gz with raw names (so hostile names can be written).
fn targz(entries: &[TarEntry<'_>]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let gz = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
        let mut b = tar::Builder::new(gz);
        for e in entries {
            let mut h = tar::Header::new_gnu();
            {
                let g = h.as_gnu_mut().unwrap();
                g.name = [0; 100];
                g.name[..e.name.len()].copy_from_slice(e.name);
            }
            h.set_entry_type(e.kind);
            h.set_mode(e.mode);
            h.set_size(e.data.len() as u64);
            if let Some(l) = e.link {
                let g = h.as_gnu_mut().unwrap();
                g.linkname = [0; 100];
                g.linkname[..l.len()].copy_from_slice(l.as_bytes());
            }
            h.set_cksum();
            b.append(&h, e.data).unwrap();
        }
        b.into_inner().unwrap().finish().unwrap();
    }
    out
}

fn tool_archive() -> Vec<u8> {
    let mut entries = vec![
        file("demo-1.2.3/bin/demo", b"#!/bin/sh\necho demo 1.2.3\n"),
        file("demo-1.2.3/lib/data.txt", b"payload"),
    ];
    // Symbolic links are refused on Windows (tested in the hostile archive
    // test), so the healthy fixture has one only where links are unpacked.
    if cfg!(unix) {
        entries.push(TarEntry {
            name: b"demo-1.2.3/bin/demo-link",
            kind: tar::EntryType::Symlink,
            mode: 0o777,
            data: b"",
            link: Some("demo"),
        });
    }
    targz(&entries)
}

fn catalogue_for(entries: &[(&str, &[u8], bool)]) -> Catalogue {
    let plat = Platform::current().unwrap();
    let arch = match plat.arch {
        Arch::X86_64 => "x86-64",
        Arch::Aarch64 => "aarch64",
        Arch::X86 => "x86",
        Arch::Arm => "arm",
    };
    let mut text = String::from(
        "format = 1\nreviewed = \"2026-12-09\"\n[[source]]\nid = \"fixture\"\nname = \"Fixture\"\nhost = \"fixture.test\"\n\
         [[tool]]\ntool = \"demo\"\necosystem = \"demo\"\nclass = \"download\"\nlicence = \"MIT\"\nlicence_review = \"test\"\nsource = \"fixture\"\n",
    );
    for (version, bytes, cross) in entries {
        text.push_str(&format!(
            "[[tool.release]]\nversion = \"{version}\"\n[[tool.release.artifact]]\nos = \"{}\"\narch = \"{arch}\"\n{}url = \"https://fixture.test/demo-{version}.tar.gz\"\n\
             sha256 = \"{}\"\nsize = {}\narchive = \"tar-gz\"\nstrip = 1\nchecksums = \"https://fixture.test/SHASUMS256.txt\"\ncross_check = {cross}\n",
            plat.os.label(),
            plat.libc.as_deref().map(|l| format!("libc = \"{l}\"\n")).unwrap_or_default(),
            sha(bytes),
            bytes.len()
        ));
    }
    Catalogue::parse(&text).unwrap()
}

/// Incompressible test data.
fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn layout(dir: &Path) -> Layout {
    Layout::new(dir.join("data/toolchains"), dir.join("cache/toolchains"))
}

fn sources() -> Vec<String> {
    vec!["fixture".into()]
}

fn plan_demo(cat: &Catalogue, layout: &Layout, version: &str) -> Plan {
    plan(
        cat,
        layout,
        "demo",
        Some(version),
        &Platform::current().unwrap(),
        &sources(),
    )
    .unwrap()
}

fn no_progress(_: Stage, _: Option<fetch::Progress>) {}
fn never(_: Stage) -> bool {
    false
}

fn control(cancel: &AtomicBool) -> Control<'_> {
    Control {
        cancel,
        progress: &no_progress,
        stall: Duration::from_secs(10),
        limits: UnpackLimits::default(),
        crash: &never,
    }
}

/// Every file below `dir`, relative.
fn tree(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in list.flatten() {
            let p = e.path();
            out.push(
                p.strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if e.file_type().unwrap().is_dir() {
                stack.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn installs_verifies_and_records_provenance() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    fx.route(
        "/SHASUMS256.txt",
        Route::Serve(format!("{}  demo-1.2.3.tar.gz\n", sha(&bytes)).into_bytes()),
    );
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, true)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    assert!(
        plan.verification.contains("checked against"),
        "{}",
        plan.verification
    );
    let cancel = AtomicBool::new(false);
    let out = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    let Outcome::Installed(m) = out else {
        panic!("{out:?}")
    };
    assert_eq!(m.sha256, sha(&bytes));
    assert_eq!(m.source, "fixture");
    assert_eq!(m.licence, "MIT");
    assert!(m.installed_at > 0);
    let target = layout.install_dir(&plan.key);
    assert!(target.join("bin/demo").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(target.join("bin/demo"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o7777, 0o755);
        assert_eq!(
            std::fs::read_link(target.join("bin/demo-link")).unwrap(),
            Path::new("demo")
        );
    }
    assert_eq!(Manifest::read(&target).unwrap(), m);
    assert_eq!(verify(&target).unwrap(), Vec::<String>::new());
    assert_eq!(installed(&layout).len(), 1);
    // Nothing outside the data and cache folders; no leftovers.
    let all = tree(dir.path());
    assert!(
        all.iter().all(|p| p == "data"
            || p == "cache"
            || p.starts_with("data/toolchains")
            || p.starts_with("cache/toolchains")),
        "{all:?}"
    );
    assert!(tree(&layout.root.join(".staging")).is_empty());
    assert!(tree(&layout.root.join(".journal")).is_empty());
    // Installing again finds it.
    let again = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    assert!(matches!(again, Outcome::AlreadyInstalled(_)));
}

#[test]
fn checksum_mismatch_deletes_the_download() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    let mut evil = bytes.clone();
    let last = evil.len() - 1;
    evil[last] ^= 0xff;
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(evil));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    let err = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert!(
        matches!(err, InstallError::Fetch(FetchError::Mismatch { .. })),
        "{err:?}"
    );
    assert!(tree(&layout.cache).is_empty(), "{:?}", tree(&layout.cache));
    assert!(installed(&layout).is_empty());
}

#[test]
fn vendor_checksum_list_must_agree() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    fx.route(
        "/SHASUMS256.txt",
        Route::Serve(format!("{}  demo-1.2.3.tar.gz\n", "0".repeat(64)).into_bytes()),
    );
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, true)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    let err = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert!(
        matches!(err, InstallError::Fetch(FetchError::ChecksumList(_))),
        "{err:?}"
    );
    assert!(tree(&layout.cache).is_empty());
    assert!(installed(&layout).is_empty());
}

#[test]
fn a_truncated_transfer_resumes() {
    let fx = Fixture::start();
    let bytes = targz(&[file("d/bin/demo", &noise(300_000, 7))]);
    fx.route(
        "/demo-2.0.0.tar.gz",
        Route::TruncateOnce(bytes.clone(), 100),
    );
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("2.0.0", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "2.0.0");
    let cancel = AtomicBool::new(false);
    let err = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert!(
        matches!(err, InstallError::Fetch(FetchError::Network(_))),
        "{err:?}"
    );
    assert!(installed(&layout).is_empty());
    assert_eq!(
        std::fs::metadata(layout.partial(&plan.sha256))
            .unwrap()
            .len(),
        100
    );
    install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    assert_eq!(fx.requests("/demo-2.0.0.tar.gz"), vec![0, 100]);
}

#[test]
fn redirects_stay_on_the_source_host() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route(
        "/demo-1.2.3.tar.gz",
        Route::Redirect("/mirror/demo.tar.gz".into()),
    );
    fx.route("/mirror/demo.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();

    fx.route(
        "/demo-1.2.3.tar.gz",
        Route::Redirect("https://elsewhere.test/demo.tar.gz".into()),
    );
    let dir2 = tempfile::tempdir().unwrap();
    let layout2 = super::tests::layout(dir2.path());
    let plan2 = plan_demo(&cat, &layout2, "1.2.3");
    let err = install(&plan2, &layout2, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert!(
        matches!(&err, InstallError::Fetch(FetchError::Refused(why)) if why.contains("elsewhere.test")),
        "{err:?}"
    );
    // Plain http on the same host is refused too.
    fx.route(
        "/demo-1.2.3.tar.gz",
        Route::Redirect("http://fixture.test/x".into()),
    );
    let err = install(&plan2, &layout2, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert!(
        matches!(err, InstallError::Fetch(FetchError::Refused(_))),
        "{err:?}"
    );
}

#[test]
fn a_stall_stops_and_cancel_is_prompt() {
    let fx = Fixture::start();
    let bytes = targz(&[file("d/bin/demo", &noise(200_000, 1))]);
    fx.route("/demo-3.0.0.tar.gz", Route::Stall(bytes.clone(), 50));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("3.0.0", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "3.0.0");
    let cancel = AtomicBool::new(false);
    let mut c = control(&cancel);
    c.stall = Duration::from_millis(400);
    let started = Instant::now();
    let err = install(&plan, &layout, &fx.fetcher(), &c, false).unwrap_err();
    assert_eq!(err, InstallError::Fetch(FetchError::Stalled));
    assert!(started.elapsed() < Duration::from_secs(5));

    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let err = install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap_err();
    assert_eq!(err, InstallError::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert!(installed(&layout).is_empty());
}

#[test]
fn offline_reports_clearly_and_installed_tools_keep_working() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false), ("1.2.4", &bytes, false)]);
    let cancel = AtomicBool::new(false);
    install(
        &plan_demo(&cat, &layout, "1.2.3"),
        &layout,
        &fx.fetcher(),
        &control(&cancel),
        false,
    )
    .unwrap();
    // Nothing listens on this port now.
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let offline = HttpFetcher::new().with_loopback_origin(HOST, closed);
    let mut other = plan_demo(&cat, &layout, "1.2.4");
    other.sha256 = "1".repeat(64);
    let err = install(&other, &layout, &offline, &control(&cancel), false).unwrap_err();
    assert!(
        matches!(err, InstallError::Fetch(FetchError::Offline(_))),
        "{err:?}"
    );
    assert_eq!(installed(&layout).len(), 1);
    assert_eq!(
        verify(&installed(&layout)[0].0).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn crashes_at_every_stage_recover_without_a_healthy_half_install() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    for stage in [
        Stage::Downloading,
        Stage::Verifying,
        Stage::Unpacking,
        Stage::Placing,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let layout = layout(dir.path());
        let plan = plan_demo(&cat, &layout, "1.2.3");
        let cancel = AtomicBool::new(false);
        let crash = move |s: Stage| s == stage;
        let c = Control {
            crash: &crash,
            ..control(&cancel)
        };
        let err = install(&plan, &layout, &fx.fetcher(), &c, false).unwrap_err();
        assert_eq!(err, InstallError::Crashed(stage));
        assert!(installed(&layout).is_empty(), "{stage:?}");
        assert!(Manifest::read(&layout.install_dir(&plan.key)).is_none());
        let report = recover(&layout);
        assert_eq!(report.busy, 0);
        assert!(tree(&layout.root.join(".staging")).is_empty(), "{stage:?}");
        assert!(tree(&layout.root.join(".journal")).is_empty(), "{stage:?}");
        install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
        assert_eq!(installed(&layout).len(), 1);
    }
}

#[test]
fn an_interrupted_repair_rolls_back_to_the_old_installation() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    let target = layout.install_dir(&plan.key);
    std::fs::write(target.join("lib/data.txt"), b"damaged!").unwrap();
    assert_eq!(verify(&target).unwrap(), vec!["lib/data.txt".to_owned()]);
    // Crash after the old installation was moved aside.
    let calls = AtomicUsize::new(0);
    let crash = |s: Stage| s == Stage::Placing && calls.fetch_add(1, Ordering::SeqCst) == 1;
    let c = Control {
        crash: &crash,
        ..control(&cancel)
    };
    let _ = install(&plan, &layout, &fx.fetcher(), &c, true).unwrap_err();
    assert!(!target.exists());
    recover(&layout);
    assert!(Manifest::read(&target).is_some(), "rolled back");
    let out = install(&plan, &layout, &fx.fetcher(), &control(&cancel), true).unwrap();
    let Outcome::Repaired { damaged, .. } = out else {
        panic!()
    };
    assert_eq!(damaged, vec!["lib/data.txt".to_owned()]);
    assert_eq!(verify(&target).unwrap(), Vec::<String>::new());
    assert!(tree(&layout.root.join(".trash")).is_empty());
}

#[test]
fn removal_is_refused_while_in_use_and_survives_a_crash() {
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    let users = vec!["language server demo-ls".to_owned()];
    let err = remove(&layout, &plan.key, &users, &control(&cancel)).unwrap_err();
    assert_eq!(err, InstallError::InUse(users));
    assert_eq!(installed(&layout).len(), 1);
    let calls = AtomicUsize::new(0);
    let crash = |s: Stage| s == Stage::Removing && calls.fetch_add(1, Ordering::SeqCst) == 1;
    let c = Control {
        crash: &crash,
        ..control(&cancel)
    };
    assert_eq!(
        remove(&layout, &plan.key, &[], &c),
        Ok(()).and(Err(InstallError::Crashed(Stage::Removing)))
    );
    assert!(installed(&layout).is_empty());
    recover(&layout);
    assert!(tree(&layout.root.join(".trash")).is_empty());
    assert_eq!(
        remove(&layout, &plan.key, &[], &control(&cancel)),
        Err(InstallError::NotInstalled)
    );
}

#[test]
fn two_windows_installing_the_same_tool_install_it_once() {
    let fx = Fixture::start();
    let bytes = targz(&[file("d/bin/demo", &noise(2_000_000, 3))]);
    fx.route("/demo-4.0.0.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("4.0.0", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "4.0.0");
    let results: Vec<Outcome> = std::thread::scope(|s| {
        let a = s.spawn(|| {
            let cancel = AtomicBool::new(false);
            install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap()
        });
        let b = s.spawn(|| {
            let cancel = AtomicBool::new(false);
            install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap()
        });
        vec![a.join().unwrap(), b.join().unwrap()]
    });
    let fresh = results
        .iter()
        .filter(|o| matches!(o, Outcome::Installed(_)))
        .count();
    assert_eq!(fresh, 1, "{results:?}");
    assert_eq!(fx.requests("/demo-4.0.0.tar.gz").len(), 1);
}

#[test]
fn at_most_two_transfers_run_at_once() {
    let fx = Fixture::start();
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let mut archives = Vec::new();
    for i in 0..4u8 {
        let bytes = targz(&[file("d/bin/demo", &noise(100_000, u64::from(i)))]);
        fx.route(
            &format!("/demo-5.0.{i}.tar.gz"),
            Route::Stall(bytes.clone(), 10),
        );
        archives.push((format!("5.0.{i}"), bytes));
    }
    let entries: Vec<(&str, &[u8], bool)> = archives
        .iter()
        .map(|(v, b)| (v.as_str(), b.as_slice(), false))
        .collect();
    let cat = catalogue_for(&entries);
    let peak = AtomicUsize::new(0);
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                peak.fetch_max(fetch::transfers_running(), Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let handles: Vec<_> = archives
            .iter()
            .map(|(v, _)| {
                let plan = plan_demo(&cat, &layout, v);
                let layout = &layout;
                let fx = &fx;
                s.spawn(move || {
                    let cancel = AtomicBool::new(false);
                    let mut c = control(&cancel);
                    c.stall = Duration::from_millis(500);
                    install(&plan, layout, &fx.fetcher(), &c, false)
                })
            })
            .collect();
        for h in handles {
            assert_eq!(
                h.join().unwrap().unwrap_err(),
                InstallError::Fetch(FetchError::Stalled)
            );
        }
        done.store(true, Ordering::SeqCst);
    });
    let p = peak.load(Ordering::SeqCst);
    assert!((1..=fetch::MAX_TRANSFERS).contains(&p), "peak {p}");
}

fn unpack_bytes(
    archive: &[u8],
    kind: Archive,
    limits: UnpackLimits,
) -> (tempfile::TempDir, Result<unpack::Unpacked, UnpackError>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(if kind == Archive::Zip {
        "a.zip"
    } else {
        "a.tar.gz"
    });
    std::fs::write(&path, archive).unwrap();
    let dest = dir.path().join("out");
    let r = unpack(&path, kind, 0, &dest, limits, &AtomicBool::new(false));
    (dir, r)
}

fn refused(r: &Result<unpack::Unpacked, UnpackError>) -> bool {
    matches!(r, Err(UnpackError::Refused(_)))
}

#[test]
fn hostile_archives_are_refused() {
    let l = UnpackLimits::default();
    for name in [
        "../evil",
        "a/../../evil",
        "/etc/evil",
        "C:evil",
        "a\\..\\evil",
    ] {
        let (_d, r) = unpack_bytes(&targz(&[file(name, b"x")]), Archive::TarGz, l);
        assert!(refused(&r), "{name}: {r:?}");
    }
    // Links out of the folder, absolute links and links climbing above it.
    for target in ["/etc/passwd", "../../outside", "a/../../x"] {
        let a = targz(&[TarEntry {
            name: b"link",
            kind: tar::EntryType::Symlink,
            mode: 0o777,
            data: b"",
            link: Some(target),
        }]);
        let (_d, r) = unpack_bytes(&a, Archive::TarGz, l);
        assert!(refused(&r), "{target}: {r:?}");
    }
    // Chains that each look inside on their own: a link below a link, and
    // a link resolving through another link.
    let link = |name: &'static [u8], target: &'static str| TarEntry {
        name,
        kind: tar::EntryType::Symlink,
        mode: 0o777,
        data: b"",
        link: Some(target),
    };
    for entries in [
        vec![link(b"a", "."), link(b"a/l", "..")],
        vec![link(b"x/l1", ".."), link(b"x/l2", "l1/../..")],
        vec![link(b"x/l2", "l1/../.."), link(b"x/l1", "..")],
    ] {
        let (d, r) = unpack_bytes(&targz(&entries), Archive::TarGz, l);
        assert!(refused(&r), "{r:?}");
        drop(d);
    }
    // A link to a sibling link's folder that stays lexical is still fine.
    #[cfg(unix)]
    {
        let a = targz(&[file("bin/tool", b"x"), link(b"current", "bin")]);
        let (_d, r) = unpack_bytes(&a, Archive::TarGz, l);
        assert!(r.is_ok(), "{r:?}");
    }
    // On Windows no symbolic link is unpacked, even a harmless one.
    #[cfg(not(unix))]
    {
        let a = targz(&[TarEntry {
            name: b"link",
            kind: tar::EntryType::Symlink,
            mode: 0o777,
            data: b"",
            link: Some("x"),
        }]);
        assert!(refused(&unpack_bytes(&a, Archive::TarGz, l).1));
    }
    // Writing through a link: the link is made last and checked.
    let a = targz(&[
        TarEntry {
            name: b"dir",
            kind: tar::EntryType::Symlink,
            mode: 0o777,
            data: b"",
            link: Some("sub"),
        },
        file("sub/x", b"1"),
        file("dir/y", b"2"),
    ]);
    let (_d, r) = unpack_bytes(&a, Archive::TarGz, l);
    assert!(refused(&r), "{r:?}");
    // Hard links and devices.
    let a = targz(&[TarEntry {
        name: b"h",
        kind: tar::EntryType::Link,
        mode: 0o644,
        data: b"",
        link: Some("x"),
    }]);
    assert!(refused(&unpack_bytes(&a, Archive::TarGz, l).1));
    let a = targz(&[TarEntry {
        name: b"c",
        kind: tar::EntryType::Char,
        mode: 0o644,
        data: b"",
        link: None,
    }]);
    assert!(refused(&unpack_bytes(&a, Archive::TarGz, l).1));
    // A bomb: highly compressible data beyond the expansion ratio.
    let zeros = vec![0u8; 20_000_000];
    let (_d, r) = unpack_bytes(&targz(&[file("big", &zeros)]), Archive::TarGz, l);
    assert!(refused(&r), "{r:?}");
    // An oversized entry and too many entries.
    let small = UnpackLimits {
        max_entry_bytes: 1000,
        ..l
    };
    assert!(refused(
        &unpack_bytes(&targz(&[file("f", &[1u8; 2000])]), Archive::TarGz, small).1
    ));
    let few = UnpackLimits {
        max_entries: 2,
        ..l
    };
    let a = targz(&[file("a", b"1"), file("b", b"2"), file("c", b"3")]);
    assert!(refused(&unpack_bytes(&a, Archive::TarGz, few).1));
    // The same path twice.
    let a = targz(&[file("a", b"1"), file("a", b"2")]);
    assert!(refused(&unpack_bytes(&a, Archive::TarGz, l).1));
}

#[cfg(unix)]
#[test]
fn set_id_bits_are_never_created() {
    use std::os::unix::fs::PermissionsExt;
    let a = targz(&[TarEntry {
        name: b"s",
        kind: tar::EntryType::Regular,
        mode: 0o6777,
        data: b"x",
        link: None,
    }]);
    let (d, r) = unpack_bytes(&a, Archive::TarGz, UnpackLimits::default());
    r.unwrap();
    let mode = std::fs::metadata(d.path().join("out/s"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o755);
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        for (name, data) in entries {
            z.start_file(
                *name,
                zip::write::SimpleFileOptions::default().unix_permissions(0o755),
            )
            .unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    out.into_inner()
}

#[test]
fn zip_archives_unpack_and_hostile_ones_are_refused() {
    let l = UnpackLimits::default();
    let (d, r) = unpack_bytes(
        &zip_of(&[("t/node.exe", b"MZ"), ("t/lib/a.txt", b"a")]),
        Archive::Zip,
        l,
    );
    let u = r.unwrap();
    assert_eq!(u.files.len(), 2);
    assert!(d.path().join("out/t/node.exe").is_file());
    for name in ["../evil", "/abs", "a/../../evil"] {
        let (_d, r) = unpack_bytes(&zip_of(&[(name, b"x")]), Archive::Zip, l);
        assert!(
            refused(&r) || matches!(r, Err(UnpackError::Damaged(_))),
            "{name}: {r:?}"
        );
    }
    let (_d, r) = unpack_bytes(&zip_of(&[("big", &vec![0u8; 20_000_000])]), Archive::Zip, l);
    assert!(refused(&r), "{r:?}");
}

#[test]
fn plans_follow_the_catalogue_and_settings() {
    let bytes = tool_archive();
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let here = Platform::current().unwrap();
    let err = plan(&cat, &layout, "demo", None, &here, &[]).unwrap_err();
    assert_eq!(err, PlanError::SourceDisabled("fixture".into()));
    let p = plan(&cat, &layout, "demo", None, &here, &sources()).unwrap();
    assert_eq!(p.key.version, "1.2.3");
    assert_eq!(p.destination, layout.install_dir(&p.key));
    assert!(p.destination.starts_with(&layout.root));
    assert!(matches!(
        plan(&cat, &layout, "demo", Some("9"), &here, &sources()),
        Err(PlanError::NoRelease(_))
    ));
    let other = Platform {
        os: Os::Windows,
        arch: Arch::Arm,
        libc: None,
    };
    assert!(matches!(
        plan(&cat, &layout, "demo", None, &other, &sources()),
        Err(PlanError::NoArtifact { .. })
    ));
}

#[test]
fn the_bundled_catalogue_is_reviewed_and_pinned() {
    let cat = Catalogue::bundled();
    assert!(!cat.reviewed.is_empty());
    assert!(
        cat.sources.iter().all(|s| !s.enabled_by_default),
        "owner decision pending"
    );
    for t in &cat.tools {
        assert!(!t.licence_review.is_empty(), "{}", t.tool);
    }
    let node = cat.tool("node").unwrap();
    assert_eq!(node.class, catalogue::Class::Download);
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    for (os, arch) in [
        (Os::Linux, Arch::X86_64),
        (Os::Linux, Arch::Aarch64),
        (Os::Macos, Arch::Aarch64),
        (Os::Macos, Arch::X86_64),
        (Os::Windows, Arch::X86_64),
    ] {
        let libc = (os == Os::Linux).then(|| "gnu".to_owned());
        let platform = Platform { os, arch, libc };
        for tool in ["node", "dotnet-sdk"] {
            let p = plan(
                &cat,
                &layout,
                tool,
                None,
                &platform,
                &["nodejs".into(), "dotnet".into()],
            )
            .unwrap();
            assert!(p.url.starts_with(&format!("https://{}/", p.source.host)));
        }
    }
    let guided = plan(
        &cat,
        &layout,
        "python",
        None,
        &Platform::current().unwrap(),
        &[],
    )
    .unwrap_err();
    assert!(matches!(
        guided,
        PlanError::NotDownloadable {
            class: catalogue::Class::Guided,
            guide: Some(_)
        }
    ));
}

#[test]
fn catalogues_with_foreign_hosts_or_bad_hashes_are_rejected() {
    let base = "format = 1\nreviewed = \"x\"\n[[source]]\nid = \"s\"\nname = \"S\"\nhost = \"good.test\"\n[[tool]]\ntool = \"t\"\necosystem = \"e\"\nclass = \"download\"\nlicence = \"MIT\"\nlicence_review = \"r\"\nsource = \"s\"\n[[tool.release]]\nversion = \"1\"\n[[tool.release.artifact]]\nos = \"linux\"\narch = \"x86-64\"\nsize = 10\narchive = \"tar-gz\"\nchecksums = \"https://good.test/sums\"\n";
    let ok_hash = "a".repeat(64);
    for (url, hash) in [
        ("https://evil.test/t.tgz", ok_hash.as_str()),
        ("http://good.test/t.tgz", ok_hash.as_str()),
        ("https://user@good.test/t.tgz", ok_hash.as_str()),
        ("https://good.test/t.tgz", "abc"),
    ] {
        let text = format!("{base}url = \"{url}\"\nsha256 = \"{hash}\"\n");
        assert!(Catalogue::parse(&text).is_err(), "{url} {hash}");
    }
    let text = format!("{base}url = \"https://good.test/t.tgz\"\nsha256 = \"{ok_hash}\"\n");
    Catalogue::parse(&text).unwrap();
}

#[test]
fn keys_never_name_paths_outside() {
    let k = |tool: &str, version: &str| Key {
        tool: tool.into(),
        version: version.into(),
        arch: Arch::X86_64,
        libc: None,
    };
    assert!(k("node", "26.15.0").is_safe());
    assert!(!k("..", "1").is_safe());
    assert!(!k("node", "../x").is_safe());
    assert!(!k("node", "a/b").is_safe());
}

#[cfg(unix)]
#[test]
fn discovery_finds_completed_managed_installs_only() {
    use crate::{Health, Host, Options, Origin, Probes, discover};
    let fx = Fixture::start();
    let bytes = tool_archive();
    fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
    let dir = tempfile::tempdir().unwrap();
    let layout = layout(dir.path());
    let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
    let plan = plan_demo(&cat, &layout, "1.2.3");
    let cancel = AtomicBool::new(false);
    install(&plan, &layout, &fx.fetcher(), &control(&cancel), false).unwrap();
    // A folder that looks like an installation but was never completed
    // (no manifest): never reported.
    let fake = layout.root.join("demo/9.9.9-x86_64");
    std::fs::create_dir_all(fake.join("bin")).unwrap();
    std::fs::copy(
        layout.install_dir(&plan.key).join("bin/demo"),
        fake.join("bin/demo"),
    )
    .unwrap();
    let probes = Probes::parse(
        "format = 1\necosystem = \"demo\"\n[[tool]]\nid = \"demo\"\nkind = \"runtime\"\nexecutables = [\"demo\"]\npath = false\n\
         [[tool.location]]\norigin = \"managed\"\nroots = [\"$SORITE_TOOLCHAINS/demo/*\"]\n",
    )
    .unwrap();
    let mut vars = std::collections::BTreeMap::new();
    vars.insert("PATH".to_owned(), String::new());
    let mut host = Host::new(
        Os::Linux,
        crate::Arch::current(),
        Some(dir.path().to_path_buf()),
        vars,
    );
    host.system_root = Some(dir.path().join("system"));
    set_probe_vars(&mut host, &layout);
    let snap = discover(&[&probes], &host, &Options::default());
    assert_eq!(snap.installations.len(), 1, "{:?}", snap.installations);
    let i = &snap.installations[0];
    assert_eq!(i.origin, Origin::Managed);
    assert_eq!(i.version.as_deref(), Some("1.2.3"));
    assert_eq!(i.health, Health::Ok);
    // One that is still in an earlier folder is found there.
    let moved_on = Layout::new(dir.path().join("elsewhere"), dir.path().join("cache"))
        .with_former(layout.root.clone(), layout.cache.clone());
    set_probe_vars(&mut host, &moved_on);
    let snap = discover(&[&probes], &host, &Options::default());
    assert_eq!(snap.installations.len(), 1, "{:?}", snap.installations);
    assert_eq!(snap.installations[0].origin, Origin::Managed);
}

// ---- installations of an earlier folder -------------------------------

/// `demo` 1.2.3 as an earlier Sorite installed it, and the layout that
/// finds it there.
struct Earlier {
    fx: Fixture,
    /// Holds the folders; read where a program is run from them.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    dir: tempfile::TempDir,
    old: Layout,
    new: Layout,
    plan: Plan,
    bytes: Vec<u8>,
}

impl Earlier {
    fn installed() -> Self {
        let fx = Fixture::start();
        let bytes = tool_archive();
        fx.route("/demo-1.2.3.tar.gz", Route::Serve(bytes.clone()));
        let dir = tempfile::tempdir().unwrap();
        let old = Layout::new(
            dir.path().join("config/toolchains"),
            dir.path().join("config/cache/toolchains"),
        );
        let new = layout(dir.path()).with_former(old.root.clone(), old.cache.clone());
        let cat = catalogue_for(&[("1.2.3", &bytes, false)]);
        let cancel = AtomicBool::new(false);
        let was = plan_demo(&cat, &old, "1.2.3");
        install(&was, &old, &fx.fetcher(), &control(&cancel), false).unwrap();
        let plan = plan_demo(&cat, &new, "1.2.3");
        Self {
            fx,
            dir,
            old,
            new,
            plan,
            bytes,
        }
    }

    fn requests(&self) -> usize {
        self.fx.requests("/demo-1.2.3.tar.gz").len()
    }
}

#[test]
fn installed_tools_move_to_the_new_folder_whole_and_without_a_download() {
    let e = Earlier::installed();
    let was = e.old.install_dir(&e.plan.key);
    let before = tree(&was);
    let done = relocate::relocate(&e.new);
    let now = e.new.install_dir(&e.plan.key);
    assert_eq!(done.moved, [(was.clone(), now.clone())], "{done:?}");
    assert!(done.kept.is_empty() && !was.exists());
    assert_eq!(tree(&now), before);
    assert_eq!(verify(&now).unwrap(), Vec::<String>::new());
    assert_eq!(installed(&e.new).len(), 1);
    // A choice of the old path means the same tool.
    let chosen = was.join("bin/demo");
    assert_eq!(
        relocate::moved_to(&e.new, &chosen),
        Some(now.join("bin/demo"))
    );
    assert_eq!(relocate::moved_to(&e.new, &was.join("bin/other")), None);
    assert_eq!(relocate::moved_to(&e.new, Path::new("/usr/bin/demo")), None);
    // Nothing is left to do, and nothing was fetched.
    assert_eq!(relocate::relocate(&e.new), relocate::Relocation::default());
    let cancel = AtomicBool::new(false);
    let again = install(&e.plan, &e.new, &e.fx.fetcher(), &control(&cancel), false);
    assert!(matches!(again, Ok(Outcome::AlreadyInstalled(_))));
    assert_eq!(e.requests(), 1);
}

#[test]
fn a_repair_uses_the_download_kept_in_the_earlier_folder() {
    let e = Earlier::installed();
    relocate::relocate(&e.new);
    let now = e.new.install_dir(&e.plan.key);
    std::fs::write(now.join("lib/data.txt"), b"broken!").unwrap();
    e.fx.route(
        "/demo-1.2.3.tar.gz",
        Route::Redirect("https://gone.test/".into()),
    );
    let cancel = AtomicBool::new(false);
    let done = install(&e.plan, &e.new, &e.fx.fetcher(), &control(&cancel), true).unwrap();
    assert!(matches!(done, Outcome::Repaired { ref damaged, .. } if damaged.len() == 1));
    assert_eq!(std::fs::read(now.join("lib/data.txt")).unwrap(), b"payload");
    assert_eq!(e.requests(), 1, "no second download");
}

#[test]
fn what_cannot_move_stays_and_keeps_working() {
    // Being changed by another window.
    let e = Earlier::installed();
    let was = e.old.install_dir(&e.plan.key);
    let stem = e.plan.key.file_stem();
    let Ok(LockAttempt::Held(other)) = store::try_lock(&e.old, &stem) else {
        panic!("the lock is free");
    };
    let kept = relocate::relocate(&e.new).kept;
    assert!(kept[0].1.contains("another window"), "{kept:?}");
    let cancel = AtomicBool::new(false);
    let busy = remove(&e.new, &e.plan.key, &[], &control(&cancel));
    assert!(matches!(busy, Err(InstallError::Busy)), "{busy:?}");
    drop(other);
    // Installed in both: neither is touched, and the new one is used.
    let (now, m) = (
        e.new.install_dir(&e.plan.key),
        Manifest::read(&was).unwrap(),
    );
    std::fs::create_dir_all(&now).unwrap();
    m.write(&now).unwrap();
    let kept = relocate::relocate(&e.new).kept;
    assert!(kept[0].1.contains("new folder too"), "{kept:?}");
    assert_eq!(installed(&e.new).len(), 2);
    std::fs::remove_dir_all(&now).unwrap();
    // Not what the folder name says.
    let odd = e.old.root.join("demo/9.9.9-odd");
    std::fs::create_dir_all(&odd).unwrap();
    m.write(&odd).unwrap();
    let done = relocate::relocate(&e.new);
    assert_eq!((done.moved.len(), done.kept.len()), (1, 1), "{done:?}");
    assert!(done.kept[0].0 == odd && odd.exists());
}

/// The person keeps the folder elsewhere through a link: nothing is moved
/// out of it, and its tools can still be repaired and removed.
#[cfg(unix)]
#[test]
fn a_linked_folder_is_left_to_its_owner() {
    let e = Earlier::installed();
    let elsewhere = e.dir.path().join("big-disk");
    std::fs::rename(&e.old.root, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &e.old.root).unwrap();
    let done = relocate::relocate(&e.new);
    assert!(
        done.moved.is_empty() && done.kept[0].1.contains("link"),
        "{done:?}"
    );
    let was = e.old.install_dir(&e.plan.key);
    std::fs::write(was.join("lib/data.txt"), b"broken!").unwrap();
    let cancel = AtomicBool::new(false);
    let fixed = install(&e.plan, &e.new, &e.fx.fetcher(), &control(&cancel), true);
    assert!(matches!(fixed, Ok(Outcome::Repaired { .. })), "{fixed:?}");
    assert_eq!(std::fs::read(was.join("lib/data.txt")).unwrap(), b"payload");
    assert!(!e.new.install_dir(&e.plan.key).exists(), "one copy");
    remove(&e.new, &e.plan.key, &[], &control(&cancel)).unwrap();
    assert!(installed(&e.new).is_empty() && !was.exists());
}

/// A running program holds its tool, whoever started it.
#[cfg(target_os = "linux")]
#[test]
fn a_running_program_keeps_its_tool_in_place_until_it_ends() {
    let e = Earlier::installed();
    let was = e.old.install_dir(&e.plan.key);
    let program = was.join("bin/waiter");
    std::fs::copy("/bin/sleep", &program).unwrap();
    // Another test's fork may hold the copy open for writing a moment.
    let mut child = loop {
        match std::process::Command::new(&program).arg("60").spawn() {
            Ok(child) => break child,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::yield_now();
            }
            Err(e) => panic!("{e}"),
        }
    };
    // It is mapped once it runs its own image.
    while relocate::programs_in(&was).is_empty() {
        assert!(child.try_wait().unwrap().is_none(), "it ended early");
        std::thread::yield_now();
    }
    let kept = relocate::relocate(&e.new).kept;
    assert!(kept[0].1.contains("in use by waiter ("), "{kept:?}");
    let cancel = AtomicBool::new(false);
    let refused = remove(&e.new, &e.plan.key, &[], &control(&cancel));
    assert!(
        matches!(refused, Err(InstallError::InUse(_))),
        "{refused:?}"
    );
    assert!(program.exists());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(relocate::relocate(&e.new).moved.len(), 1);
}

/// A removal that stopped half way in the earlier folder is finished or
/// undone there, not carried over.
#[test]
fn an_interrupted_change_in_the_earlier_folder_is_settled_there() {
    let e = Earlier::installed();
    let cancel = AtomicBool::new(false);
    let at_removal = |s: Stage| s == Stage::Removing;
    let mut stops = control(&cancel);
    stops.crash = &at_removal;
    assert!(remove(&e.old, &e.plan.key, &[], &stops).is_err());
    recover(&e.new);
    relocate::relocate(&e.new);
    let all = installed(&e.new);
    assert!(all.len() <= 1, "{all:?}");
    for (dir, _) in &all {
        assert_eq!(verify(dir).unwrap(), Vec::<String>::new());
    }
    assert!(store::entries(&e.old).is_empty());
}

#[test]
fn deleting_kept_downloads_spares_tools_other_files_and_running_downloads() {
    let e = Earlier::installed();
    relocate::relocate(&e.new);
    let size = e.bytes.len() as u64;
    assert_eq!(relocate::downloads_size(&e.new), size);
    std::fs::create_dir_all(&e.new.cache).unwrap();
    let other = e.new.cache.join("notes.txt");
    std::fs::write(&other, "mine").unwrap();
    let writing = e.new.partial(&"a".repeat(64));
    std::fs::write(&writing, "half").unwrap();
    // Another window is fetching this one.
    let theirs = e.new.cached(&"b".repeat(64));
    std::fs::write(&theirs, "whole").unwrap();
    let key = Key {
        version: "2.0.0".into(),
        ..e.plan.key.clone()
    };
    let Ok(LockAttempt::Held(_other)) = store::try_lock(&e.new, &key.file_stem()) else {
        panic!("the lock is free");
    };
    let sha256 = "b".repeat(64);
    store::record(&e.new, &key, Journal::Fetching { sha256 }).unwrap();
    assert_eq!(relocate::clear_downloads(&e.new), size);
    assert_eq!(relocate::downloads_size(&e.new), 0);
    assert!(other.exists() && writing.exists() && theirs.exists());
    assert_eq!(
        verify(&e.new.install_dir(&e.plan.key)).unwrap(),
        Vec::<String>::new()
    );
}

/// What was downloaded for a tool stays as long as the tool does, and a
/// month at least; what no tool came from goes after that.
#[test]
fn old_downloads_of_no_installed_tool_go() {
    let e = Earlier::installed();
    relocate::relocate(&e.new);
    let size = e.bytes.len() as u64;
    std::fs::create_dir_all(&e.new.cache).unwrap();
    let left = e.new.cached(&"c".repeat(64));
    std::fs::write(&left, "whole").unwrap();
    let half = e.new.partial(&"d".repeat(64));
    std::fs::write(&half, "half").unwrap();
    let other = e.new.cache.join("notes.txt");
    std::fs::write(&other, "mine").unwrap();
    let month = relocate::KEPT_WITHOUT_TOOL;
    let old = SystemTime::now() - month - Duration::from_secs(60 * 60);
    let age = |path: &Path| {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(old).unwrap();
    };
    // The tool's own is still in the earlier folder.
    let of_tool = e.old.cached(&e.plan.sha256);
    age(&of_tool);
    age(&other);
    // Fresh ones stay.
    assert_eq!(relocate::drop_old_downloads(&e.new, SystemTime::now()), 0);
    age(&left);
    age(&half);
    assert_eq!(relocate::drop_old_downloads(&e.new, SystemTime::now()), 9);
    assert!(!left.exists() && !half.exists());
    assert!(of_tool.exists() && other.exists());

    // Removing the tool lets go of its old download at once.
    let cancel = AtomicBool::new(false);
    assert_eq!(relocate::downloads_size(&e.new), size);
    remove(&e.new, &e.plan.key, &[], &control(&cancel)).unwrap();
    assert!(!of_tool.exists() && other.exists());
}
