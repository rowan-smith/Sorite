//! CPU profiling with `dotnet-trace` (Phase 3 032), Microsoft's
//! cross-platform EventPipe tracer (MIT), which the person installs as a
//! .NET tool. It starts the built program, samples it, and writes a
//! speedscope file next to its trace when the program exits.
//!
//! Its frames name a method (`app!Shop.Cart.Total(int32)`) but no file, so
//! they are located through the assembly's own portable PDB (beside the
//! `.dll` or embedded in it), read with this extension's metadata reader:
//! the method's first source line. Nothing is built here: a project that
//! has not been built is refused with the reason.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_language_api::prelude::*;
use ide_language_api::profiling::{
    CaptureFormat, FrameQuery, FrameSource, ProfilePlan, ProfileRequest,
};

use crate::assembly::model::Assembly;
use crate::assembly::pdb;
use crate::assembly::reader::Reader;

/// The trace's file name inside the host's folder; dotnet-trace writes the
/// speedscope file beside it.
const TRACE: &str = "trace.nettrace";
const CAPTURE: &str = "trace.speedscope.json";
/// Largest assembly or PDB read to locate frames.
const MAX_ASSEMBLY_BYTES: u64 = 64 * 1024 * 1024;
/// Folders looked through for a built assembly.
const MAX_SEARCHED_FOLDERS: usize = 512;
const INSTALL: &str = "dotnet-trace on the PATH (`dotnet tool install --global dotnet-trace`) and the .NET runtime the program targets";

pub(crate) fn plan(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
) -> Result<ProfilePlan, ProviderError> {
    if request.kind == ide_language_api::profiling::ProfileKind::Allocations {
        return Err(ProviderError::Invalid(
            "allocation profiles of .NET programs are not available yet: they need dotnet-trace's GC events, which Sorite does not read".into(),
        ));
    }
    let dll = match request.target.as_deref() {
        Some(target) if target.ends_with(".dll") => {
            [request.cwd.join(target), project.root.join(target)]
                .into_iter()
                .find(|p| p.is_file())
                .ok_or_else(|| ProviderError::Invalid(format!("`{target}` does not exist")))?
        }
        Some(target) => {
            return Err(ProviderError::Invalid(format!(
                "`{target}` is not a built assembly; name the program's .dll, or leave the target empty to use the project's"
            )));
        }
        None => {
            let name = assembly_name(&project.root).ok_or_else(|| {
                ProviderError::Invalid(
                    "the project has no project file to name its assembly".into(),
                )
            })?;
            built(&project.root, &format!("{name}.dll")).ok_or_else(|| {
                ProviderError::Invalid(format!(
                    "{name}.dll has not been built (nothing under bin/); build the project first"
                ))
            })?
        }
    };
    let mut args = vec![
        "collect".to_owned(),
        "--format".into(),
        "speedscope".into(),
        "-o".into(),
        request.folder.join(TRACE).display().to_string(),
        "--".into(),
        "dotnet".into(),
        dll.display().to_string(),
    ];
    args.extend(request.args.iter().cloned());
    Ok(ProfilePlan {
        profiler: "dotnet-trace".into(),
        program: "dotnet-trace".into(),
        args,
        env: Vec::new(),
        capture: request.folder.join(CAPTURE),
        format: CaptureFormat::Speedscope,
        capture_on_stop: false,
        requires: INSTALL.into(),
        convert: None,
    })
}

/// The project file's stem: the default assembly name.
fn assembly_name(root: &Path) -> Option<String> {
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.extension()
                .is_some_and(|e| matches!(e.to_str(), Some("csproj" | "fsproj" | "vbproj")))
        })
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
}

