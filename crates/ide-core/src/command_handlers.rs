//! First-party native command handlers (PF-007). Each entry is owned by
//! the subsystem named beside it and registered at session creation from
//! this static table; built-ins not listed here are carried out by a
//! frontend. Dispatch is [`Ide::execute_command_as`]: look up, check
//! access, invoke.

use crate::Ide;
use crate::commands::{NativeCall, NativeFn, NativeHandler, ids};
use crate::documents::DocumentId;
use crate::semantics;
use ide_languages::packages::PackageRequest;
use ide_languages::testing::TestSelection;

/// (id, owning subsystem, handler).
const NATIVE: &[(&str, &str, NativeFn)] = &[
    // Workflows added in 036 run in the core; the answer appears in the
    // AI conversation like any workflow's.
    (ids::AI_COMMIT_MESSAGE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.generateCommitMessage")
    }),
    (ids::AI_EXPLAIN_CONFLICT, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainConflict")
    }),
    (ids::AI_EXPLAIN_COVERAGE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainCoverage")
    }),
    (ids::AI_EXPLAIN_PROFILE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainProfile")
    }),
    (ids::AI_EXPLAIN_DEPENDENCIES, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainDependencies")
    }),
    // P4-034: evidence-grounded workflows, compositions of registered
    // context sources and the normal review.
    (ids::AI_REVIEW_WITH_EVIDENCE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.reviewWithEvidence")
    }),
    (ids::AI_EXPLAIN_ARCHITECTURE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainArchitecture")
    }),
    (ids::AI_DOCUMENT_CODE, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.documentCode")
    }),
    (ids::AI_EXPLAIN_ARTIFACT, "ai", |ide, call| {
        workflow(ide, call, "sorite.workflow.explainArtifact")
    }),
    (ids::HTTP_SEND, "http", |ide, call| {
        let id = call.active.ok_or("no .http document is active")?;
        let line = ide
            .document(id)
            .map(|d| d.text.char_to_line(d.selection.head))
            .ok_or("no .http document is active")?;
        let index = ide
            .http_request_at_line(id, line)
            .ok_or("the caret is not in a request")?;
        ide.send_http_request(id, index).map(|_| ())
    }),
    (ids::HTTP_CANCEL, "http", |ide, _| {
        let sending: Vec<_> = ide
            .http_history()
            .into_iter()
            .filter(|e| e.state == crate::http_client::HttpState::Sending)
            .map(|e| e.id)
            .collect();
        if sending.is_empty() {
            return Err("no request is being sent".into());
        }
        for id in sending {
            let _ = ide.cancel_http_request(id);
        }
        Ok(())
    }),
    (ids::RECENT_CLEAR, "recent", |ide, _| {
        ide.clear_recent_projects()
    }),
    (ids::HOSTING_DETECT, "hosting", |ide, _| {
        ide.hosting_detect()
    }),
    (ids::HTTP_CLEAR_HISTORY, "http", |ide, _| {
        ide.clear_http_history();
        Ok(())
    }),
    (ids::RUN_SELECTED, "run_configs", |ide, _| {
        start_selected(ide, crate::run_sessions::RunMode::Run)
    }),
    (ids::DEBUG_SELECTED, "run_configs", |ide, _| {
        start_selected(ide, crate::run_sessions::RunMode::Debug)
    }),
    (ids::RUN_STOP, "run_configs", |ide, _| {
        let selected = ide
            .selected_run_configuration()
            .map(|e| e.config.id.clone());
        let running = |s: &&crate::run_sessions::RunSession| !s.is_finished();
        let session = ide
            .run_sessions()
            .iter()
            .rev()
            .filter(running)
            .find(|s| Some(&s.configuration) == selected.as_ref())
            .or_else(|| ide.run_sessions().iter().rev().find(running))
            .map(|s| s.id.clone())
            .ok_or("nothing is running")?;
        ide.stop_run_session(&session)
    }),
    (ids::RUN_RERUN, "run_configs", |ide, _| {
        ide.rerun_last().map(|_| ())
    }),
    (ids::DEBUG_STOP_ALL, "debugger", |ide, _| {
        let live: Vec<u64> = ide
            .debug_sessions()
            .iter()
            .filter(|s| s.state.is_live())
            .map(|s| s.id)
            .collect();
        if live.is_empty() {
            return Err("nothing is being debugged".into());
        }
        // Child sessions end with their parents; ending one twice is
        // harmless.
        for id in live {
            ide.debug_stop_session(id);
        }
        Ok(())
    }),
    (ids::DEBUG_STEP_INSTRUCTION, "debugger", |ide, _| {
        ide.debug_step_instruction(ide_debug::InstructionStep::Over)
    }),
    (ids::REMOVE_ALL_BREAKPOINTS, "breakpoints", |ide, _| {
        ide.clear_breakpoints()
    }),
    (ids::CANCEL_ARTIFACTS, "artifacts", |ide, _| {
        if ide.cancel_artifacts() {
            Ok(())
        } else {
            Err("nothing is being inspected".into())
        }
    }),
    (ids::TEST_RUN_ALL, "test_explorer", |ide, _| {
        each_test_project(ide, |ide, project| {
            ide.run_tests(project, TestSelection::All)
        })
    }),
    (ids::TEST_RERUN_FAILED, "test_explorer", |ide, _| {
        let failing: Vec<String> = ide
            .test_projects()
            .into_iter()
            .filter(|p| !ide.test_explorer.failing(&p.id).is_empty())
            .map(|p| p.id)
            .collect();
        if failing.is_empty() {
            return Err("no test failed in the latest results".into());
        }
        for project in failing {
            ide.rerun_failed_tests(&project)?;
        }
        Ok(())
    }),
    (ids::TEST_DISCOVER, "test_explorer", |ide, _| {
        each_test_project(ide, |ide, project| ide.list_tests(project))
    }),
    (ids::TEST_CANCEL, "test_explorer", |ide, _| {
        let running: Vec<_> = ide
            .test_runs()
            .into_iter()
            .filter(|r| r.state == crate::test_explorer::TestRunState::Running)
            .map(|r| r.id)
            .collect();
        if running.is_empty() {
            return Err("no test is running".into());
        }
        for run in running {
            ide.cancel_test_run(run);
        }
        Ok(())
    }),
    (ids::TEST_RUN_WITH_COVERAGE, "coverage", |ide, _| {
        each_test_project(ide, |ide, project| {
            ide.run_tests_with_coverage(project, TestSelection::All)
        })
    }),
    (ids::TEST_CLEAR_COVERAGE, "coverage", |ide, _| {
        if ide.coverage_runs().is_empty() {
            return Err("there is no coverage to clear".into());
        }
        ide.clear_coverage();
        Ok(())
    }),
    (ids::SHOW_ARCHITECTURE, "architecture", |ide, _| {
        if !ide.architecture_on() {
            return Err("Sorite Architecture is off. Switch it on in Extensions.".into());
        }
        if ide.roots().is_empty() {
            return Err("Open a folder first".into());
        }
        if !matches!(ide.projects(), crate::ProjectsState::Ready(_)) {
            ide.request_projects()
                .map_err(|_| "Project discovery is busy".to_owned())?;
        }
        Ok(())
    }),
    (ids::CHECK_BOUNDARIES, "architecture", |ide, _| {
        ide.check_boundaries()
    }),
    (ids::CHANGE_IMPACT, "change_impact", |ide, _| {
        ide.request_change_impact(crate::change_impact::ImpactSource::WorkingChanges)
    }),
    (ids::REFACTORING_IMPACT, "change_impact", |ide, _| {
        ide.request_change_impact(crate::change_impact::ImpactSource::Refactoring)
    }),
    (ids::CANCEL_CHANGE_IMPACT, "change_impact", |ide, _| {
        if !matches!(
            ide.change_impact().map(|v| &v.state),
            Some(crate::change_impact::ImpactState::Computing)
        ) {
            return Err("no impact analysis is running".into());
        }
        ide.cancel_change_impact();
        Ok(())
    }),
    (ids::TEST_FIND_AFFECTED, "test_explorer", |ide, _| {
        ide.request_affected_tests_for_changes()
    }),
    (ids::TEST_RUN_AFFECTED, "test_explorer", |ide, _| {
        ide.run_affected_tests().map(|_| ())
    }),
    (ids::TEST_CLEAR_HISTORY, "test_explorer", |ide, _| {
        ide.clear_test_history();
        Ok(())
    }),
    (ids::TEST_TOGGLE_CONTINUOUS, "test_explorer", |ide, _| {
        let on = ide.settings().tests.continuous;
        ide.set_continuous_tests(!on);
        Ok(())
    }),
    (ids::TOGGLE_POWER_SAVE, "indexing", |ide, _| {
        let on = ide.power_save();
        ide.set_power_save(!on);
        Ok(())
    }),
    (ids::ANALYZE_WORKSPACE, "workspace_analysis", |ide, _| {
        ide.start_workspace_analysis(crate::workspace_analysis::AnalysisScope::All)
            .map(drop)
    }),
    (ids::ANALYZE_CHANGED, "workspace_analysis", |ide, _| {
        ide.start_workspace_analysis(crate::workspace_analysis::AnalysisScope::Changed)
            .map(drop)
    }),
    (
        ids::FIND_UNUSED_DECLARATIONS,
        "workspace_analysis",
        |ide, _| ide.start_unused_declaration_scan(),
    ),
    (ids::CANCEL_ANALYSIS, "workspace_analysis", |ide, _| {
        ide.cancel_workspace_analysis();
        Ok(())
    }),
    (ids::PAUSE_INDEXING, "indexing", |ide, _| {
        let paused = ide.indexing_paused();
        ide.set_indexing_paused(!paused);
        Ok(())
    }),
    (ids::TEST_PAUSE_CONTINUOUS, "test_explorer", |ide, _| {
        use crate::test_explorer::ContinuousState;
        match ide.continuous_tests().state {
            ContinuousState::Off => Err("continuous testing is off".into()),
            ContinuousState::Paused => {
                ide.set_continuous_tests_paused(false);
                Ok(())
            }
            _ => {
                ide.set_continuous_tests_paused(true);
                Ok(())
            }
        }
    }),
    (ids::DEPENDENCIES_REFRESH, "dependencies", |ide, _| {
        each_dependency_project(ide, |ide, project| ide.request_dependencies(project))
    }),
    (ids::DEPENDENCIES_RESOLVE, "dependencies", |ide, _| {
        each_dependency_project(ide, |ide, project| ide.resolve_dependencies(project))
    }),
    (ids::PROJECT_SHOW_FRAMEWORKS, "frameworks", |ide, c| {
        let path = c
            .active
            .and_then(|d| ide.document(d))
            .map(|d| d.path.clone())
            .ok_or("Open a file of the project first")?;
        let project = ide
            .framework_project_of(&path)
            .ok_or("The current file belongs to no project")?;
        ide.request_framework_facts(&project)
    }),
    (ids::PROJECT_EVALUATE_MODEL, "project_model", |ide, c| {
        let path = c
            .active
            .and_then(|d| ide.document(d))
            .map(|d| d.path.clone());
        let project = ide
            .project_to_evaluate(path.as_deref())
            .ok_or("no project here can be evaluated: its provider has static facts only")?;
        ide.evaluate_project(&project)
    }),
    (ids::DEPENDENCIES_CANCEL, "dependencies", |ide, _| {
        let running: Vec<String> = ide
            .dependency_projects()
            .into_iter()
            .filter(|p| p.resolve == crate::dependencies::ResolveState::Running)
            .map(|p| p.id)
            .collect();
        if running.is_empty() {
            return Err("no dependency resolution is running".into());
        }
        for project in running {
            ide.cancel_dependency_resolution(&project);
        }
        Ok(())
    }),
    (ids::DEPENDENCIES_COUNTERPART, "dependencies", |ide, c| {
        ide.go_to_dependency_counterpart(need(c)?)
    }),
    (ids::PACKAGES_OUTDATED, "dependencies", |ide, _| {
        plan_for_each_project(ide, PackageRequest::Outdated)
    }),
    (ids::PACKAGES_AUDIT, "dependencies", |ide, _| {
        plan_for_each_project(ide, PackageRequest::Audit)
    }),
    (ids::PACKAGES_UNUSED, "dependencies", |ide, _| {
        plan_for_each_project(ide, PackageRequest::Unused)
    }),
    (ids::PACKAGES_RESTORE, "dependencies", |ide, _| {
        plan_for_each_project(ide, PackageRequest::Restore)
    }),
    (ids::PACKAGES_CANCEL, "dependencies", |ide, _| {
        let running: Vec<u64> = ide
            .package_runs()
            .into_iter()
            .filter(|r| r.state == crate::package_ops::PackageRunState::Running)
            .map(|r| r.id)
            .collect();
        if running.is_empty() {
            return Err("no package operation is running".into());
        }
        for run in running {
            ide.cancel_package_operation(run);
        }
        Ok(())
    }),
    (ids::PROFILE_SELECTED, "profiling", |ide, _| {
        let id = ide
            .selected_run_configuration()
            .map(|e| e.config.id.clone())
            .ok_or("no run configuration is selected")?;
        ide.profile_run_configuration(&id).map(|_| ())
    }),
    (ids::PROFILE_STOP, "profiling", |ide, _| {
        let running: Vec<_> = ide
            .performance_profiles()
            .into_iter()
            .filter(|p| p.state == crate::profiling::ProfileState::Running)
            .map(|p| p.id)
            .collect();
        if running.is_empty() {
            return Err("nothing is being profiled".into());
        }
        for id in running {
            ide.stop_profile(id)?;
        }
        Ok(())
    }),
    (ids::TEST_RUN_AT_CURSOR, "test_explorer", |ide, c| {
        let (project, item) = test_at_cursor(ide, need(c)?)?;
        ide.run_tests(&project, TestSelection::Items(vec![item]))
            .map(|_| ())
    }),
    (ids::TEST_RUN_SUBJECT, "test_explorer", |ide, c| {
        let (project, selection) = test_subject(ide, c)?;
        ide.run_tests(&project, selection).map(|_| ())
    }),
    (ids::TEST_DEBUG_SUBJECT, "test_explorer", |ide, c| {
        let (project, selection) = test_subject(ide, c)?;
        ide.debug_tests(&project, selection).map(|_| ())
    }),
    (ids::TEST_COVER_SUBJECT, "test_explorer", |ide, c| {
        let (project, selection) = test_subject(ide, c)?;
        ide.run_tests_with_coverage(&project, selection).map(|_| ())
    }),
    (ids::TEST_DEBUG_AT_CURSOR, "test_explorer", |ide, c| {
        let (project, item) = test_at_cursor(ide, need(c)?)?;
        ide.debug_tests(&project, TestSelection::Items(vec![item]))
            .map(|_| ())
    }),
    (ids::SAVE, "documents", save),
    (ids::SAVE_ALL, "documents", save_all),
    (ids::UNDO, "documents", |ide, c| {
        ide.undo(need(c)?);
        Ok(())
    }),
    (ids::REDO, "documents", |ide, c| {
        ide.redo(need(c)?);
        Ok(())
    }),
    (ids::SELECT_ALL, "documents", |ide, c| {
        ide.select_all(need(c)?);
        Ok(())
    }),
    (ids::EXPAND_SELECTION, "semantics", |ide, c| {
        ide.expand_selection(need(c)?)
    }),
    (ids::SHRINK_SELECTION, "semantics", |ide, c| {
        ide.shrink_selection(need(c)?)
    }),
    (ids::TOGGLE_THEME, "presentation", |ide, _| {
        ide.toggle_theme();
        Ok(())
    }),
    (ids::TRUST_WORKSPACE, "trust", |ide, _| {
        ide.set_workspace_trust(true)
    }),
    (ids::RESTRICT_WORKSPACE, "trust", |ide, _| {
        ide.set_workspace_trust(false)
    }),
    (ids::ALLOW_SHARING, "trust", |ide, _| {
        ide.set_workspace_sharing(true)
    }),
    (ids::DENY_SHARING, "trust", |ide, _| {
        ide.set_workspace_sharing(false)
    }),
    (ids::TRIGGER_SUGGEST, "semantics", |ide, c| {
        ide.request_completion(
            need(c)?,
            ide_languages::lsp::semantic::CompletionTrigger::Invoked,
        )
    }),
    (ids::SIGNATURE_HELP, "semantics", |ide, c| {
        ide.request_signature_help(need(c)?, None, false)
    }),
    (ids::SHOW_HOVER, "semantics", show_hover),
    (ids::GOTO_DEFINITION, "semantics", |ide, c| {
        ide.goto_definition(need(c)?)
    }),
    (ids::FIND_REFERENCES, "semantics", |ide, c| {
        ide.find_references(need(c)?)
    }),
    (ids::GOTO_IMPLEMENTATIONS, "semantics", |ide, c| {
        ide.go_to_implementations(need(c)?)
    }),
    (ids::INCOMING_CALLS, "semantics", hierarchy),
    (ids::OUTGOING_CALLS, "semantics", hierarchy),
    (ids::SUPERTYPES, "semantics", hierarchy),
    (ids::SUBTYPES, "semantics", hierarchy),
    (ids::GO_TO_TEST, "semantics", |ide, c| {
        ide.go_to_test_or_source(need(c)?)
    }),
    (ids::RELATED_SYMBOLS, "semantics", |ide, c| {
        ide.show_related_symbols(need(c)?)
    }),
    (ids::EXPAND_MACRO, "semantics", |ide, c| {
        ide.expand_macro(need(c)?)
    }),
    (ids::INSPECT_QUERIES, "semantics", |ide, c| {
        ide.inspect_queries(need(c)?)
    }),
    (ids::SWITCH_SOURCE_HEADER, "semantics", |ide, c| {
        ide.switch_source_header(need(c)?)
    }),
    (ids::SHOW_INCLUDES, "semantics", |ide, c| {
        ide.show_includes(need(c)?)
    }),
    (ids::CROSS_LANGUAGE, "semantics", |ide, c| {
        ide.cross_language_relations(need(c)?)
    }),
    (ids::RENAME_SYMBOL, "semantics", |ide, c| {
        ide.prepare_rename(need(c)?)
    }),
    (ids::FORMAT_DOCUMENT, "semantics", |ide, c| {
        ide.format_document(need(c)?)
    }),
    (ids::FORMAT_SELECTION, "semantics", format_selection),
    (ids::FORMAT_EMBEDDED, "semantics", |ide, c| {
        let id = need(c)?;
        let caret = ide
            .document(id)
            .ok_or("open a document first")?
            .selection
            .head;
        ide.format_embedded_region(id, caret)
    }),
    (ids::QUICK_FIX, "semantics", |ide, c| {
        ide.request_code_actions(need(c)?)
    }),
    (ids::REFACTOR, "semantics", code_actions),
    (ids::EXTRACT, "semantics", code_actions),
    (ids::MOVE_SYMBOL, "semantics", code_actions),
    (ids::ORGANIZE_IMPORTS, "semantics", code_actions),
    (ids::REMOVE_UNUSED_IMPORTS, "semantics", code_actions),
    (ids::FIX_ALL, "semantics", code_actions),
    (ids::APPLY_SAFE_FIXES, "semantics", code_actions),
    (ids::EXTRACT_VARIABLE, "semantics", refactor_op),
    (ids::EXTRACT_CONSTANT, "semantics", refactor_op),
    (ids::EXTRACT_FUNCTION, "semantics", refactor_op),
    (ids::EXTRACT_TYPE, "semantics", refactor_op),
    (ids::INTRODUCE_PARAMETER, "semantics", refactor_op),
    (ids::INLINE, "semantics", refactor_op),
    (ids::CHANGE_SIGNATURE, "semantics", refactor_op),
    (ids::SAFE_DELETE, "semantics", refactor_op),
    (ids::CONVERT, "semantics", refactor_op),
    (ids::RESTART_SERVERS, "languages", |ide, _| {
        ide.restart_language_services();
        Ok(())
    }),
];

