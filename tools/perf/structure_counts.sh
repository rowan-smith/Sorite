#!/bin/sh
# Phase 3A structural counts (PF-001). Run from the repository root.
echo "== workspace members and internal edges (cargo metadata)"
cargo metadata --format-version 1 --no-deps --locked | python3 -c '
import json,sys
m=json.load(sys.stdin); names={p["name"] for p in m["packages"]}
for p in sorted(m["packages"],key=lambda p:p["name"]):
    deps=sorted({d["name"] for d in p["dependencies"] if d["name"] in names and d.get("kind") is None})
    print(p["name"], "->", ", ".join(deps) or "-")
print("members:", len(names))'
echo "== Rust lines per crate (src only, wc -l)"
for d in crates/* apps/desktop apps/desktop-web/session-host apps/desktop-web/src-tauri tools/perf; do
  [ -d "$d/src" ] && printf "%s %s\n" "$d" "$(find $d/src -name '*.rs' | xargs cat | wc -l)"
done
echo "== ide-core modules (lines)"
find crates/ide-core/src -name '*.rs' | xargs wc -l | sort -rn | head -40
echo "== pub fn on Ide (impl Ide blocks in ide-core)"
python3 - <<'PY'
import re,pathlib
n=0
for f in pathlib.Path("crates/ide-core/src").rglob("*.rs"):
    s=f.read_text(); depth=None; i=0
    for m in re.finditer(r'(?m)^impl(?:<[^>]*>)? Ide \{', s):
        start=m.end(); d=1; j=start
        while d and j<len(s):
            c=s[j]; d+= (c=="{") - (c=="}"); j+=1
        n+=len(re.findall(r'(?m)^    pub fn ', s[start:j]))
print("pub fn on Ide:", n)
PY
echo "== bridge commands (src-tauri generate_handler entries)"
python3 - <<'PY'
import re
s=open("apps/desktop-web/src-tauri/src/app.rs").read()
m=re.search(r'generate_handler!\[(.*?)\]',s,re.S)
print("bridge commands:", len([x for x in m.group(1).split(",") if x.strip()]))
PY
echo "== fingerprint reporters in session host"
grep -rn 'fn report_\|fingerprint' apps/desktop-web/session-host/src | grep -c 'fn report_'
grep -rln 'fingerprint' apps/desktop-web/session-host/src | wc -l
