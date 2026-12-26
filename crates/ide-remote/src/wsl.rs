//! How a workspace host is started in a WSL distribution. Everything after
//! that is the same for every place ([`crate::link`]).

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use ide_process::{Input, OutputMode, Owner, ProcessSpec, Supervisor};

use crate::link::Program;

/// Where the host is expected, seen from the person's home folder there.
/// The experiment does not install it.
pub const HOST: &str = "./.local/share/sorite/sorite-workspace-host";

/// Windows' own program, never one that is found first on the `PATH`.
fn wsl() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let system = std::env::var_os("SystemRoot")?;
    let program = PathBuf::from(system).join("System32").join("wsl.exe");
    program.is_file().then_some(program)
}

/// A distribution's name as `wsl.exe` takes it. One that could be read as
/// an option is refused.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('-')
        && !name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
}

/// The host in `distribution`. Neither the folder nor anything else of the
/// person's is in the command line.
pub fn program(distribution: &str) -> Result<Program, String> {
    let wsl = wsl().ok_or("this computer has no WSL")?;
    command(wsl, distribution)
}

fn command(wsl: PathBuf, distribution: &str) -> Result<Program, String> {
    if !valid_name(distribution) {
        return Err("that is not the name of a distribution".into());
    }
    let args = ["--distribution", distribution, "--cd", "~", "--exec", HOST];
    Ok(Program {
        program: wsl,
        args: args.map(OsString::from).to_vec(),
    })
}

/// The distributions of this computer. Asks `wsl.exe`, which can take a
/// moment: not for the window's thread.
pub fn distributions() -> Result<Vec<String>, String> {
    let wsl = wsl().ok_or("this computer has no WSL")?;
    let cwd = ide_process::neutral_folder();
    let owner = Owner {
        workspace: cwd.clone(),
        provider: "wsl".into(),
        operation: 0,
    };
    let mut spec = ProcessSpec::new(wsl, cwd, owner).args(["--list", "--quiet"]);
    spec.stdin = Input::Null;
    spec.stdout = OutputMode::Capture { limit: 64 * 1024 };
    spec.deadline = Some(Duration::from_secs(15));
    let process = Supervisor::new()
        .spawn(spec, None)
        .map_err(|e| e.to_string())?;
    let report = process
        .wait_timeout(Duration::from_secs(20))
        .ok_or("WSL did not answer")?;
    Ok(names(&report.stdout))
}

/// `wsl.exe --list` writes UTF-16 to a pipe, or UTF-8 when `WSL_UTF8` is
/// set for the person.
fn names(output: &[u8]) -> Vec<String> {
    let text = if output.contains(&0) {
        let units: Vec<u16> = output
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(output).into_owned()
    };
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| valid_name(l))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributions_are_read_in_both_encodings() {
        let wide: Vec<u8> = "Ubuntu\r\nDebian GNU\r\n\r\n"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(names(&wide), ["Ubuntu", "Debian GNU"]);
        assert_eq!(names(b"Ubuntu-24.04\n"), ["Ubuntu-24.04"]);
        assert!(names(b"").is_empty());
    }

    #[test]
    fn a_name_is_one_argument_and_never_an_option() {
        let made = command("wsl.exe".into(), "Ubuntu 24").unwrap();
        assert_eq!(
            made.args,
            ["--distribution", "Ubuntu 24", "--cd", "~", "--exec", HOST]
        );
        for bad in ["", "--system", "a\nb", "a/b", "a\\b"] {
            assert!(command("wsl.exe".into(), bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    #[cfg(not(windows))]
    fn there_is_no_wsl_here() {
        assert!(program("Ubuntu").is_err());
        assert!(distributions().is_err());
    }
}