/// The native handler of built-in `id`, if the core carries it out.
pub(crate) fn native(id: &str) -> Option<NativeHandler> {
    NATIVE
        .iter()
        .find(|(native, _, _)| *native == id)
        .map(|&(_, owner, run)| NativeHandler { owner, run })
}

fn workflow(ide: &mut Ide, call: &NativeCall<'_>, id: &str) -> Result<(), String> {
    let active = call.active;
    ide.with_ai(|ai, ide| ai.run_workflow(ide, active, id))
        .map(|_| ())
}

fn need(call: &NativeCall<'_>) -> Result<DocumentId, String> {
    call.active
        .ok_or_else(|| "open a document first".to_owned())
}

fn save(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    ide.save(need(call)?).map_err(|e| e.to_string())
}

fn save_all(ide: &mut Ide, _: &NativeCall<'_>) -> Result<(), String> {
    let errors = ide.save_all();
    if errors.is_empty() {
        return Ok(());
    }
    Err(errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn show_hover(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    let id = need(call)?;
    let head = ide.document(id).map_or(0, |d| d.selection.head);
    ide.request_hover(id, head)
}

fn format_selection(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    let id = need(call)?;
    let sel = ide.document(id).ok_or("open a document first")?.selection;
    ide.format_range(id, sel.start()..sel.end())
}

fn hierarchy(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    use semantics::Hierarchy as H;
    let kind = match call.id {
        ids::INCOMING_CALLS => H::IncomingCalls,
        ids::OUTGOING_CALLS => H::OutgoingCalls,
        ids::SUPERTYPES => H::Supertypes,
        _ => H::Subtypes,
    };
    ide.show_hierarchy(need(call)?, kind)
}

fn code_actions(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    use semantics::ActionScope as S;
    let scope = match call.id {
        ids::REFACTOR => S::Refactor,
        ids::EXTRACT => S::Extract,
        ids::MOVE_SYMBOL => S::Move,
        ids::ORGANIZE_IMPORTS => S::OrganizeImports,
        ids::REMOVE_UNUSED_IMPORTS => S::RemoveUnusedImports,
        ids::APPLY_SAFE_FIXES => S::SafeFixes,
        _ => S::FixAll,
    };
    ide.request_code_actions_in(need(call)?, scope)
}

/// One operation of the refactoring catalogue (P4-014).
fn refactor_op(ide: &mut Ide, call: &NativeCall<'_>) -> Result<(), String> {
    ide.refactor(
        need(call)?,
        crate::commands::refactor_op_of(call.id).ok_or("not a refactoring")?,
    )
}

/// Run or debug the selected configuration.
/// Start `start` for every project with a tests provider; fails only
/// when none started.
fn each_test_project<T>(
    ide: &mut Ide,
    start: impl Fn(&mut Ide, &str) -> Result<T, String>,
) -> Result<(), String> {
    let projects = ide.test_projects();
    if projects.is_empty() {
        return Err("no project has a test provider".into());
    }
    let mut first_error = None;
    let mut started = false;
    for project in projects {
        match start(ide, &project.id) {
            Ok(_) => started = true,
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    match (started, first_error) {
        (false, Some(e)) => Err(e),
        _ => Ok(()),
    }
}

/// The test or suite declared on the cursor's line, else the nearest one
/// declared above it (the test the cursor is in).
/// Run `step` for every project with a dependencies provider; the first
/// error stops it.
fn each_dependency_project(
    ide: &mut Ide,
    mut step: impl FnMut(&mut Ide, &str) -> Result<(), String>,
) -> Result<(), String> {
    let projects: Vec<String> = ide
        .dependency_projects()
        .into_iter()
        .map(|p| p.id)
        .collect();
    if projects.is_empty() {
        return Err("no project has a dependencies provider".into());
    }
    for project in projects {
        step(ide, &project)?;
    }
    Ok(())
}

/// Plan `request` for every project with a dependencies provider. The
/// plans wait for the person's review and consent; a project whose
/// ecosystem has no tool for it is skipped, and when none has one the
/// reasons are the error.
fn plan_for_each_project(ide: &mut Ide, request: PackageRequest) -> Result<(), String> {
    let mut planned = 0;
    let mut refused = Vec::new();
    each_dependency_project(ide, |ide, project| {
        match ide.plan_package_operation(project, request.clone()) {
            Ok(_) => planned += 1,
            Err(why) => refused.push(why),
        }
        Ok(())
    })?;
    if planned == 0 {
        return Err(refused.join("; "));
    }
    Ok(())
}

pub(crate) fn test_at_cursor(
    ide: &Ide,
    doc: DocumentId,
) -> Result<(String, ide_languages::testing::TestRef), String> {
    let document = ide.document(doc).ok_or("open a document first")?;
    let line = document
        .text
        .char_to_line(document.selection.head.min(document.text.len_chars()));
    let line = u32::try_from(line).unwrap_or(u32::MAX);
    let mut marks = ide.test_marks(doc);
    // Later lines first; on one line a test before its suite.
    marks.sort_by_key(|m| {
        (
            std::cmp::Reverse(m.line),
            m.kind != ide_languages::testing::TestKind::Test,
        )
    });
    let mark = marks
        .into_iter()
        .find(|m| m.line <= line)
        .ok_or("no test is declared at or above the cursor")?;
    let item = match mark.kind {
        ide_languages::testing::TestKind::Test => ide_languages::testing::TestRef::test(mark.id),
        _ => ide_languages::testing::TestRef::suite(mark.id),
    };
    Ok((mark.project, item))
}

fn start_selected(ide: &mut Ide, mode: crate::run_sessions::RunMode) -> Result<(), String> {
    let id = ide
        .selected_run_configuration()
        .map(|e| e.config.id.clone())
        .ok_or("no run configuration; add one first")?;
    ide.start_run_configuration(&id, mode).map(|_| ())
}

/// What a test subject runs: a whole project, a suite or one test.
fn test_subject(ide: &Ide, c: &NativeCall<'_>) -> Result<(String, TestSelection), String> {
    let Some(crate::subjects::Subject::Test { project, test }) = c.subject else {
        return Err("run it from a test's menu".into());
    };
    if test.is_empty() {
        return Ok((project.clone(), TestSelection::All));
    }
    let suite = ide
        .test_node(project, test)
        .is_some_and(|n| n.item.kind == ide_languages::testing::TestKind::Suite);
    let item = if suite {
        ide_languages::testing::TestRef::suite(test.clone())
    } else {
        ide_languages::testing::TestRef::test(test.clone())
    };
    Ok((project.clone(), TestSelection::Items(vec![item])))
}
