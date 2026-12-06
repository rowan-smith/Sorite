//! The WebView's privileges are exactly Sorite's own commands: no Tauri
//! plugin and no core permission, and a CSP that loads only bundled code.

use std::fs;

fn json(path: &str) -> serde_json::Value {
    let text =
        fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/").to_owned() + path).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn build_rs_commands() -> Vec<String> {
    let text = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/build.rs")).unwrap();
    let list = text.split("&[").nth(1).unwrap().split(']').next().unwrap();
    list.split(',')
        .map(|s| s.trim().trim_matches('"').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

#[test]
fn only_app_commands_are_granted() {
    let caps = fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities"))
        .unwrap()
        .count();
    assert_eq!(caps, 1, "one capability file");
    let cap = json("capabilities/main.json");
    assert_eq!(cap["windows"], serde_json::json!(["main"]));
    assert!(cap.get("remote").is_none(), "no remote origins");
    let granted: Vec<String> = cap["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().expect("plain permission ids").to_owned())
        .collect();
    for p in &granted {
        assert!(
            !p.contains(':'),
            "{p}: plugin or core permissions are not allowed"
        );
        assert!(p.starts_with("allow-"), "{p}");
    }
    let mut expected: Vec<String> = build_rs_commands()
        .iter()
        .map(|c| format!("allow-{}", c.replace('_', "-")))
        .collect();
    let mut granted_sorted = granted.clone();
    expected.sort();
    granted_sorted.sort();
    assert_eq!(
        granted_sorted, expected,
        "capability matches the command list"
    );
}

#[test]
fn csp_loads_only_bundled_code() {
    let conf = json("tauri.conf.json");
    let csp = conf["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("script-src 'self'"));
    assert!(!csp.contains("unsafe-eval"));
    assert!(!csp.contains("http:") || csp.contains("http://ipc.localhost"));
    assert!(!csp.contains("https:"));
    assert_eq!(conf["app"]["withGlobalTauri"], false);
    assert!(
        conf["build"].get("devUrl").is_none(),
        "no dev server URL in the shipped config"
    );
    assert!(conf.get("plugins").is_none());
}
