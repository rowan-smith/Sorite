//! P4-040: several windows, and the person's own editor, change
//! `settings.toml` while each window holds what it read at its start.
//! Nobody's change is undone by the next one.

use std::fs;
use std::path::Path;

use ide_core::config::{ConfigPaths, Settings};
use ide_core::{Ide, IdeOptions};

const AI: &str = "[ai]\n\n[[ai.providers]]\nid = \"local\"\nkind = \"local\"\nbase_url = \"http://127.0.0.1:9/v1\"\nmodels = [\"small\"]\n\n[ai.routes]\nchat = \"local/small\"\n";

fn window(config: &Path) -> Ide {
    Ide::new(IdeOptions::new(ConfigPaths::at(config)))
}

#[test]
fn each_window_writes_only_what_it_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let read = || Settings::load(&path).unwrap();
    fs::write(&path, "font_size = 15.0\n").unwrap();
    let mut a = window(dir.path());
    let mut b = window(dir.path());

    a.set_theme("builtin.light").unwrap();
    // The person adds a model provider in a text editor.
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str(&format!("\n{AI}"));
    fs::write(&path, text).unwrap();
    // The second window knows of neither.
    b.set_extension_enabled("sorite.rainbow-brackets", true)
        .unwrap();
    let now = read();
    assert_eq!(
        now.appearance.color_theme.as_deref(),
        Some("builtin.light"),
        "the first window's change stays"
    );
    assert_eq!(now.ai.as_ref().unwrap().providers.len(), 1);
    assert!((now.font_size - 15.0).abs() < f32::EPSILON);

    // Back and forth: the later change of one value counts, and a window
    // that changes something else does not bring its old value back.
    b.set_theme("builtin.dark").unwrap();
    a.set_extension_enabled("sorite.rainbow-indents", true)
        .unwrap();
    let now = read();
    assert_eq!(now.appearance.color_theme.as_deref(), Some("builtin.dark"));
    for id in ["sorite.rainbow-brackets", "sorite.rainbow-indents"] {
        assert!(now.enabled_extensions.contains(id), "{id}");
    }
    assert!(now.ai.is_some());
    assert!(!dir.path().join("settings.lock").exists());
}

/// Many changes at once, from windows on their own threads.
#[test]
fn changes_at_the_same_moment_are_all_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    fs::write(&path, "").unwrap();
    std::thread::scope(|s| {
        for n in 0..4 {
            let path = &path;
            s.spawn(move || {
                let mut settings = Settings::load(path).unwrap();
                for i in 0..10 {
                    settings
                        .keybindings
                        .insert(format!("window{n}.{i}"), "F5".into());
                    settings.save(path).unwrap();
                }
            });
        }
    });
    assert_eq!(Settings::load(&path).unwrap().keybindings.len(), 40);
}

/// Settings of an older Sorite are read, and copied before the first
/// change writes them in the form of this one.
#[test]
fn older_settings_are_kept_before_they_are_upgraded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    let kept = dir.path().join("settings.toml.before-upgrade");
    let ai = AI.replacen("[ai]\n", "[ai]\nenabled = false\n", 1);
    let old = format!("font_size = 15.0\n\n{ai}");
    fs::write(&path, &old).unwrap();
    let mut ide = window(dir.path());
    assert!(!kept.exists(), "reading changes nothing");
    ide.set_theme("builtin.light").unwrap();
    assert_eq!(fs::read_to_string(&kept).unwrap(), old);
    let now = Settings::load(&path).unwrap();
    assert!(now.disabled_extensions.contains("sorite.ai"));
    assert_eq!(now.ai.as_ref().unwrap().providers.len(), 1);

    // The next change is an ordinary one.
    fs::remove_file(&kept).unwrap();
    ide.set_theme("builtin.dark").unwrap();
    assert!(!kept.exists());
}
