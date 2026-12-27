//! Who answers a language feature (P4-035): `[language.<id>.features]` over
//! `[language.<id>] analysis`, with a synthetic analyser beside the fake
//! language server. Defaults decide as before; a choice applies at once,
//! nothing of the provider that lost stays visible, a request the settings
//! rule out is never sent, and the state says what a choice does not stop.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::feature_owners::{Answering, FeatureState, LanguageFeature, Suppression};
use ide_core::languages::LanguageId;
use ide_core::languages::analysis::{
    Analyser, AnalyserInfo, AnalysisDiagnostic, AnalysisError, AnalysisRequest, AnalysisResult,
    DiagnosticSeverity, OutlineItem,
};
use ide_core::languages::lsp::{ServerConfig, ServerReadiness, ServiceState};
use ide_core::languages::provider::{LanguageProvider, ProviderId, ProviderRole};
use ide_core::settings_catalogue::{SettingScope, SettingsError};
use ide_core::{Ide, IdeOptions, SemanticStatus};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

/// Each line with `ERROR` is a problem, each `fn` line is `own <name>` in
/// the outline. It neither completes nor formats.
#[derive(Debug)]
struct Own;

impl Analyser for Own {
    fn info(&self) -> AnalyserInfo {
        AnalyserInfo {
            source: "own".into(),
            completion: false,
            formatting: false,
            navigation: false,
            state_bytes: 0,
        }
    }

    fn analyse(&self, request: &AnalysisRequest<'_>) -> Result<AnalysisResult, AnalysisError> {
        let mut result = AnalysisResult::default();
        let mut at = 0;
        for line in request.text.split_inclusive('\n') {
            let range = at..at + line.trim_end().len();
            if line.contains("ERROR") {
                result.diagnostics.push(AnalysisDiagnostic {
                    range: range.clone(),
                    severity: DiagnosticSeverity::Error,
                    message: "own error".into(),
                    code: None,
                    fix: None,
                });
            }
            if let Some(rest) = line.strip_prefix("fn ") {
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
                result.outline.push(OutlineItem {
                    name: format!("own {name}"),
                    detail: None,
                    kind: 12,
                    range: range.clone(),
                    selection: range,
                    depth: 0,
                });
            }
            at += line.len();
        }
        Ok(result)
    }
}

#[derive(Debug)]
struct Provider(ProviderId);

impl LanguageProvider for Provider {
    fn id(&self) -> &ProviderId {
        &self.0
    }
    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }
    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(Own))
    }
}

const MANIFEST: &str = "manifest_version = 2\nid = \"test.lin\"\nname = \"lin\"\nversion = \"0.1.0\"\n\
     engine = \"^0.1\"\n[[contributes.languages]]\nid = \"lin\"\nname = \"Lin\"\nextensions = [\"lin\"]\n\
     providers = { analysis = \"test.lin/analysis\" }\n";

const TEXT: &str = "fn one() {\n    ERROR\n}\nfn two() {\n}\n";

struct Fixture {
    dir: tempfile::TempDir,
    ide: Ide,
    id: DocumentId,
}

