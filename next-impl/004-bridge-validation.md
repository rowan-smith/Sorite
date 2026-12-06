# 004 — Bridge correctness and feasibility assessment
Depends: 003. Skills: testing, concurrency-testing, security, performance, cross-platform-testing.
Validate against the real core in the real WebView: rapid edits, delayed acknowledgements, revision conflicts, pending edits during save, frontend reload, backend-originated edits (undo, reload, proposals), Unicode (astral, combining, CRLF/BOM, lone CR), IME where testable, resource bounds, workspace trust, malformed requests. Measure egui and the candidate with the same workloads in the same environment, whole process tree including WebView processes.
Deliver: written recommendation (viability, complexity, performance, security, licensing, risks, alternatives, proceed/revise/retain egui) and STOP for approval.
