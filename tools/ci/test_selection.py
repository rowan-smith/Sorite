"""Tests for the CI selection rules. Run: python3 -m unittest discover -s tools/ci"""

import tempfile
import textwrap
import unittest
from pathlib import Path

import selection as ci

WS = ci.load_workspace()
EVERY = sorted(WS)
# Plans also include the packages whose tests scan every crate.
TEXT_DEPENDANTS = ["ide-agent-product", "ide-core", "ide-data-tools", "ide-editor-decorations", "ide-fonts", "ide-languages", "ide-schemas", "ide-services", "ide-text", "ide-toolchains", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"]
AI_DEPENDANTS = ["ide-agent-product", "ide-ai", "ide-core", "ide-services", "ide-toolchains", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"]


def plan(event, changed, **kw):
    return ci.plan(event, changed=changed, packages=WS, **kw)


class Events(unittest.TestCase):
    def test_branch_push_is_fast_and_affected_only(self):
        p = plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/feature")
        self.assertEqual(p["tier"], "fast")
        self.assertEqual(p["packages"].split(), TEXT_DEPENDANTS)
        self.assertFalse(p["desktop_smoke"] or p["other_os"] or p["dependencies"])

    def test_repository_scans_run_with_any_rust_change(self):
        p = plan("push", ["crates/ide-contracts/src/lib.rs"], ref="refs/heads/feature")
        self.assertIn("ide-toolchains", p["packages"].split())
        p = plan("push", ["docs/docs/index.md"], ref="refs/heads/feature")
        self.assertEqual(p["packages"], "")

    def test_draft_pull_request_relies_on_branch_push(self):
        p = plan("pull_request", ["crates/ide-text/src/lib.rs"], draft=True)
        self.assertEqual(p["tier"], "none")
        self.assertFalse(p["rust"])
        self.assertIn("draft", p["reason"])

    def test_draft_from_fork_gets_fast_validation(self):
        p = plan("pull_request", ["crates/ide-text/src/lib.rs"], draft=True, fork=True)
        self.assertEqual(p["tier"], "fast")

    def test_ready_pull_request_is_deep_with_smoke_os_matrix_and_audit(self):
        p = plan("pull_request", ["crates/ide-ai/src/lib.rs"])
        self.assertEqual(p["tier"], "deep")
        # ide-core hosts AI (ADR 0008), so its dependants are affected too.
        self.assertEqual(p["packages"].split(), AI_DEPENDANTS)
        self.assertTrue(p["desktop_smoke"] and p["other_os"] and p["dependencies"])
        self.assertFalse(p["other_os_tests"])
        self.assertFalse(p["docs"], "the docs workflow builds docs on pull requests")

    def test_merge_queue_is_deep(self):
        self.assertEqual(plan("merge_group", ["crates/ide-ai/src/lib.rs"])["tier"], "deep")

    def test_main_push_is_affected_smoke(self):
        p = plan("push", ["apps/desktop/src/app.rs"], ref="refs/heads/main")
        self.assertEqual(p["tier"], "main")
        self.assertEqual(p["packages"], "ide-toolchains sorite-desktop")
        self.assertTrue(p["desktop_smoke"])
        self.assertFalse(p["other_os"])
        self.assertFalse(plan("push", ["docs/a.md"], ref="refs/heads/main")["docs"], "docs.yml publishes main")

    def test_schedule_is_extended_and_everything(self):
        p = plan("schedule", None)
        self.assertEqual(p["tier"], "extended")
        self.assertEqual(p["packages"].split(), EVERY)
        self.assertTrue(p["other_os_tests"] and p["real_toolchains"] and p["docs"])

    def test_manual_run_uses_requested_tier_on_everything(self):
        p = plan("workflow_dispatch", None, requested_tier="extended")
        self.assertEqual((p["tier"], p["packages"].split()), ("extended", EVERY))
        self.assertEqual(plan("workflow_dispatch", None)["tier"], "deep")
        with self.assertRaises(ci.PlanError):
            plan("workflow_dispatch", None, requested_tier="none")

    def test_unknown_event_is_refused(self):
        with self.assertRaises(ci.PlanError):
            plan("issue_comment", [])


class Impact(unittest.TestCase):
    def test_shared_dependency_change_tests_everything_and_audits(self):
        for path in ["Cargo.lock", "Cargo.toml", "rust-toolchain.toml", "deny.toml"]:
            p = plan("push", [path], ref="refs/heads/x")
            self.assertEqual(p["packages"].split(), EVERY, path)
            self.assertTrue(p["dependencies"], path)

    def test_member_manifest_change_audits_dependencies(self):
        p = plan("push", ["crates/ide-ai/Cargo.toml"], ref="refs/heads/x")
        self.assertTrue(p["dependencies"])
        # ide-core hosts AI (ADR 0008), so its dependants are affected too.
        self.assertEqual(p["packages"].split(), AI_DEPENDANTS)

    def test_workflow_or_selector_change_tests_everything(self):
        for path in [".github/workflows/ci.yml", "tools/ci/selection.py", "extensions/x/a.toml", "new-top-level.rs"]:
            self.assertEqual(plan("push", [path], ref="refs/heads/x")["packages"].split(), EVERY, path)

    def test_unknown_range_tests_everything(self):
        p = plan("push", None, ref="refs/heads/x")
        self.assertEqual(p["packages"].split(), EVERY)
        self.assertIn("unknown", p["reason"])

    def test_docs_only_builds_docs_and_no_rust(self):
        p = plan("push", ["docs/docs/vision.md"], ref="refs/heads/x")
        self.assertFalse(p["rust"])
        self.assertTrue(p["docs"])

    def test_docs_tooling_builds_docs_and_no_rust(self):
        p = plan("push", ["tools/docs/language_matrix.py"], ref="refs/heads/x")
        self.assertFalse(p["rust"])
        self.assertTrue(p["docs"])

    def test_inert_files_select_nothing(self):
        p = plan("push", ["README.md", "next-impl/007-x.md", ".skills/a/SKILL.md"], ref="refs/heads/x")
        self.assertFalse(p["rust"] or p["docs"] or p["dependencies"])

    def test_web_candidate_alone_selects_only_the_web_job(self):
        p = plan("push", ["apps/desktop-web/src/main.tsx", "apps/desktop-web/src-tauri/Cargo.lock"],
                 ref="refs/heads/x")
        self.assertTrue(p["web"])
        self.assertFalse(p["rust"], "the separate workspace does not widen the Rust jobs")
        self.assertFalse(p["dependencies"])

    def test_preview_host_changes_select_its_job(self):
        p = plan("push", ["apps/preview-host/src/linux.rs"], ref="refs/heads/x")
        self.assertTrue(p["preview_host"])
        self.assertFalse(p["rust"], "a separate package does not widen the Rust jobs")
        self.assertFalse(p["web"])
        self.assertIn("Preview host (Linux)", p["required_jobs"])
        p = plan("push", ["crates/ide-preview-channel/src/lib.rs"], ref="refs/heads/x")
        self.assertTrue(p["preview_host"] and p["rust"])
        p = plan("push", ["apps/desktop-web/vendor/wry/src/lib.rs"], ref="refs/heads/x")
        self.assertTrue(p["preview_host"] and p["web"], "the patched Wry is shared")
        self.assertFalse(plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/x")["preview_host"])

    def test_extension_host_changes_select_its_jobs_on_every_system(self):
        p = plan("push", ["apps/extension-host/src/system.rs"], ref="refs/heads/x")
        self.assertTrue(p["extension_host"])
        self.assertFalse(p["rust"] or p["dependencies"], "a separate package does not widen the Rust jobs")
        for system in ("ubuntu-24.04", "windows-latest", "macos-latest"):
            self.assertIn(f"Extension host ({system})", p["required_jobs"])
        self.assertTrue(plan("push", ["apps/extension-host/Cargo.lock"], ref="refs/heads/x")["dependencies"])
        # What starts and ends it is in the workspace.
        for path in ("crates/ide-extension-channel/src/lib.rs", "crates/ide-process/src/lib.rs"):
            p = plan("push", [path], ref="refs/heads/x")
            self.assertTrue(p["extension_host"] and p["rust"], path)
        self.assertFalse(plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/x")["extension_host"])

    def test_process_containment_changes_select_the_kernel_cgroup_job(self):
        p = plan("push", ["crates/ide-process/src/contained/cgroup.rs"], ref="refs/heads/x")
        self.assertTrue(p["kernel_cgroup"])
        self.assertIn("Kernel cgroup limits (Linux, systemd)", p["required_jobs"])
        self.assertFalse(plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/x")["kernel_cgroup"])

    def test_shared_structure_vectors_select_the_candidate_and_their_crate(self):
        p = plan("push", ["crates/ide-workbench/tests/data/structure-vectors.json"], ref="refs/heads/x")
        self.assertTrue(p["web"])
        self.assertIn("ide-workbench", p["packages"])

    def test_core_change_revalidates_web_candidate(self):
        self.assertTrue(plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/x")["web"])
        self.assertTrue(plan("push", ["crates/ide-ai/src/lib.rs"], ref="refs/heads/x")["web"],
                        "ide-core depends on ide-ai")
        self.assertFalse(plan("push", ["apps/desktop/src/app.rs"], ref="refs/heads/x")["web"])
        self.assertFalse(plan("push", ["docs/docs/a.md"], ref="refs/heads/x")["web"])

    def test_code_and_docs_together_still_test_code(self):
        p = plan("pull_request", ["docs/docs/a.md", "crates/ide-process/src/lib.rs"])
        self.assertIn("ide-process", p["packages"].split())
        self.assertIn("ide-core", p["packages"].split(), "transitive dependant")

    def test_transitive_dependants(self):
        self.assertEqual(sorted(ci.dependants(WS, {"ide-process"})),
                         ["ide-agent-product", "ide-ai", "ide-core", "ide-debug", "ide-extension-worker", "ide-http", "ide-lang-cpp", "ide-lang-dotnet",
                          "ide-lang-java", "ide-lang-javascript", "ide-lang-python", "ide-lang-rust", "ide-languages", "ide-process",
                          "ide-remote", "ide-schemas", "ide-services", "ide-terminal", "ide-toolchains", "ide-vcs", "ide-vcs-git", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        self.assertEqual(sorted(ci.dependants(WS, {"sorite-perf"})), ["sorite-perf"])
        # The shared contract crate is a leaf under most of the workspace.
        self.assertEqual(sorted(ci.dependants(WS, {"ide-contracts"})),
                         ["ide-agent-product", "ide-ai", "ide-architecture", "ide-artifacts", "ide-artifacts-native", "ide-contracts", "ide-core", "ide-data-tools", "ide-debug",
                          "ide-editor-decorations", "ide-extension-worker", "ide-extensions", "ide-fonts", "ide-generated-code", "ide-hosting", "ide-hosting-github", "ide-hosting-gitlab", "ide-http", "ide-images", "ide-injection", "ide-lang-container-files", "ide-lang-cpp", "ide-lang-dotnet", "ide-lang-gherkin", "ide-lang-java", "ide-lang-javascript", "ide-lang-python", "ide-lang-regex", "ide-lang-rust", "ide-lang-sql",
                          "ide-language-api", "ide-languages", "ide-openapi", "ide-process", "ide-remote", "ide-scaffolding", "ide-schemas", "ide-services", "ide-svc-docker", "ide-terminal",
                          "ide-text", "ide-toolchains", "ide-vcs", "ide-vcs-git", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        # The language provider contract sits under the language registry.
        self.assertEqual(sorted(ci.dependants(WS, {"ide-language-api"})),
                         ["ide-agent-product", "ide-core", "ide-injection", "ide-lang-container-files", "ide-lang-cpp", "ide-lang-dotnet", "ide-lang-gherkin",
                          "ide-lang-java", "ide-lang-javascript", "ide-lang-python", "ide-lang-regex", "ide-lang-rust", "ide-lang-sql",
                          "ide-language-api", "ide-languages", "ide-scaffolding", "ide-schemas", "ide-services", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        # The artifact contract sits under the .NET, Java, JavaScript, Python and
        # SQL modules (their inspectors and listings), the native inspector, the
        # registry and the core.
        self.assertEqual(sorted(ci.dependants(WS, {"ide-artifacts"})),
                         ["ide-agent-product", "ide-artifacts", "ide-artifacts-native", "ide-core", "ide-fonts", "ide-generated-code", "ide-images",
                          "ide-lang-dotnet", "ide-lang-java", "ide-lang-javascript", "ide-lang-python",
                          "ide-lang-sql", "ide-languages", "ide-schemas", "ide-services", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        # The native inspector sits under the core only.
        self.assertEqual(sorted(ci.dependants(WS, {"ide-artifacts-native"})),
                         ["ide-agent-product", "ide-artifacts-native", "ide-core", "ide-services", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        # An ecosystem crate affects only the registry and what sits above it.
        self.assertEqual(sorted(ci.dependants(WS, {"ide-lang-rust"})),
                         ["ide-agent-product", "ide-core", "ide-lang-rust",
                          "ide-languages", "ide-schemas", "ide-services", "ide-workbench", "sorite-desktop", "sorite-perf", "sorite-workspace-host"])
        # The native editor view depends on no core crate (ADR 0044): a change
        # to it tests itself, the toolkit-free workbench model and the egui
        # application that hosts it (NF-003).
        self.assertEqual(sorted(ci.dependants(WS, {"ide-editor-view"})),
                         ["ide-editor-view", "ide-workbench", "sorite-desktop", "sorite-workspace-host"])
        self.assertFalse(plan("push", ["crates/ide-editor-view/src/view.rs"], ref="refs/heads/x")["web"],
                         "the WebView build does not use the native editor view")
        self.assertTrue(plan("push", ["crates/ide-contracts/src/lib.rs"], ref="refs/heads/x")["web"],
                        "ide-core depends on ide-contracts")

    def test_dev_dependencies_count(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "Cargo.toml").write_text(textwrap.dedent('''
                [workspace]
                members = ["a", "b"]
                [workspace.dependencies]
                a = { path = "a" }
            '''))
            for name, extra in [("a", ""), ("b", '[dev-dependencies]\na.workspace = true\n')]:
                (root / name / "src").mkdir(parents=True)
                (root / name / "Cargo.toml").write_text(f'[package]\nname = "{name}"\n{extra}')
            ws = ci.load_workspace(root)
            self.assertEqual(ci.dependants(ws, {"a"}), {"a", "b"})


class Required(unittest.TestCase):
    """The jobs `CI result` insists on (ADR 0064, UP-002)."""

    def test_rust_changes_lint_on_every_platform_in_every_tier(self):
        p = plan("push", ["crates/ide-text/src/lib.rs"], ref="refs/heads/feature")
        self.assertEqual(p["tier"], "fast")
        self.assertTrue(p["platform_lint"])
        self.assertFalse(p["other_os"])
        self.assertEqual(
            p["required_jobs"],
            ["Unsafe boundary check", "Rust (Linux)", "Rust (Linux, window)", "Rust (macos-latest)",
             "Rust (windows-latest, checks)", "WebView candidate (Linux)"],
        )

    def test_register_lint_tables_and_ci_tooling_select_platform_lints(self):
        for path in ["unsafe-exceptions.toml", "Cargo.toml", "crates/ide-sys/Cargo.toml",
                     "tools/ci/unsafe_check.py", ".github/workflows/ci.yml", ".github/CODEOWNERS"]:
            p = plan("push", [path], ref="refs/heads/x")
            self.assertTrue(p["platform_lint"], path)
            self.assertIn("Rust (windows-latest, checks)", p["required_jobs"], path)

    def test_the_boundary_check_is_always_required(self):
        for changed in (["docs/docs/vision.md"], ["README.md"], []):
            p = plan("push", changed, ref="refs/heads/x")
            self.assertEqual(p["required_jobs"][0], "Unsafe boundary check", changed)
        p = plan("pull_request", ["crates/ide-text/src/lib.rs"], draft=True)
        self.assertEqual(p["required_jobs"], ["Unsafe boundary check"])

    def test_docs_only_requires_no_rust_job(self):
        p = plan("push", ["docs/docs/vision.md"], ref="refs/heads/x")
        self.assertEqual(p["required_jobs"], ["Unsafe boundary check", "Documentation build"])

    def test_extended_requires_every_job_and_leg(self):
        p = plan("workflow_dispatch", None, requested_tier="extended")
        for job in ["Rust (Linux)", "Rust (macos-latest)", "Rust (windows-latest)",
                    "Rust (windows-latest, checks)", "Real toolchains (fuzz)", "Real toolchains (webview-acceptance)",
                    ".NET SDK 10.0 (opt-in tests)",
                    ".NET SDK 11.0 (opt-in tests)", "Licences and advisories", "Documentation build",
                    "WebView candidate (Linux)", "WebView candidate (macos-latest)",
                    "WebView candidate (windows-latest)", "Preview host (Linux)"]:
            self.assertIn(job, p["required_jobs"])

    def test_required_names_match_the_workflow(self):
        import re
        text = (ci.ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^    name: (.+)$", text, re.M)
        patterns = [
            re.compile("^" + "(.+)".join(re.escape(part) for part in re.split(r"\$\{\{ matrix\.\w+ \}\}", n)) + "$")
            for n in names
        ]
        every = ci.required_jobs({k: True for k in ("rust", "other_os", "platform_lint", "real_toolchains",
                                                     "dependencies", "docs", "web", "preview_host", "extension_host",
                                                     "kernel_cgroup")}
                                 | {"linux_parts": ci.linux_parts("fast", sorted(WS))})
        for job in every:
            matched = [p for p in patterns if p.match(job)]
            self.assertTrue(matched, f"{job!r} is not a job name in ci.yml")
            leg = matched[0].match(job).groups()
            for value in leg:
                self.assertIn(value, text, f"{value!r} is not a matrix value in ci.yml")

    def test_required_jobs_reach_the_github_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            ci.write_outputs({"required_jobs": ["A (b)", "C"]}, str(out))
            self.assertEqual(out.read_text(), 'required_jobs=["A (b)", "C"]\n')


LOCK_BASE = """
version = 4

[[package]]
name = "ide-text"
version = "0.1.0"
dependencies = ["smol"]

[[package]]
name = "ide-ai"
version = "0.1.0"
dependencies = ["serde"]

[[package]]
name = "smol"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aa"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bb"
"""


def reader(files):
    """A read(path, side) over {(path, side): text}."""
    return lambda path, side: files.get((path, side))


class Narrowing(unittest.TestCase):
    """Cargo.lock and test-tiers.toml select only what changed when both versions are known."""

    def lock_plan(self, head):
        files = {("Cargo.lock", "base"): LOCK_BASE, ("Cargo.lock", "head"): head}
        return ci.plan("push", "refs/heads/x", changed=["Cargo.lock"], packages=WS, read=reader(files))

    def test_lock_bump_selects_the_users_and_their_dependants(self):
        p = self.lock_plan(LOCK_BASE.replace('version = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "aa"',
                                             'version = "1.0.1"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "ab"'))
        # smol moved: ide-text uses it, and everything above ide-text follows.
        self.assertEqual(p["packages"].split(), TEXT_DEPENDANTS)
        self.assertTrue(p["dependencies"], "a lock change always audits")

    def test_transitive_lock_change_reaches_the_member(self):
        head = LOCK_BASE.replace('checksum = "bb"', 'checksum = "bb"\ndependencies = ["itoa"]') + (
            '\n[[package]]\nname = "itoa"\nversion = "1.0.0"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "cc"\n')
        self.assertEqual(self.lock_plan(head)["packages"].split(), AI_DEPENDANTS)

    def test_unchanged_graph_selects_no_package(self):
        p = self.lock_plan(LOCK_BASE + "\n")
        self.assertEqual(p["packages"], "")
        self.assertTrue(p["dependencies"])

    def test_lock_without_both_versions_tests_everything(self):
        for files in ({}, {("Cargo.lock", "head"): LOCK_BASE}, {("Cargo.lock", "base"): LOCK_BASE, ("Cargo.lock", "head"): "not toml ["}):
            p = ci.plan("push", "refs/heads/x", changed=["Cargo.lock"], packages=WS, read=reader(files))
            self.assertEqual(p["packages"].split(), EVERY, files)

    def tiers_plan(self, base, head):
        files = {("tools/ci/test-tiers.toml", "base"): base, ("tools/ci/test-tiers.toml", "head"): head}
        return ci.plan("push", "refs/heads/x", changed=["tools/ci/test-tiers.toml"], packages=WS, read=reader(files))

    def test_tier_entry_change_selects_that_package(self):
        p = self.tiers_plan('[fast]\nide-ai = ["a"]\nide-text = ["t"]\n', '[fast]\nide-ai = ["a", "b"]\nide-text = ["t"]\n')
        self.assertEqual(p["packages"].split(), AI_DEPENDANTS)

    def test_moving_a_target_between_tiers_selects_its_package(self):
        p = self.tiers_plan('[fast]\nide-ai = ["a", "b"]\n[deep]\n', '[fast]\nide-ai = ["a"]\n[deep]\nide-ai = ["b"]\n')
        self.assertEqual(p["packages"].split(), AI_DEPENDANTS)

    def test_other_tier_tables_or_unknown_packages_test_everything(self):
        for base, head in [('[fast]\n', '[fast]\n[slow]\nx = 1\n'), ('[fast]\n', '[fast]\nnot-a-package = ["a"]\n')]:
            self.assertEqual(self.tiers_plan(base, head)["packages"].split(), EVERY, head)

    def test_ci_tooling_unit_tests_select_no_package(self):
        p = plan("push", ["tools/ci/test_selection.py", "tools/ci/test_unsafe_check.py"], ref="refs/heads/x")
        self.assertEqual(p["packages"], "")
        # The tooling they test still selects everything.
        self.assertEqual(plan("push", ["tools/ci/unsafe_check.py"], ref="refs/heads/x")["packages"].split(), EVERY)

    def test_git_reader_reads_both_sides(self):
        read = ci.git_reader("HEAD~1", "HEAD")
        if read is None:
            self.skipTest("shallow clone without a parent commit")
        self.assertIsNotNone(read("Cargo.toml", "head"))
        self.assertIsNone(read("no/such/file", "head"))


class Ranges(unittest.TestCase):
    def test_new_branch_or_missing_commit_means_unknown(self):
        self.assertIsNone(ci.changed_files(ci.ZERO_SHA, "HEAD"))
        self.assertIsNone(ci.changed_files("", "HEAD"))
        self.assertIsNone(ci.changed_files("f" * 40, "HEAD"), "force-pushed away")

    def test_real_range_lists_files(self):
        files = ci.changed_files("HEAD~1", "HEAD")
        if files is None:
            self.skipTest("shallow clone without a parent commit")
        self.assertIsInstance(files, list)


class Room(unittest.TestCase):
    def test_programs_already_run_make_way_only_when_the_disk_is_filling(self):
        with tempfile.TemporaryDirectory() as folder:
            deps = Path(folder)
            names = ["suite-1", "suite-2.exe", "suite-2.pdb", "libcore-1.rlib", "macro-1.so", "suite-1.d"]
            for name in [*names, "small"]:
                with open(deps / name, "wb") as f:
                    f.truncate(1000 if name == "small" else 11_000_000)
            self.assertEqual(ci.make_room(deps, room=0), 0)
            self.assertEqual(ci.make_room(deps, room=1 << 62), 3)
            left = sorted(f.name for f in deps.iterdir())
            self.assertEqual(left, ["libcore-1.rlib", "macro-1.so", "small", "suite-1.d"])
            self.assertEqual(ci.make_room(deps / "missing", room=1 << 62), 0)


class Tiers(unittest.TestCase):
    def test_repository_targets_are_all_classified(self):
        tiers = ci.load_tiers(WS)
        for name, pkg in WS.items():
            self.assertEqual(sorted(tiers[name]["fast"] + tiers[name]["deep"]), pkg["tests"])

    def test_unclassified_target_is_refused(self):
        ws = {k: dict(v) for k, v in WS.items()}
        ws["ide-text"] = dict(ws["ide-text"], tests=ws["ide-text"]["tests"] + ["brand_new"])
        with self.assertRaisesRegex(ci.PlanError, "unclassified"):
            ci.load_tiers(ws)

    def test_fast_commands_are_unit_plus_fast_targets(self):
        cmds = ci.test_commands("fast", ["ide-core", "sorite-desktop"], WS)
        tiers = ci.load_tiers(WS)["ide-core"]
        core = next(c for c in cmds if "ide-core" in c)
        self.assertEqual(core[:7], ["cargo", "test", "--locked", "-p", "ide-core", "--lib", "--bins"])
        self.assertEqual(core[7:], [arg for t in tiers["fast"] for arg in ("--test", t)])
        self.assertIn("session", tiers["fast"])
        for deep in tiers["deep"]:
            self.assertNotIn(deep, core)
        desktop = next(c for c in cmds if "sorite-desktop" in c)
        self.assertNotIn("--lib", desktop, "binary-only package")

    def test_deep_runs_every_target(self):
        cmds = ci.test_commands("deep", ["ide-core", "ide-text"], WS)
        same = ["cargo", "test", "--locked", "-p", "ide-core", "-p", "ide-text"]
        self.assertTrue(all(c[:7] == same for c in cmds), "one set of packages, one set of features")
        kinds = [c[7:] for c in cmds]
        self.assertEqual(kinds[0], ["--lib", "--bins", "--examples"])
        self.assertEqual(kinds[-1], ["--doc"])
        ran = [a for k in kinds[1:-1] for a in k if a != "--test"]
        self.assertEqual(sorted(ran), sorted({*WS["ide-core"]["tests"], *WS["ide-text"]["tests"]}))
        self.assertEqual(len(kinds), 4)

    def test_deep_runs_programs_without_a_library(self):
        cmds = ci.test_commands("deep", ["sorite-desktop"], WS)
        self.assertEqual(cmds[0][5:8], ["--bins", "--examples", "--"])
        self.assertFalse(any("--doc" in c for c in cmds))

    def test_core_and_window_are_tested_in_two_jobs(self):
        every = sorted(WS)
        for tier in ("fast", "main", "deep", "extended"):
            parts = ci.linux_parts(tier, every)
            self.assertEqual([p["part"] for p in parts], ["core", "window"])
        tested = [name for p in parts for name in ci.part_of(p["part"], every)]
        self.assertEqual(sorted(tested), every, "each package is tested in one of them")
        self.assertTrue(ci.WINDOW <= set(WS), "a package is called otherwise")
        for tier, selected in (("extended", ["ide-core"]), ("fast", ["ide-core"]), ("fast", ["sorite-desktop"])):
            self.assertEqual(ci.linux_parts(tier, selected), [{"name": "Linux", "part": "all"}])
        self.assertEqual(ci.part_of("all", every), every)
        p = plan("push", ["Cargo.toml"], ref="refs/heads/x")
        for name in ("Rust (Linux)", "Rust (Linux, window)"):
            self.assertIn(name, p["required_jobs"])

    def test_other_systems_run_every_test_once(self):
        rest, *own = ci.workspace_commands()
        alone = [test for _, tests in ci.ALONE.values() for test in tests]
        self.assertEqual([a for i, a in enumerate(rest) if rest[i - 1] == "--skip"], alone)
        self.assertEqual([c[-1] for c in own], alone)
        text = (ci.ROOT / ".github/workflows/ci.yml").read_text("utf-8")
        self.assertIn("selection.py test-workspace", text)
        self.assertNotIn("run: cargo test --workspace", text)

    def test_the_two_halves_of_windows_are_the_whole_workspace(self):
        core, window = ci.workspace_flags("core"), ci.workspace_flags("window")
        left_out = {a for i, a in enumerate(core) if core[i - 1] == "--exclude"}
        named = {a for i, a in enumerate(window) if window[i - 1] == "-p"}
        self.assertEqual((core[0], left_out, named), ("--workspace", ci.WINDOW, ci.WINDOW))
        halves = [c for part in ("core", "window") for c in ci.workspace_commands(part)]
        alone = [test for _, tests in ci.ALONE.values() for test in tests]
        self.assertEqual([c[-1] for c in halves if "--exact" in c], alone)
        self.assertEqual([a for c in halves for i, a in enumerate(c) if c[i - 1] == "--skip"], alone)
        text = (ci.ROOT / ".github/workflows/ci.yml").read_text("utf-8")
        for part in ("all", "checks", "core", "window"):
            self.assertIn(f'"part":"{part}"', text)

    def test_a_real_build_in_a_window_runs_alone_and_is_never_lost(self):
        for name, (binary, tests) in ci.ALONE.items():
            for tier, count in (("fast", 1), ("deep", 1), ("extended", 1)):
                cmds = ci.test_commands(tier, [name, "ide-core"], WS)
                for test in tests:
                    runs = [c for c in cmds if c[-2:] == ["--exact", test]]
                    self.assertEqual(len(runs), count, tier)
                    self.assertEqual(runs[0][runs[0].index("--bin") + 1], binary)
                    rest = [c for c in cmds if "--bins" in c and name in c]
                    skipped = [[a for i, a in enumerate(c) if c[i - 1] == "--skip"] for c in rest]
                    self.assertTrue(all(s == tests for s in skipped))
                    packages = [a for a in rest[0][: rest[0].index("--bins")] if a != "--lib"]
                    self.assertEqual(packages, runs[0][: runs[0].index("--bin")])
            # A test that is renamed would run nowhere, and nothing would say so.
            source = "".join(p.read_text("utf-8") for p in (ci.ROOT / "apps/desktop/src").glob("ui_tests.rs"))
            for test in tests:
                self.assertIn(f"fn {test.rsplit('::', 1)[1]}()", source)
        without = ci.test_commands("deep", ["ide-core"], WS)
        self.assertFalse(any("--skip" in c for c in without))

    def test_extended_repeats_timing_sensitive_suites(self):
        cmds = ci.test_commands("extended", ["ide-languages"], WS)
        self.assertEqual(sum("lsp_lifecycle" in c for c in cmds), 5, "once with the rest, then four times")

    def test_nothing_selected_runs_nothing(self):
        self.assertEqual(ci.test_commands("fast", [], WS), [])
        self.assertEqual(ci.test_commands("none", ["ide-text"], WS), [])


if __name__ == "__main__":
    unittest.main()
