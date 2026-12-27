//! Which compile database clangd reads for a file: the first one in the
//! folders above it, as clangd looks for them.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Most of a `.clangd` file that is read.
const MAX_CONFIG: u64 = 64 * 1024;

/// The compile database of `file`. `None` without one, where the nearest
/// folder has only fixed flags (`compile_flags.txt`: nothing is indexed),
/// and where a `.clangd` names the database itself.
pub(crate) fn of(file: &Path) -> Option<PathBuf> {
    let mut found = None;
    for folder in file.ancestors().skip(1) {
        if chooses_database(&folder.join(".clangd")) {
            return None;
        }
        if found.is_some() {
            continue;
        }
        let database = ["compile_commands.json", "build/compile_commands.json"]
            .iter()
            .map(|name| folder.join(name))
            .find(|path| path.is_file());
        match database {
            Some(path) => found = Some(path),
            None if folder.join("compile_flags.txt").is_file() => return None,
            None => {}
        }
    }
    found
}

/// Whether a `.clangd` file says where the database is.
fn chooses_database(config: &Path) -> bool {
    let mut text = Vec::new();
    config.is_file()
        && File::open(config)
            .and_then(|f| f.take(MAX_CONFIG).read_to_end(&mut text))
            .is_ok()
        && String::from_utf8_lossy(&text).contains("CompilationDatabase")
}

#[cfg(test)]
mod tests {
    use super::of;

    #[test]
    fn the_nearest_database_counts_unless_the_configuration_names_one() {
        let dir = tempfile::tempdir().unwrap();
        let at = |rel: &str| dir.path().join(rel);
        let write = |rel: &str, text: &str| {
            std::fs::create_dir_all(at(rel).parent().unwrap()).unwrap();
            std::fs::write(at(rel), text).unwrap();
        };
        write("compile_commands.json", "[]");
        write("sub/build/compile_commands.json", "[]");
        write("sub/src/a.cpp", "");
        write("flags/compile_flags.txt", "-Wall");
        assert_eq!(of(&at("main.cpp")), Some(at("compile_commands.json")));
        assert_eq!(
            of(&at("sub/src/a.cpp")),
            Some(at("sub/build/compile_commands.json"))
        );
        assert_eq!(of(&at("flags/b.cpp")), None);
        // Settings that say nothing about it change nothing.
        write("sub/.clangd", "Diagnostics:\n  UnusedIncludes: Strict\n");
        assert!(of(&at("sub/src/a.cpp")).is_some());
        write(
            ".clangd",
            "CompileFlags:\n  CompilationDatabase: out/Debug\n",
        );
        assert_eq!(of(&at("sub/src/a.cpp")), None);
    }
}
