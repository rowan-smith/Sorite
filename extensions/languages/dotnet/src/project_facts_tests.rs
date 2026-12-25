use super::*;
use ide_language_api::prelude::{CancelToken, LanguageProvider, SnapshotLimits, WorkspaceSnapshot};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A multi-targeted solution with a condition, central package management
/// and `Directory.Build.props`, plus a second solution and a filter in the
/// same folder.
fn fixture(root: &Path) {
    write(
        root,
        "Directory.Build.props",
        "<Project><PropertyGroup><DefineConstants>$(DefineConstants);FROM_PROPS</DefineConstants></PropertyGroup></Project>",
    );
    write(
        root,
        "Directory.Packages.props",
        r#"<Project>
  <PropertyGroup><ManagePackageVersionsCentrally>true</ManagePackageVersionsCentrally></PropertyGroup>
  <ItemGroup>
    <PackageVersion Include="Newtonsoft.Json" Version="13.0.3" />
    <PackageVersion Include="System.Memory" Version="4.5.5" />
  </ItemGroup>
</Project>"#,
    );
    write(
        root,
        "src/Lib/Lib.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><TargetFrameworks>net8.0;net10.0</TargetFrameworks></PropertyGroup>
  <ItemGroup><PackageReference Include="Newtonsoft.Json" /></ItemGroup>
  <ItemGroup Condition="'$(TargetFramework)' == 'net8.0'">
    <ProjectReference Include="..\Legacy\Legacy.csproj" />
    <PackageReference Include="System.Memory" />
  </ItemGroup>
</Project>"#,
    );
    write(
        root,
        "src/Legacy/Legacy.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup></Project>"#,
    );
    write(
        root,
        "src/App/App.csproj",
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup>
  <ItemGroup><ProjectReference Include="../Lib/Lib.csproj" /></ItemGroup>
</Project>"#,
    );
    write(
        root,
        "All.slnx",
        r#"<Solution><Project Path="src/App/App.csproj" /><Project Path="src/Lib/Lib.csproj" /><Project Path="src/Legacy/Legacy.csproj" /></Solution>"#,
    );
    write(
        root,
        "Libs.slnx",
        r#"<Solution><Project Path="src/Lib/Lib.csproj" /><Project Path="src/Legacy/Legacy.csproj" /></Solution>"#,
    );
    write(
        root,
        "App.slnf",
        r#"{"solution": {"path": "All.slnx", "projects": ["src\\App\\App.csproj"]}}"#,
    );
}

fn discover(root: &Path) -> Vec<ProjectDescriptor> {
    let snapshot =
        WorkspaceSnapshot::scan(root, &SnapshotLimits::default(), &CancelToken::new()).unwrap();
    crate::providers::DotnetProjects::new()
        .discover_projects(&snapshot, &CancelToken::new())
        .unwrap()
}

fn ok(label: &str, stdout: &str) -> EvaluationOutput {
    EvaluationOutput {
        label: label.into(),
        success: true,
        status: "exit status 0".into(),
        stdout: stdout.into(),
        stderr_tail: Vec::new(),
    }
}

fn props(root: &Path, extra: &[(&str, &str)]) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    for (k, v) in [
        ("BaseIntermediateOutputPath", "obj\\"),
        ("BaseOutputPath", "bin\\"),
        (
            "DirectoryBuildPropsPath",
            root.join("Directory.Build.props").to_str().unwrap(),
        ),
        (
            "DirectoryPackagesPropsPath",
            root.join("Directory.Packages.props").to_str().unwrap(),
        ),
        ("ManagePackageVersionsCentrally", "true"),
        ("NETCoreSdkVersion", "10.0.405"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    {
        map.insert(k.into(), Value::String(v.into()));
    }
    map
}

fn central() -> Value {
    serde_json::json!([
        {"Identity": "Newtonsoft.Json", "Version": "13.0.3"},
        {"Identity": "System.Memory", "Version": "4.5.5"}
    ])
}

#[test]
fn several_solutions_and_a_filter_share_one_folder_statically() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path());
    let found = discover(dir.path());
    assert_eq!(found.len(), 1);
    let facts = &found[0].model;
    let group = facts.group.as_ref().unwrap();
    assert_eq!(group.kind, GroupKind::Solution);
    assert_eq!(group.name, "All + App + Libs");
    assert_eq!(group.file, found[0].root);
    assert_eq!(
        facts.meta("dotnet.solutions"),
        Some("All.slnx, App.slnf, Libs.slnx")
    );
    // The condition is named, not guessed.
    assert_eq!(facts.origin, FactOrigin::Partial);
    assert!(
        facts.unresolved.iter().any(|u| u.starts_with("Lib:")),
        "{:?}",
        facts.unresolved
    );
    let app = dir.path().join("src/App");
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == app && s.kind == SourceSetKind::Main)
    );
    assert!(
        facts
            .source_sets
            .iter()
            .any(|s| s.path == app.join("obj") && s.kind == SourceSetKind::Generated)
    );
    assert!(facts.exclusions.contains(&app.join("bin")));
    // Statically the conditional reference is unconditional.
    let lib8 = facts
        .variants
        .iter()
        .find(|v| v.name == "Lib net8.0")
        .unwrap();
    let lib10 = facts
        .variants
        .iter()
        .find(|v| v.name == "Lib net10.0")
        .unwrap();
    assert_eq!(lib8.references, lib10.references);
}

