//! Programs that Cargo's settings name in passing: in the compiler's flags
//! and in the variables they set for build scripts (ADR 0118).
//!
//! A flag that can name a program is followed. One that names something in
//! a way that is not understood refuses the build, because the approval
//! would not show it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ide_language_api::build_definition::BuildVariables;
use ide_language_api::prelude::ProviderError;

use crate::agent_build::{Config, on_path, plain, program, refuse};

/// What the settings name, with the setting.
#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) programs: Vec<(String, PathBuf)>,
    /// Files the compiler or linker reads because a flag says so.
    pub(crate) files: BTreeSet<PathBuf>,
    /// The setting that has the compiler keep results of its own.
    pub(crate) store: Option<String>,
}

/// Whether `program` is a linker by its name, and none of the project's.
/// Any other program in its place can hand back what it linked before.
pub(crate) fn is_linker(root: &Path, program: &Path) -> bool {
    const NAMES: [&str; 19] = [
        "cc", "c++", "gcc", "g++", "clang", "clang++", "clang-cl", "ld", "ld.bfd", "ld.gold",
        "ld.lld", "ld.mold", "ld64.lld", "lld", "lld-link", "bfd", "gold", "mold", "wild",
    ];
    let name = program.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let name = name.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    // `aarch64-linux-gnu-gcc`, `clang-18`, `rust-lld`.
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || "-.".contains(c));
    let last = |n: &str| {
        name.strip_suffix(n)
            .is_some_and(|p| p.is_empty() || p.ends_with('-'))
    };
    !program.starts_with(root) && (name == "link" || NAMES.iter().any(|n| last(n)))
}

/// Parts of the names of variables that hold a tool: `CC`, `HOST_CC`,
/// `CC_x86_64-unknown-linux-gnu`.
const TOOLS: [&str; 13] = [
    "CC", "CXX", "AR", "LD", "NM", "RANLIB", "AS", "STRIP", "RUSTC", "RUSTDOC", "LINKER", "CMAKE",
    "PROTOC",
];
/// Variables that change which program or library every other name leads
/// to, or what a tool loads before it does anything.
const EVERYWHERE: [&str; 26] = [
    "PATH",
    "LD_PRELOAD",
    "LD_LIBRARY_PATH",
    "LD_AUDIT",
    "COMPILER_PATH",
    "GCC_EXEC_PREFIX",
    "LIBRARY_PATH",
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    "OBJC_INCLUDE_PATH",
    "CCC_OVERRIDE_OPTIONS",
    "LIB",
    "LIBPATH",
    "INCLUDE",
    "LINK",
    "_LINK_",
    "CL",
    "_CL_",
    "BASH_ENV",
    "ENV",
    "PYTHONPATH",
    "PERL5LIB",
    "RUBYOPT",
    "NODE_OPTIONS",
    "JAVA_TOOL_OPTIONS",
];
/// Files of a folder that a variable names, at most.
const MAX_FOLDER_FILES: usize = 500;

struct Look<'a> {
    root: &'a Path,
    path: Option<&'a str>,
    found: Found,
}

