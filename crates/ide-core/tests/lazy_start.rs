//! PF-006 (R-23): version control starts no worker before first use. One
//! test in its own binary, so no other test's threads are counted.

#[cfg(target_os = "linux")]
#[test]
fn version_control_workers_start_on_first_use() {
    use std::time::{Duration, Instant};

    use ide_core::config::ConfigPaths;
    use ide_core::{Ide, IdeOptions};

    fn vcs_threads() -> Vec<String> {
        std::fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
            .map(|name| name.trim().to_owned())
            .filter(|name| name.starts_with("vcs-"))
            .collect()
    }

    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    std::fs::create_dir_all(root.join("src")).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(vcs_threads().is_empty(), "{:?}", vcs_threads());
    ide.vcs_activate();
    let deadline = Instant::now() + Duration::from_secs(10);
    while vcs_threads().is_empty() {
        assert!(Instant::now() < deadline, "activation starts discovery");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}