fn fixture(settings: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let paths = ConfigPaths::at(dir.path().join("config"));
    fs::create_dir_all(paths.settings().parent().unwrap()).unwrap();
    fs::write(paths.settings(), settings).unwrap();
    let root = dir.path().join("w");
    fs::create_dir_all(&root).unwrap();
    let root = ide_core::workspace::canonicalize(&root).unwrap();
    fs::write(root.join("a.lin"), TEXT).unwrap();
    let mut options = IdeOptions::new(paths);
    options.extra_extensions = vec![MANIFEST.into()];
    options.providers = vec![Arc::new(Provider(
        ProviderId::parse("test.lin/analysis").unwrap(),
    ))];
    options.server_overrides = vec![(
        LanguageId::new("lin"),
        Some(ServerConfig {
            id: "fake".into(),
            command: fake_server(),
            args: vec!["--semantic".into()],
            settings: None,
            inherit_env: Vec::new(),
            runtimes: Vec::new(),
            runtime_gap: None,
            env: Vec::new(),
            initialization_options: None,
            approved: None,
            client_commands: Vec::new(),
            startup: None,
            save_check: None,
            readiness: ServerReadiness::Running,
        }),
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let id = ide.open_file(&root.join("a.lin")).unwrap();
    let mut f = Fixture { dir, ide, id };
    f.until("the server", |ide, id| {
        matches!(
            ide.language_status(id).semantic,
            SemanticStatus::Service {
                state: ServiceState::Running,
                ..
            }
        )
    });
    f
}

impl Fixture {
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Ide, DocumentId) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            self.ide.poll(Instant::now());
            if done(&mut self.ide, self.id) {
                return;
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        panic!(
            "timed out waiting for {what}; problems: {:?}",
            problems(&self.ide, self.id)
        );
    }

    fn choose(&mut self, feature: LanguageFeature, choice: &str) {
        self.ide
            .set_setting(feature.key(), &lin(), choice.into())
            .unwrap();
    }

    fn state(&self, feature: LanguageFeature) -> FeatureState {
        self.ide.feature_state(self.id, feature)
    }

    fn outline(&mut self) -> Vec<String> {
        self.ide.request_outline(self.id).unwrap();
        self.until("an outline", |ide, id| ide.outline(id).is_some());
        let outline = self.ide.outline(self.id).unwrap();
        outline.entries.iter().map(|e| e.name.clone()).collect()
    }
}

fn lin() -> SettingScope {
    SettingScope::Language("lin".into())
}

fn problems(ide: &Ide, id: DocumentId) -> Vec<String> {
    let mut out: Vec<String> = ide
        .document(id)
        .unwrap()
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    out.sort();
    out
}

fn shows(expected: &'static [&'static str]) -> impl FnMut(&mut Ide, DocumentId) -> bool {
    move |ide, id| problems(ide, id) == expected
}

fn server() -> Answering {
    Answering::Server {
        id: "fake".into(),
        both: false,
    }
}

fn own() -> Answering {
    Answering::Native("own".into())
}

#[test]
fn problems_follow_the_choice_at_once_and_come_back() {
    let mut f = fixture("");
    f.until("the server's problem", shows(&["fake error"]));
    let state = f.state(LanguageFeature::Diagnostics);
    assert_eq!(state.answering, server());
    assert_eq!(state.alternative.as_deref(), Some("Sorite's own (own)"));
    assert_eq!(state.suppression, Suppression::None);

    // No edit follows: what the server reported once must not be needed
    // again to show it later.
    f.choose(LanguageFeature::Diagnostics, "native");
    f.until("Sorite's problem alone", shows(&["own error"]));
    let state = f.state(LanguageFeature::Diagnostics);
    assert_eq!(state.answering, own());
    assert_eq!(state.suppression, Suppression::NotShown);
    assert!(
        state.text().contains("still does the work"),
        "{}",
        state.text()
    );

    f.choose(LanguageFeature::Diagnostics, "external");
    f.until("the server's problem again", shows(&["fake error"]));

    // The server goes on reporting while hidden; an edit shows it stays so.
    f.choose(LanguageFeature::Diagnostics, "native");
    let len = f.ide.document(f.id).unwrap().text.len_chars();
    f.ide
        .set_selection(f.id, ide_core::text::Selection::caret(len));
    f.ide
        .edit(f.id, ide_core::text::EditCommand::Insert("ERROR\n".into()));
    f.until(
        "both lines, from Sorite",
        shows(&["own error", "own error"]),
    );
    f.outline();
    assert_eq!(problems(&f.ide, f.id), ["own error", "own error"]);
}

#[test]
fn the_analyser_preference_shows_only_its_own_problems() {
    // Documented so since ADR 0095, but the server's were shown as well.
    let mut f = fixture("[language.lin]\nanalysis = \"analyser\"\n");
    f.until("Sorite's problem", shows(&["own error"]));
    // The server answers this after it reported its problems.
    f.ide.request_occurrences(f.id, 3).unwrap();
    f.until("an answer of the server", |ide, id| {
        ide.occurrences(id).is_some()
    });
    assert_eq!(problems(&f.ide, f.id), ["own error"]);
    // One feature can still go to the server.
    f.choose(LanguageFeature::Diagnostics, "external");
    f.until("the server's problem", shows(&["fake error"]));
    assert_eq!(f.state(LanguageFeature::Outline).answering, own());
}

