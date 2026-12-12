//! A JVM launch plan against a real JDK: compiled classes run from the
//! plan's command line, and a debug launch listens with JDWP on loopback
//! and prints its port. No debugger attaches (task 019).
//!
//! Needs `javac` and `java` (a JDK) on PATH. Opt-in:
//! `cargo test -p ide-lang-java --test jvm_real -- --ignored`.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ide_lang_java::jvm;

fn jdk_home() -> PathBuf {
    let out = Command::new("java")
        .args(["-XshowSettings:properties", "-version"])
        .output()
        .expect("java on PATH");
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let home = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("java.home = ").map(str::to_owned))
        .expect("java.home");
    std::fs::canonicalize(home).unwrap()
}

#[test]
#[ignore = "requires a JDK on PATH"]
fn a_launch_plan_runs_and_a_debug_launch_listens_on_loopback() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src/shop/Main.java");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    std::fs::write(
        &src,
        "package shop;\npublic class Main { public static void main(String[] a) { System.out.println(\"args=\" + String.join(\",\", a)); } }\n",
    )
    .unwrap();
    let classes = dir.path().join("classes");
    let status = Command::new("javac")
        .arg("-d")
        .arg(&classes)
        .arg(&src)
        .status()
        .unwrap();
    assert!(status.success());

    let home = jdk_home();
    let plan = jvm::launch(
        &home,
        "shop.Main",
        vec![classes.clone()],
        vec!["a".into(), "-cp".into()],
        dir.path(),
        false,
    )
    .unwrap();
    let inv = plan.invocation();
    let out = Command::new(&inv.program)
        .args(&inv.args)
        .current_dir(&inv.cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "args=a,-cp");

    let debug = jvm::launch(
        &home,
        "shop.Main",
        vec![classes],
        Vec::new(),
        dir.path(),
        true,
    )
    .unwrap();
    let inv = debug.invocation();
    let mut child = Command::new(&inv.program)
        .args(&inv.args)
        .current_dir(&inv.cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut port = None;
    for line in stdout.lines() {
        let line = line.unwrap();
        if let Some(p) = jvm::listening_port(&line) {
            port = Some(p);
            break;
        }
        assert!(Instant::now() < deadline);
    }
    let port = port.expect("the JVM prints its JDWP port");
    // Suspended: it waits for a debugger, on loopback only.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    assert!(
        child.try_wait().unwrap().is_none(),
        "suspended until a debugger attaches"
    );
    let _ = child.kill();
    let _ = child.wait();
    assert!(jvm::attach("127.0.0.1", port).is_ok());
}
