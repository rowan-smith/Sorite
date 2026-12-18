//! Regression (Windows): supervised programs started by a parent without a
//! console (the released application) must not open console windows. With
//! Windows Terminal as the default terminal each such window was a
//! terminal window that took focus (and reported 0x800700E8 when the
//! program had already exited).
//!
//! The parent here is `ide-gui-parent`, a GUI-subsystem program, so the
//! test does not inherit the console of the test runner. The child asks
//! Windows for its console window (`GetConsoleWindow`, through PowerShell,
//! so no unsafe code): zero means it has a console without a window, which
//! is what `CREATE_NO_WINDOW` gives. Without the flag a console program
//! started by a GUI parent gets a new, visible console window.

#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

const GUI_PARENT: &str = env!("CARGO_BIN_EXE_ide-gui-parent");

/// Run `program args` under the GUI parent and return its report.
fn under_gui_parent(extra: &[&str], program: &str, args: &[&str]) -> String {
    let dir = tempfile_dir();
    let report = dir.join("report.txt");
    let status = Command::new(GUI_PARENT)
        .arg(&report)
        .args(extra)
        .arg(program)
        .args(args)
        .status()
        .expect("the helper starts");
    assert!(status.success(), "helper: {status:?}");
    let text = std::fs::read_to_string(&report).expect("the helper wrote a report");
    let _ = std::fs::remove_dir_all(&dir);
    text
}

fn tempfile_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "sorite-console-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn field<'a>(report: &'a str, name: &str) -> Option<&'a str> {
    report
        .lines()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
}

#[test]
fn the_helper_runs_a_program_and_reports_it() {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("cmd.exe", &["/d", "/c", "echo hello"])
    } else {
        ("sh", &["-c", "echo hello"])
    };
    let report = under_gui_parent(&[], program, args);
    assert_eq!(field(&report, "stdout"), Some("hello"), "{report}");
    assert_eq!(field(&report, "code"), Some("Some(0)"), "{report}");
    assert_eq!(field(&report, "left_running"), Some("0"), "{report}");
}

#[test]
fn a_missing_program_is_reported_not_shown() {
    let report = under_gui_parent(&[], "sorite-no-such-program-xyz", &[]);
    assert!(
        field(&report, "error").is_some_and(|e| e.contains("was not found")),
        "{report}"
    );
    assert!(report.contains("failed_to_start=1"), "{report}");
}

#[test]
fn cancellation_from_a_parent_without_a_console_ends_the_tree() {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("cmd.exe", &["/d", "/c", "ping -n 30 127.0.0.1 >NUL"])
    } else {
        ("sh", &["-c", "sleep 30"])
    };
    let started = std::time::Instant::now();
    let report = under_gui_parent(&["--kill-after-ms", "300"], program, args);
    assert_eq!(field(&report, "reason"), Some("Killed"), "{report}");
    assert_eq!(field(&report, "left_running"), Some("0"), "{report}");
    assert!(
        started.elapsed().as_secs() < 20,
        "killed promptly: {report}"
    );
}

/// PowerShell's `-EncodedCommand`: Base64 of UTF-16LE, so no quoting rule
/// of any layer can change the script.
#[cfg(windows)]
fn encoded(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Prints `<own console window> <console window of a grandchild>`.
#[cfg(windows)]
const CONSOLE_PROBE: &str = r#"
$sig = '[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow();'
Add-Type -Namespace SoriteTest -Name Console -MemberDefinition $sig
$own = [SoriteTest.Console]::GetConsoleWindow().ToInt64()
$inner = 'Add-Type -Namespace SoriteTest -Name Console -MemberDefinition ''[DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow();''; [SoriteTest.Console]::GetConsoleWindow().ToInt64()'
$bytes = [System.Text.Encoding]::Unicode.GetBytes($inner)
$child = & powershell.exe -NoLogo -NoProfile -NonInteractive -EncodedCommand ([Convert]::ToBase64String($bytes))
"$own $child"
"#;

#[cfg(windows)]
fn powershell() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

#[cfg(windows)]
#[test]
fn children_of_a_gui_parent_have_no_console_window() {
    let ps = powershell();
    let report = under_gui_parent(
        &[],
        ps.to_str().unwrap(),
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded(CONSOLE_PROBE),
        ],
    );
    assert_eq!(field(&report, "code"), Some("Some(0)"), "{report}");
    assert_eq!(
        field(&report, "stdout"),
        Some("0 0"),
        "the child and its own child must have no console window: {report}"
    );
}

/// Git discovery runs `git` exactly as the IDE does (through the
/// supervisor) from a parent without a console, and its output is captured.
#[cfg(windows)]
#[test]
fn git_from_a_gui_parent_is_captured() {
    let Some(git) = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join("git.exe"))
        .find(|p| p.is_file())
    else {
        eprintln!("git is not on PATH: skipped");
        return;
    };
    let report = under_gui_parent(&[], git.to_str().unwrap(), &["--version"]);
    assert!(
        field(&report, "stdout").is_some_and(|s| s.starts_with("git version")),
        "{report}"
    );
}

#[cfg(windows)]
#[test]
fn registry_queries_from_a_gui_parent_are_captured() {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let reg = Path::new(&root).join(r"System32\reg.exe");
    let report = under_gui_parent(
        &[],
        reg.to_str().unwrap(),
        &[
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "/v",
            "CurrentBuild",
        ],
    );
    // `reg.exe` prints the key on the first line and the value below it.
    assert_eq!(field(&report, "code"), Some("Some(0)"), "{report}");
    assert!(
        report
            .lines()
            .any(|l| l.contains("CurrentBuild") && l.contains("REG_SZ")),
        "{report}"
    );
}