#[test]
fn a_filter_lists_projects_relative_to_its_solution() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "filters/App.slnf",
        r#"{"solution": {"path": "..\\All.sln", "projects": ["src\\App\\App.csproj"]}}"#,
    );
    write(
        dir.path(),
        "src/App/App.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\" />",
    );
    let s = crate::providers::read_solution(dir.path(), "filters/App.slnf");
    assert_eq!(s.projects, ["src/App/App.csproj"]);
}

#[test]
fn each_framework_has_its_own_references_and_packages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    let project = discover(root).remove(0);
    let consent = consent(&project).unwrap();
    assert!(consent.contains("No target runs"), "{consent}");

    // The plan: version, one evaluation per project file, then one per
    // framework of Lib once its first evaluation answered.
    let mut done = Vec::new();
    let first = next_step(&project, &done).unwrap();
    assert_eq!(first.label, "dotnet --version");
    done.push(ok("dotnet --version", "10.0.405\n"));
    let mut labels = Vec::new();
    let answers: BTreeMap<String, Value> = [
        (
            "msbuild src/App/App.csproj".to_owned(),
            serde_json::json!({
                "Properties": props(root, &[("TargetFramework", "net10.0"), ("AssemblyName", "App"), ("OutputType", "Exe"), ("DefineConstants", ";FROM_PROPS;TRACE")]),
                "Items": {"ProjectReference": [{"Identity": "../Lib/Lib.csproj", "FullPath": root.join("src/Lib/Lib.csproj")}], "PackageReference": [], "PackageVersion": central()}
            }),
        ),
        (
            "msbuild src/Legacy/Legacy.csproj".to_owned(),
            serde_json::json!({
                "Properties": props(root, &[("TargetFramework", "net8.0"), ("AssemblyName", "Legacy")]),
                "Items": {"ProjectReference": [], "PackageReference": [], "PackageVersion": central()}
            }),
        ),
        (
            "msbuild src/Lib/Lib.csproj".to_owned(),
            serde_json::json!({
                "Properties": props(root, &[("TargetFramework", ""), ("TargetFrameworks", "net8.0;net10.0"), ("AssemblyName", "Lib")]),
                "Items": {"ProjectReference": [], "PackageReference": [{"Identity": "Newtonsoft.Json"}], "PackageVersion": central()}
            }),
        ),
        (
            "msbuild src/Lib/Lib.csproj net8.0".to_owned(),
            serde_json::json!({
                "Properties": props(root, &[("TargetFramework", "net8.0"), ("LangVersion", "12.0"), ("AssemblyName", "Lib"), ("DefineConstants", ";FROM_PROPS;TRACE;DEBUG")]),
                "Items": {
                    "ProjectReference": [{"Identity": "..\\Legacy\\Legacy.csproj"}],
                    "PackageReference": [{"Identity": "Newtonsoft.Json"}, {"Identity": "System.Memory"}],
                    "PackageVersion": central()
                }
            }),
        ),
        (
            "msbuild src/Lib/Lib.csproj net10.0".to_owned(),
            serde_json::json!({
                "Properties": props(root, &[("TargetFramework", "net10.0"), ("LangVersion", "14.0"), ("AssemblyName", "Lib")]),
                "Items": {"ProjectReference": [], "PackageReference": [{"Identity": "Newtonsoft.Json"}], "PackageVersion": central()}
            }),
        ),
    ]
    .into_iter()
    .collect();
    while let Some(step) = next_step(&project, &done) {
        assert_eq!(step.invocation.program, Path::new("dotnet"));
        let args = &step.invocation.args;
        assert_eq!(args[0], "msbuild");
        // Evaluation only: no target, restore or build switch.
        assert!(
            !args
                .iter()
                .any(|a| a.starts_with("-t") || a.starts_with("-restore") || a == "build"),
            "{args:?}"
        );
        labels.push(step.label.clone());
        done.push(ok(&step.label, &answers[&step.label].to_string()));
    }
    assert_eq!(
        labels,
        [
            "msbuild src/App/App.csproj",
            "msbuild src/Legacy/Legacy.csproj",
            "msbuild src/Lib/Lib.csproj",
            "msbuild src/Lib/Lib.csproj net8.0",
            "msbuild src/Lib/Lib.csproj net10.0",
        ]
    );
    let model = read_evaluation(&project, &done).unwrap();
    let f = &model.facts;
    assert!(f.origin.is_evaluated());
    assert!(f.unresolved.is_empty(), "{:?}", f.unresolved);
    let lib8 = f.variants.iter().find(|v| v.name == "Lib net8.0").unwrap();
    let lib10 = f.variants.iter().find(|v| v.name == "Lib net10.0").unwrap();
    assert_eq!(lib8.references, [root.join("src/Legacy/Legacy.csproj")]);
    assert!(lib10.references.is_empty());
    assert_eq!(
        lib8.packages,
        ["Newtonsoft.Json@13.0.3", "System.Memory@4.5.5"]
    );
    assert_eq!(lib10.packages, ["Newtonsoft.Json@13.0.3"]);
    assert!(lib8.defines.contains(&"FROM_PROPS".to_owned()));
    assert_eq!(f.meta("dotnet.sdk"), Some("10.0.405"));
    // The newest of the frameworks' versions, as MSBuild says it.
    let mut evaluated = project.clone();
    evaluated.model = f.clone();
    let v = language_version(&evaluated, &root.join("src/Lib/a.cs")).unwrap();
    assert_eq!((v.number, v.from.as_str()), (Some(14), "MSBuild"));
    assert_eq!(f.meta("dotnet.central-packages"), Some("true"));
    assert!(
        f.source_sets
            .iter()
            .any(|s| s.path == root.join("src/Lib/obj") && s.kind == SourceSetKind::Generated)
    );
    assert!(model.inputs.contains(&root.join("Directory.Build.props")));
    assert!(
        model
            .inputs
            .contains(&root.join("Directory.Packages.props"))
    );
    assert!(model.inputs.contains(&root.join("src/Lib/Lib.csproj")));
}