pub(crate) fn find(
    root: &Path,
    config: &Config,
    manifest: Option<&toml::Table>,
    vars: &BuildVariables<'_>,
) -> Result<Found, ProviderError> {
    let path = vars.get("PATH");
    let mut look = Look {
        root,
        path: path.as_deref(),
        found: Found::default(),
    };
    for (file, base, table) in &config.files {
        look.settings(&file.display().to_string(), "", table)?;
        for (name, value) in table
            .get("env")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            look.variable(file, base, name, value)?;
        }
    }
    if let Some(table) = manifest {
        look.settings("Cargo.toml", "", table)?;
    }
    for name in [
        "RUSTFLAGS",
        "CARGO_BUILD_RUSTFLAGS",
        "RUSTDOCFLAGS",
        "CARGO_BUILD_RUSTDOCFLAGS",
    ] {
        if let Some(value) = vars.get(name) {
            look.flags(name, value.split_whitespace().map(str::to_owned).collect())?;
        }
    }
    for name in ["CARGO_ENCODED_RUSTFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS"] {
        if let Some(value) = vars.get(name) {
            look.flags(name, value.split('\u{1f}').map(str::to_owned).collect())?;
        }
    }
    for triple in triples() {
        let upper = triple.to_uppercase().replace('-', "_");
        let name = format!("CARGO_TARGET_{upper}_RUSTFLAGS");
        if let Some(value) = vars.get(&name) {
            look.flags(&name, value.split_whitespace().map(str::to_owned).collect())?;
        }
        for tool in TOOLS {
            for name in [
                format!("{tool}_{triple}"),
                format!("{tool}_{}", triple.replace('-', "_")),
            ] {
                look.tool(&name, vars.get(&name).as_deref());
            }
        }
    }
    for tool in TOOLS.iter().filter(|t| !matches!(**t, "RUSTC" | "RUSTDOC")) {
        for name in [
            (*tool).to_owned(),
            format!("HOST_{tool}"),
            format!("TARGET_{tool}"),
        ] {
            look.tool(&name, vars.get(&name).as_deref());
        }
    }
    for name in ["PKG_CONFIG", "CLANG_PATH", "LLVM_CONFIG_PATH"] {
        look.tool(name, vars.get(name).as_deref());
    }
    Ok(look.found)
}

/// The names this computer's own target can have.
pub(crate) fn triples() -> Vec<String> {
    let (arch, system) = (std::env::consts::ARCH, std::env::consts::OS);
    match system {
        "macos" => vec![format!("{arch}-apple-darwin")],
        "windows" => ["msvc", "gnu", "gnullvm"]
            .map(|abi| format!("{arch}-pc-windows-{abi}"))
            .to_vec(),
        _ => ["-gnu", "-musl", ""]
            .map(|abi| format!("{arch}-unknown-{system}{abi}"))
            .to_vec(),
    }
}

