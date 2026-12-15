//! Python project templates (Phase 3 035): plain files, nothing is run
//! and no environment is created.

use ide_language_api::project_templates::{StaticTemplate, StaticTemplates};

/// The Python template provider (`sorite.python/project`).
pub static TEMPLATES: StaticTemplates = StaticTemplates {
    id: "project",
    label: "Python",
    templates: &[StaticTemplate {
        id: "application",
        name: "Python application",
        description: "A pyproject.toml project with a main module and a test.",
        languages: &["python"],
        files: &[
            (
                "pyproject.toml",
                "[project]\nname = \"{{name}}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.10\"\ndependencies = []\n",
            ),
            (
                "main.py",
                "def main() -> None:\n    print(\"Hello, world!\")\n\n\nif __name__ == \"__main__\":\n    main()\n",
            ),
            (
                "test_main.py",
                "from main import main\n\n\ndef test_main(capsys):\n    main()\n    assert capsys.readouterr().out == \"Hello, world!\\n\"\n",
            ),
            (".gitignore", "__pycache__/\n.venv/\n"),
        ],
        open: Some("main.py"),
    }],
};
