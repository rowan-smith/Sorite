//! .NET project templates (Phase 3 035 amendment): the SDK's own
//! generator, `dotnet new`, with the person's consent. No restore, no
//! template update check, no telemetry; only templates the SDK already has.

use ide_language_api::project_templates::{ToolTemplate, ToolTemplates};

const ENV: &[(&str, &str)] = &[
    ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
    ("DOTNET_NOLOGO", "1"),
    ("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false"),
    ("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false"),
];

const DISCLOSURE: &[&str] = &[
    "Runs your .NET SDK (`dotnet new`) with a template the SDK already has.",
    "No restore, no template update check and no telemetry: nothing is downloaded or installed.",
];

/// The .NET generator provider (`sorite.dotnet/dotnet-new`).
pub static GENERATORS: ToolTemplates = ToolTemplates {
    id: "dotnet-new",
    label: ".NET",
    templates: &[
        ToolTemplate {
            id: "console",
            name: "Console app (dotnet new console)",
            description: "The SDK's console application template.",
            languages: &["csharp"],
            program: "dotnet",
            args: &[
                "new",
                "console",
                "--name",
                "{{name}}",
                "--output",
                "{{name}}",
                "--no-restore",
                "--no-update-check",
            ],
            env: ENV,
            open: Some("Program.cs"),
            disclosure: DISCLOSURE,
        },
        ToolTemplate {
            id: "classlib",
            name: "Class library (dotnet new classlib)",
            description: "The SDK's class library template.",
            languages: &["csharp"],
            program: "dotnet",
            args: &[
                "new",
                "classlib",
                "--name",
                "{{name}}",
                "--output",
                "{{name}}",
                "--no-restore",
                "--no-update-check",
            ],
            env: ENV,
            open: Some("Class1.cs"),
            disclosure: DISCLOSURE,
        },
    ],
};