impl Look<'_> {
    fn add(&mut self, role: String, path: PathBuf) {
        let known = |r: &str, found: &Found| found.programs.iter().any(|(k, _)| k == r);
        if self
            .found
            .programs
            .iter()
            .any(|(r, p)| *r == role && *p == path)
        {
            return;
        }
        let mut name = role.clone();
        let mut next = 2;
        while known(&name, &self.found) {
            name = format!("{role} ({next})");
            next += 1;
        }
        self.found.programs.push((name, path));
    }

    /// Every list of flags below `table`, wherever Cargo reads one.
    fn settings(&mut self, file: &str, at: &str, table: &toml::Table) -> Result<(), ProviderError> {
        for (key, value) in table {
            let role = if at.is_empty() {
                key.clone()
            } else {
                format!("{at}.{key}")
            };
            match (key.as_str(), value) {
                // What a build script would print, written down.
                (key, value) if key.starts_with("rustc-") && at.starts_with("target") => {
                    let all: Vec<String> = match value {
                        toml::Value::String(text) => vec![text.clone()],
                        toml::Value::Array(all) => all
                            .iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect(),
                        _ => Vec::new(),
                    };
                    for value in all {
                        if key == "rustc-flags" {
                            self.flags(
                                &role,
                                value.split_whitespace().map(str::to_owned).collect(),
                            )?;
                        } else if key == "rustc-link-search" {
                            self.library_folder(&role, &value)?;
                        } else if key.contains("link-arg") {
                            self.link(&role, &value)?;
                        }
                    }
                }
                ("rustflags" | "rustdocflags", value) if at != "env" => {
                    let flags = match value {
                        toml::Value::String(text) => {
                            Some(text.split_whitespace().map(str::to_owned).collect())
                        }
                        toml::Value::Array(all) => {
                            all.iter().map(|v| v.as_str().map(str::to_owned)).collect()
                        }
                        _ => None,
                    }
                    .ok_or_else(|| refuse(format!("`{role}` of {file} is not understood")))?;
                    self.flags(&role, flags)?;
                }
                ("codegen-backend", toml::Value::String(name))
                    if name.contains(['/', '\\', '.']) =>
                {
                    self.named(&format!("{role} backend"), name, true)?;
                }
                (_, toml::Value::Table(inner)) => self.settings(file, &role, inner)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// `[env]` sets it for the compiler and every build script.
    fn variable(
        &mut self,
        file: &Path,
        base: &Path,
        name: &str,
        value: &toml::Value,
    ) -> Result<(), ProviderError> {
        let upper = name.to_uppercase();
        if EVERYWHERE.contains(&&*upper) || upper.starts_with("DYLD_") {
            return Err(refuse(format!(
                "{} sets {name}, which changes the programs and libraries every step of the build uses",
                file.display()
            )));
        }
        let text = value
            .as_str()
            .or_else(|| value.get("value").and_then(toml::Value::as_str));
        let Some(text) = text else {
            return Err(refuse(format!(
                "`env.{name}` of {} is not understood",
                file.display()
            )));
        };
        let relative = value.get("relative").and_then(toml::Value::as_bool) == Some(true);
        let from = if relative { base } else { self.root };
        let whole = plain(&from.join(text));
        let role = format!("env.{name}");
        if whole.is_file() {
            self.add(role, whole);
            return Ok(());
        }
        // Whatever the variable is called: `CMAKE_PREFIX_PATH` has a tool's
        // name in it and leads to folders all the same.
        self.folders(&role, from, text)?;
        if upper.contains("FLAGS") {
            // For the C compiler, which takes what a linker does.
            for word in text.split_whitespace() {
                self.link(&role, word)?;
            }
        } else if is_tool(&upper) {
            self.tool(&role, Some(text));
            let words = text.split_whitespace().filter(|w| !w.starts_with('-'));
            for name in words.flat_map(listed).filter(|_| !whole.exists()) {
                let path = plain(&from.join(&name));
                if name.components().count() > 1 && path.starts_with(self.root) && !path.exists() {
                    return Err(refuse(format!(
                        "`{}` of {role} is not there, and anything can be put in its place",
                        name.display()
                    )));
                }
            }
        }
        Ok(())
    }

    /// The folders of the project a variable names: one, or a list as the
    /// system or `CMake` writes it.
    fn folders(&mut self, role: &str, from: &Path, text: &str) -> Result<(), ProviderError> {
        for name in listed(text).into_iter().chain([PathBuf::from(text)]) {
            if name.as_os_str().is_empty() {
                continue;
            }
            let folder = plain(&from.join(&name));
            if folder.starts_with(self.root) && folder.is_dir() {
                self.folder(role, &folder)?;
            }
        }
        Ok(())
    }

    /// A folder of the project a variable names: a step can run or read
    /// anything in it.
    fn folder(&mut self, role: &str, folder: &Path) -> Result<(), ProviderError> {
        let mut queue = vec![folder.to_path_buf()];
        let mut seen = 0;
        while let Some(folder) = queue.pop() {
            let read = std::fs::read_dir(&folder)
                .map_err(|e| refuse(format!("{} cannot be read: {e}", folder.display())))?;
            for entry in read.flatten() {
                seen += 1;
                if seen > MAX_FOLDER_FILES {
                    return Err(refuse(format!(
                        "the folder of {role} has more than {MAX_FOLDER_FILES} files"
                    )));
                }
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => queue.push(entry.path()),
                    _ if entry.path().is_file() => {
                        self.found.files.insert(entry.path());
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Whether `value` leads to a folder that is, or could be made, in the
    /// project. Folders of the system are taken as they are, like the
    /// system's own libraries.
    fn own(&self, value: &str) -> bool {
        !Path::new(value).is_absolute() || plain(Path::new(value)).starts_with(self.root)
    }

    /// A folder libraries are looked for in: one named like a library of
    /// the system is linked into every program, build scripts included.
    fn library_folder(&self, setting: &str, value: &str) -> Result<(), ProviderError> {
        let folder = value.split_once('=').map_or(value, |(_, folder)| folder);
        if self.own(folder) {
            return Err(refuse(format!(
                "{setting} looks for libraries in `{folder}`, where anything can be put"
            )));
        }
        Ok(())
    }

    /// A variable's tool, with a wrapper before it or arguments after.
    fn tool(&mut self, role: &str, value: Option<&str>) {
        let Some(value) = value else { return };
        if let Some(path) = program(value, self.root, self.path) {
            return self.add(role.to_owned(), path);
        }
        for word in value.split_whitespace().filter(|w| !w.starts_with('-')) {
            if let Some(path) = program(word, self.root, self.path) {
                self.add(role.to_owned(), path);
            }
        }
    }

    /// A program a flag names. `needed`: it is used for sure.
    fn named(&mut self, role: &str, value: &str, needed: bool) -> Result<(), ProviderError> {
        match program(value, self.root, self.path) {
            Some(path) => self.add(role.to_owned(), path),
            None if needed => {
                return Err(refuse(format!("`{value}` of {role} was not found")));
            }
            None => {}
        }
        Ok(())
    }

    fn flags(&mut self, setting: &str, flags: Vec<String>) -> Result<(), ProviderError> {
        let mut flags = flags.into_iter();
        while let Some(flag) = flags.next() {
            let unclear = || refuse(format!("the flag `{flag}` of {setting} is not understood"));
            let mut value = |long: &str, short: &str| -> Option<String> {
                if flag == long || (!short.is_empty() && flag == short) {
                    return flags.next();
                }
                flag.strip_prefix(&format!("{long}="))
                    .or_else(|| {
                        flag.strip_prefix(short)
                            .filter(|_| !short.is_empty() && !flag.starts_with("--"))
                    })
                    .map(str::to_owned)
            };
            if let Some(option) = value("--codegen", "-C") {
                self.codegen(setting, &option)?;
            } else if let Some(option) = value("-Z", "-Z") {
                let option = option.trim_start_matches('=');
                let (name, value) = option.split_once('=').unwrap_or((option, ""));
                match name.replace('_', "-").as_str() {
                    "codegen-backend" if value.contains(['/', '\\', '.']) => {
                        self.named(&format!("{setting} backend"), value, true)?;
                    }
                    "pre-link-arg" | "pre-link-args" | "post-link-arg" | "post-link-args" => {
                        self.link(setting, value)?;
                    }
                    _ if value.contains(['/', '\\']) => return Err(unclear()),
                    _ => {}
                }
            } else if let Some(option) = value("--extern", "") {
                if let Some((_, file)) = option.split_once('=') {
                    let file = plain(&self.root.join(file));
                    if !file.is_file() {
                        return Err(unclear());
                    }
                    self.add(format!("{setting} --extern"), file);
                }
            } else if let Some(folder) = value("-L", "-L") {
                self.library_folder(setting, &folder)?;
            } else if flag.starts_with('@') || flag.starts_with("--sysroot") {
                return Err(unclear());
            }
        }
        Ok(())
    }

    fn codegen(&mut self, setting: &str, option: &str) -> Result<(), ProviderError> {
        let option = option.trim_start_matches('=');
        let (name, value) = option.split_once('=').unwrap_or((option, ""));
        match name.replace('_', "-").as_str() {
            "linker" => self.named(&format!("{setting} linker"), value, true),
            "incremental" => {
                self.found.store.get_or_insert_with(|| setting.to_owned());
                Ok(())
            }
            "ar" => self.named(&format!("{setting} ar"), value, false),
            "link-arg" => self.link(setting, value),
            "link-args" => value
                .split_whitespace()
                .try_for_each(|arg| self.link(setting, arg)),
            // They can load code into the compiler.
            "llvm-args" | "passes" if value.contains("load") || value.contains(['/', '\\']) => {
                Err(refuse(format!(
                    "the flag `{option}` of {setting} is not understood"
                )))
            }
            _ => {
                let file = plain(&self.root.join(value));
                if !value.is_empty() && file.is_file() {
                    self.found.files.insert(file);
                }
                Ok(())
            }
        }
    }

    /// What a linker is told: it can name another linker, a plug-in, or a
    /// file with more arguments.
    fn link(&mut self, setting: &str, arg: &str) -> Result<(), ProviderError> {
        let unclear = || {
            refuse(format!(
                "the linker argument `{arg}` of {setting} is not understood"
            ))
        };
        let to_linker = arg.strip_prefix("-Wl,");
        for part in to_linker.map_or_else(|| vec![arg], |rest| rest.split(',').collect::<Vec<_>>())
        {
            // `-B` names a folder of programs for the compiler; for the
            // linker itself it is `-Bstatic` and its like.
            let programs = part.starts_with("-B")
                && !(to_linker.is_some()
                    && matches!(
                        part,
                        "-Bstatic"
                            | "-Bdynamic"
                            | "-Bsymbolic"
                            | "-Bsymbolic-functions"
                            | "-Bgroup"
                    ));
            let role = format!("{setting} linker argument");
            if let Some(name) = part.strip_prefix("-fuse-ld=") {
                if name.contains(['/', '\\']) {
                    self.named(&role, name, true)?;
                } else {
                    for name in [
                        format!("ld.{name}"),
                        name.to_owned(),
                        format!("ld64.{name}"),
                    ] {
                        if let Some(path) = on_path(&name, self.path) {
                            self.add(role.clone(), path);
                        }
                    }
                }
            } else if let Some(path) = [
                "--ld-path=",
                "-specs=",
                "--specs=",
                "-fplugin=",
                "-plugin=",
                "--plugin=",
            ]
            .iter()
            .find_map(|p| part.strip_prefix(p))
            {
                self.named(&role, path, true)?;
            } else if programs
                || part.starts_with('@')
                || matches!(part, "-plugin" | "--plugin" | "-specs" | "-L")
                || part.starts_with("-wrapper")
            {
                return Err(unclear());
            } else {
                self.beside(&role, part)?;
            }
        }
        Ok(())
    }
}

impl Look<'_> {
    /// A linker argument of no special kind: the file or folder it is, or
    /// that follows its option (`-Ldir`, `-rpath=dir`, `/LIBPATH:dir`).
    fn beside(&mut self, role: &str, part: &str) -> Result<(), ProviderError> {
        if let Some(folder) = ["-L", "-F", "--library-path=", "/LIBPATH:", "-LIBPATH:"]
            .iter()
            .find_map(|option| {
                let start = part.get(..option.len())?;
                start
                    .eq_ignore_ascii_case(option)
                    .then(|| &part[option.len()..])
            })
            // `-fPIC` is not a folder.
            .filter(|_| !part.starts_with("-f") && !part.starts_with("-l"))
        {
            return self.library_folder(role, folder);
        }
        let values = [
            Some(part),
            part.split_once(['=', ':']).map(|(_, v)| v),
            part.get(2..).filter(|_| part.starts_with('-')),
        ];
        for value in values.into_iter().flatten().filter(|v| !v.is_empty()) {
            let whole = plain(&self.root.join(value));
            if whole.is_file() {
                self.found.files.insert(whole);
            } else if whole.is_dir() && self.own(value) {
                return self.library_folder(role, value);
            }
        }
        Ok(())
    }
}

/// The paths of a list, as `CMake` or the system writes it.
fn listed(text: &str) -> Vec<PathBuf> {
    if text.contains(';') {
        text.split(';').map(PathBuf::from).collect()
    } else {
        std::env::split_paths(text).collect()
    }
}

fn is_tool(name: &str) -> bool {
    name == "PKG_CONFIG"
        || name == "CLANG_PATH"
        || name == "LLVM_CONFIG_PATH"
        || name == "RUSTC_WRAPPER"
        || name.split('_').any(|part| TOOLS.contains(&part))
}