/// The newest `file` under `root/bin`, bounded.
fn built(root: &Path, file: &str) -> Option<PathBuf> {
    let mut stack = vec![root.join("bin")];
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        seen += 1;
        if seen > MAX_SEARCHED_FOLDERS {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() && entry.file_name() == file {
                let modified = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(t, _)| modified > *t) {
                    best = Some((modified, entry.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// One method as frames name it: `Namespace.Type+Nested.Method`.
struct Method {
    rid: u32,
    params: Option<u32>,
}

/// An assembly's methods by name, and their first source lines.
struct Located {
    methods: HashMap<String, Vec<Method>>,
    symbols: pdb::Symbols,
}

/// The source of each `module!Type.Method(params)` frame: the method's
/// first line in its assembly's PDB. Assemblies are those the program
/// ran (`request.target`'s folder, or the project's build output);
/// frames of other modules (the runtime, packages without symbols) and
/// overloads that cannot be told apart get no line.
pub(crate) fn locate(
    project: &ProjectDescriptor,
    request: &ProfileRequest,
    frames: &[FrameQuery],
) -> Vec<Option<FrameSource>> {
    let folder = match request.target.as_deref().filter(|t| t.ends_with(".dll")) {
        Some(t) => [request.cwd.join(t), project.root.join(t)]
            .into_iter()
            .find(|p| p.is_file())
            .and_then(|p| p.parent().map(Path::to_path_buf)),
        None => assembly_name(&project.root)
            .and_then(|n| built(&project.root, &format!("{n}.dll")))
            .and_then(|p| p.parent().map(Path::to_path_buf)),
    };
    let Some(folder) = folder else {
        return vec![None; frames.len()];
    };
    let mut modules: HashMap<String, Option<Located>> = HashMap::new();
    frames
        .iter()
        .map(|frame| {
            let (module, rest) = frame.name.split_once('!')?;
            if module.is_empty() || module.contains(['/', '\\']) || module.starts_with('.') {
                return None;
            }
            let located = modules
                .entry(module.to_owned())
                .or_insert_with(|| load(&folder.join(format!("{module}.dll"))))
                .as_ref()?;
            let (name, params) = match rest.split_once('(') {
                Some((name, args)) => {
                    let args = args.strip_suffix(')').unwrap_or(args).trim();
                    let count = if args.is_empty() {
                        0
                    } else {
                        args.split(',').count() as u32
                    };
                    (name, Some(count))
                }
                None => (rest, None),
            };
            let candidates: Vec<&Method> = located
                .methods
                .get(name)?
                .iter()
                .filter(|m| params.is_none() || m.params.is_none() || m.params == params)
                .collect();
            // Overloads with the same arity cannot be told apart: no guess.
            let [method] = candidates[..] else {
                return None;
            };
            let point = located
                .symbols
                .methods
                .get(&method.rid)?
                .iter()
                .find(|p| p.line != 0)?;
            let path = located.symbols.documents.get(&point.document)?;
            Some(FrameSource {
                path: PathBuf::from(path),
                line: Some(point.line),
            })
        })
        .collect()
}

fn load(dll: &Path) -> Option<Located> {
    let read = |path: &Path| {
        let meta = std::fs::metadata(path).ok()?;
        (meta.is_file() && meta.len() <= MAX_ASSEMBLY_BYTES)
            .then(|| std::fs::read(path).ok())
            .flatten()
    };
    let bytes = read(dll)?;
    let asm = Assembly::read(&bytes).ok()?;
    let expected = pdb::expected_id(&asm.image);
    let symbols = match pdb::embedded(&asm.image, MAX_ASSEMBLY_BYTES) {
        Ok(Some(embedded)) => pdb::read(&embedded, expected).ok()?,
        _ => pdb::read(&read(&dll.with_extension("pdb"))?, expected).ok()?,
    };
    let mut methods: HashMap<String, Vec<Method>> = HashMap::new();
    for m in &asm.methods {
        let Ok(owner) = asm.type_def_name(m.owner, '+') else {
            continue;
        };
        methods
            .entry(format!("{owner}.{}", m.name))
            .or_default()
            .push(Method {
                rid: m.rid,
                params: param_count(&asm, m.signature),
            });
    }
    Some(Located { methods, symbols })
}

/// The parameter count a method signature blob declares.
fn param_count(asm: &Assembly<'_>, signature: u32) -> Option<u32> {
    let mut r = Reader::new(asm.md.blob(signature).ok()?);
    let convention = r.u8().ok()?;
    if convention & 0x10 != 0 {
        r.compressed().ok()?; // generic parameter count
    }
    r.compressed().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(root: &Path) -> ProjectDescriptor {
        ProjectDescriptor {
            id: "dotnet#.".into(),
            provider: ProviderId::parse("sorite.csharp/project").unwrap(),
            root: root.to_path_buf(),
            language: LanguageId::new("csharp"),
            targets: Vec::new(),
            model: Default::default(),
            toolchain: None,
        }
    }

    fn request(root: &Path, target: Option<&str>) -> ProfileRequest {
        ProfileRequest {
            target: target.map(Into::into),
            args: vec!["--fast".into()],
            cwd: root.to_path_buf(),
            folder: root.join("capture"),
            kind: Default::default(),
        }
    }

    #[test]
    fn a_built_assembly_runs_under_dotnet_trace_into_the_hosts_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("Shop.csproj"), "<Project />").unwrap();
        let err = plan(&project(root), &request(root, None))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Shop.dll has not been built"), "{err}");
        fs::create_dir_all(root.join("bin/Debug/net10.0")).unwrap();
        fs::write(root.join("bin/Debug/net10.0/Shop.dll"), "MZ").unwrap();

        let p = plan(&project(root), &request(root, None)).unwrap();
        assert_eq!(p.program, "dotnet-trace");
        assert_eq!(p.format, CaptureFormat::Speedscope);
        assert_eq!(p.capture, root.join("capture").join(CAPTURE));
        assert!(p.convert.is_none());
        let dash = p.args.iter().position(|a| a == "--").unwrap();
        assert_eq!(p.args[..3], ["collect", "--format", "speedscope"]);
        assert_eq!(
            p.args[dash + 1..],
            [
                "dotnet".to_owned(),
                root.join("bin")
                    .join("Debug")
                    .join("net10.0")
                    .join("Shop.dll")
                    .display()
                    .to_string(),
                "--fast".to_owned()
            ]
        );
        let p = plan(
            &project(root),
            &request(root, Some("bin/Debug/net10.0/Shop.dll")),
        )
        .unwrap();
        assert!(p.args.iter().any(|a| a.ends_with("Shop.dll")));
        for (bad, why) in [
            (Some("Program.cs"), "not a built assembly"),
            (Some("missing.dll"), "does not exist"),
        ] {
            let e = plan(&project(root), &request(root, bad))
                .unwrap_err()
                .to_string();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }

    #[test]
    fn frames_without_their_assembly_are_not_located() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("Shop.csproj"), "<Project />").unwrap();
        fs::create_dir_all(root.join("bin/Debug/net10.0")).unwrap();
        fs::write(root.join("bin/Debug/net10.0/Shop.dll"), "not an assembly").unwrap();
        let frames = [
            FrameQuery {
                name: "Shop!Shop.Cart.Total(int32)".into(),
                line: None,
            },
            FrameQuery {
                name: "System.Private.CoreLib!System.String.Concat()".into(),
                line: None,
            },
            FrameQuery {
                name: "../evil!X.Y()".into(),
                line: None,
            },
            FrameQuery {
                name: "no module".into(),
                line: None,
            },
        ];
        assert_eq!(
            locate(&project(root), &request(root, None), &frames),
            vec![None, None, None, None]
        );
    }
}