#[test]
fn a_project_msbuild_cannot_evaluate_is_named_and_the_rest_kept() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fixture(root);
    let project = discover(root).remove(0);
    let mut done = vec![ok("dotnet --version", "10.0.405")];
    while let Some(step) = next_step(&project, &done) {
        if step.label.contains("App") {
            done.push(EvaluationOutput {
                label: step.label,
                success: false,
                status: "exit status 1".into(),
                stdout: String::new(),
                stderr_tail: vec![
                    "src/App/App.csproj : error MSB4025: The project file could not be loaded."
                        .into(),
                ],
            });
        } else {
            let json = serde_json::json!({
                "Properties": props(root, &[("TargetFramework", "net8.0")]),
                "Items": {}
            });
            done.push(ok(&step.label, &json.to_string()));
        }
    }
    let model = read_evaluation(&project, &done).unwrap();
    assert!(
        model.facts.unresolved[0].contains("MSB4025"),
        "{:?}",
        model.facts.unresolved
    );
    assert!(
        model
            .facts
            .variants
            .iter()
            .any(|v| v.name == "Legacy net8.0")
    );
}

#[test]
fn nothing_to_evaluate_without_project_files() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Empty.slnx", "<Solution />");
    let project = discover(dir.path()).remove(0);
    assert!(consent(&project).is_none());
}

#[test]
fn the_c_sharp_version_is_stated_or_the_frameworks_default_and_never_guessed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (name, properties) in [
        (
            "Stated",
            "<TargetFramework>net10.0</TargetFramework><LangVersion>12</LangVersion>",
        ),
        (
            "Preview",
            "<TargetFramework>net10.0</TargetFramework><LangVersion>preview</LangVersion>",
        ),
        (
            "Default",
            "<TargetFrameworks>net8.0;net9.0-windows</TargetFrameworks>",
        ),
        ("Old", "<TargetFramework>netstandard2.0</TargetFramework>"),
        ("Future", "<TargetFramework>net42.0</TargetFramework>"),
        (
            "Property",
            "<TargetFramework>net10.0</TargetFramework><LangVersion>$(Ours)</LangVersion>",
        ),
    ] {
        write(
            root,
            &format!("{name}/{name}.csproj"),
            &format!(
                "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup>{properties}</PropertyGroup></Project>"
            ),
        );
        write(root, &format!("{name}/a.cs"), "class A { }");
    }
    let projects = discover(root);
    let version = |name: &str, file: &str| {
        let file = root.join(name).join(file);
        projects
            .iter()
            .find_map(|p| language_version(p, &file))
            .map(|v| (v.number, v.text, v.from))
    };
    let expect = |number, text: &str, from: &str| Some((number, text.to_owned(), from.to_owned()));
    let stated = "LangVersion in the project file";
    assert_eq!(version("Stated", "a.cs"), expect(Some(12), "C# 12", stated));
    assert_eq!(
        version("Preview", "a.cs"),
        expect(None, "C# preview", stated)
    );
    assert_eq!(
        version("Default", "a.cs"),
        expect(Some(13), "C# 13", "the default of net9.0-windows")
    );
    assert_eq!(
        version("Old", "a.cs"),
        expect(Some(7), "C# 7", "the default of netstandard2.0")
    );
    assert_eq!(version("Future", "a.cs"), None);
    assert_eq!(version("Property", "a.cs"), None);
    assert_eq!(version("Stated", "a.razor"), None);
    // A file above the project folders can change it, and is named.
    write(root, "Directory.Build.props", "<Project />");
    let projects = discover(root);
    let v = projects
        .iter()
        .find_map(|p| language_version(p, &root.join("Old/a.cs")))
        .unwrap();
    assert!(
        v.from.contains("Directory.Build.props can change"),
        "{}",
        v.from
    );
}
