//! Discovery cost with the bundled probes (Phase 3 task 013A ledger):
//! wall time, processes started and files read for an empty machine, a
//! provisioned synthetic one, and this machine. Advisory numbers only.
//!
//! `cargo run --release -p ide-languages --example toolchain_discovery`

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use ide_languages::provider::toolchain_probes;
use ide_toolchains::{Arch, Host, Options, Os, Snapshot, SupervisedRunner, discover};

fn tool(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\necho 1.0.0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn provision(home: &Path) {
    for v in ["1.81.0", "1.83.0", "1.97.0"] {
        let tc = home.join(format!(
            ".rustup/toolchains/{v}-x86_64-unknown-linux-gnu/bin"
        ));
        for t in [
            "rustc",
            "cargo",
            "rust-analyzer",
            "rustfmt",
            "clippy-driver",
        ] {
            tool(&tc.join(t));
        }
    }
    for t in ["rustc", "cargo", "rustup"] {
        tool(&home.join(".cargo/bin").join(t));
    }
    for v in ["3.9.18", "3.10.13", "3.11.7", "3.12.1", "3.13.0"] {
        tool(&home.join(format!(".pyenv/versions/{v}/bin/python3")));
    }
    for v in ["v18.19.0", "v20.11.0", "v22.1.0"] {
        for t in ["node", "npm", "npx"] {
            tool(&home.join(format!(".nvm/versions/node/{v}/bin/{t}")));
        }
    }
    tool(&home.join(".dotnet/dotnet"));
    for v in ["6.0.428", "8.0.404", "9.0.100"] {
        std::fs::create_dir_all(home.join(".dotnet/sdk").join(v)).unwrap();
    }
    for v in ["17.0.9-tem", "21.0.2-tem"] {
        let jdk = home.join(".sdkman/candidates/java").join(v);
        tool(&jdk.join("bin/java"));
        tool(&jdk.join("bin/javac"));
        std::fs::write(
            jdk.join("release"),
            format!("JAVA_VERSION=\"{}\"\n", &v[..v.len() - 4]),
        )
        .unwrap();
    }
}

fn report(name: &str, snap: &Snapshot) {
    println!(
        "{name:<12} wall {:>6.1} ms  spawned {:>3}  folders {:>4}  files {:>3}  installations {:>3}  missing {:>3}",
        snap.stats.wall.as_secs_f64() * 1000.0,
        snap.stats.spawned,
        snap.stats.folders_read,
        snap.stats.files_read,
        snap.installations.len(),
        snap.diagnostics.len()
    );
}

fn main() {
    let probes: Vec<_> = toolchain_probes().iter().collect();
    let runs = 5;
    let dir = tempfile::tempdir().unwrap();
    let empty_home = dir.path().join("empty");
    let full_home = dir.path().join("full");
    std::fs::create_dir_all(&empty_home).unwrap();
    provision(&full_home);
    let synthetic = |home: &Path| {
        let env = BTreeMap::from([("PATH".to_owned(), String::new())]);
        let mut host = Host::new(Os::Linux, Some(Arch::X86_64), Some(home.to_path_buf()), env);
        host.system_root = Some(home.join("no-system"));
        host
    };
    let supervisor = Arc::new(ide_process::Supervisor::new());
    let runner = SupervisedRunner::new(supervisor);
    let allow = |_: &Path| true;
    for (name, host, may_run) in [
        ("empty", synthetic(&empty_home), false),
        ("provisioned", synthetic(&full_home), false),
        ("this-machine", Host::current(), true),
    ] {
        for run in 0..runs {
            let options = Options {
                may_run: &allow,
                runner: may_run.then_some(&runner as &dyn ide_toolchains::Runner),
                ..Options::default()
            };
            let snap = discover(&probes, &host, &options);
            if run == runs - 1 || run == 0 {
                report(&format!("{name}#{run}"), &snap);
            }
        }
    }
    // What each installation has beyond its executable (P4-037).
    let host = Host::current();
    let options = Options {
        may_run: &allow,
        runner: Some(&runner as &dyn ide_toolchains::Runner),
        ..Options::default()
    };
    let snap = discover(&probes, &host, &options);
    for i in snap
        .installations
        .iter()
        .filter(|i| !i.components.is_empty())
    {
        let list = |present: bool| -> Vec<&str> {
            let some = i.components.iter().filter(|c| c.present == present);
            some.map(|c| c.id.as_str()).collect()
        };
        println!(
            "{} {} at {}: has {:?}, lacks {:?}",
            i.tool,
            i.version.as_deref().unwrap_or("?"),
            i.root.display(),
            list(true),
            list(false)
        );
    }
    println!("ecosystems: {}", probes.len());
}