#[test]
fn merging_is_kept_for_a_feature_left_automatic() {
    let mut f = fixture("[language.lin]\nanalysis = \"merge\"\n");
    f.until("both problems", shows(&["fake error", "own error"]));
    assert_eq!(
        f.state(LanguageFeature::Diagnostics).answering,
        Answering::Server {
            id: "fake".into(),
            both: true
        }
    );
}

#[test]
fn the_outline_changes_hands_and_no_old_answer_stays() {
    let mut f = fixture("");
    assert_eq!(f.outline(), ["one", "two"]);
    let before = f.ide.semantic_refreshes(f.id);
    f.choose(LanguageFeature::Outline, "native");
    assert!(f.ide.outline(f.id).is_none(), "the server's is dropped");
    assert_eq!(f.ide.semantic_refreshes(f.id).owners, before.owners + 1);
    assert_eq!(f.outline(), ["own one", "own two"]);
    assert_eq!(
        f.state(LanguageFeature::Outline).suppression,
        Suppression::NotAsked
    );
    f.ide
        .reset_setting(LanguageFeature::Outline.key(), &lin())
        .unwrap();
    assert_eq!(f.outline(), ["one", "two"]);
}

#[test]
fn native_without_a_native_form_is_unavailable_and_never_made_up() {
    let mut f = fixture("");
    f.choose(LanguageFeature::Formatting, "native");
    let why = f.ide.format_document(f.id).unwrap_err();
    assert!(why.contains("none of its own"), "{why}");
    let state = f.state(LanguageFeature::Formatting);
    assert!(matches!(state.answering, Answering::Nobody(_)));
    assert_eq!(state.alternative.as_deref(), Some("fake"));
    assert_eq!(state.suppression, Suppression::NotAsked);
}

#[test]
fn an_optional_feature_that_is_off_is_not_asked_for() {
    let mut f = fixture("");
    f.ide.request_inlay_hints(f.id, 0..TEXT.len()).unwrap();
    f.until("hints", |ide, id| ide.inlay_hints(id).is_some());
    f.choose(LanguageFeature::InlayHints, "off");
    assert!(f.ide.inlay_hints(f.id).is_none());
    assert!(!f.ide.feature_wanted(f.id, LanguageFeature::InlayHints));
    assert!(f.ide.feature_wanted(f.id, LanguageFeature::CodeLenses));
    let why = f.ide.request_inlay_hints(f.id, 0..TEXT.len()).unwrap_err();
    assert_eq!(why, "Settings turn inlay hints off for Lin");
    // The others go on.
    f.ide.request_semantic_tokens(f.id).unwrap();
    f.until("colours", |ide, id| ide.semantic_tokens(id).is_some());
}

#[test]
fn choices_are_checked_saved_and_removed() {
    let mut f = fixture("");
    let key = LanguageFeature::Outline.key();
    assert!(matches!(
        f.ide
            .set_setting(key, &SettingScope::Application, "native".into()),
        Err(SettingsError::Scope { .. })
    ));
    assert!(matches!(
        f.ide.set_setting(key, &lin(), "off".into()),
        Err(SettingsError::Invalid(_))
    ));
    assert_eq!(f.ide.setting(key, &lin()).unwrap().effective, "auto");
    f.choose(LanguageFeature::Outline, "native");
    let path = ConfigPaths::at(f.dir.path().join("config")).settings();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("[language.lin.features]"), "{saved}");
    let exported = f.ide.export_settings().unwrap();
    assert!(exported.text.contains("outline = \"native\""));
    f.ide.reset_setting(key, &lin()).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("[language."), "nothing is left: {saved}");
}

#[test]
fn a_language_without_an_open_file_claims_nothing() {
    let f = fixture("");
    let states = f.ide.feature_states("sql");
    assert_eq!(states.len(), LanguageFeature::ALL.len());
    assert!(states.iter().all(|s| s.answering == Answering::NotDecided));
}
