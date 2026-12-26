//! What a test calls a tool on this system.

/// `name` as `Command` finds it. Windows looks for `name.exe` only, but
/// npm, Maven, Gradle and others are scripts there (`npm.cmd`,
/// `gradle.bat`), so the ending of the first one on the search path is
/// added.
pub fn tool(name: &str) -> String {
    if cfg!(windows) && std::path::Path::new(name).extension().is_none() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        for folder in std::env::split_paths(&path) {
            for ending in ["exe", "cmd", "bat"] {
                let file = format!("{name}.{ending}");
                if folder.join(&file).is_file() {
                    return file;
                }
            }
        }
    }
    name.to_owned()
}
