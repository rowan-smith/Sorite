//! JavaScript and TypeScript project templates (Phase 3 035): plain
//! files; no package manager runs and nothing is installed.

use ide_language_api::project_templates::{StaticTemplate, StaticTemplates};

/// The JavaScript template provider (`sorite.javascript/project`).
pub static TEMPLATES: StaticTemplates = StaticTemplates {
    id: "project",
    label: "JavaScript",
    templates: &[StaticTemplate {
        id: "node",
        name: "Node.js application",
        description: "A package.json project with an ES module entry point.",
        languages: &["javascript"],
        files: &[
            (
                "package.json",
                "{\n  \"name\": \"{{name}}\",\n  \"version\": \"0.1.0\",\n  \"type\": \"module\",\n  \"main\": \"index.js\",\n  \"scripts\": {\n    \"start\": \"node index.js\",\n    \"test\": \"node --test\"\n  }\n}\n",
            ),
            ("index.js", "console.log(\"Hello, world!\");\n"),
            (".gitignore", "node_modules/\n"),
        ],
        open: Some("index.js"),
    }],
};
