#!/usr/bin/env bash
# Reproduce the SQL analyser comparison (advisory). Needs Rust and Python 3;
# fetches sqlparser, sqlformat and tree-sitter-sequel from crates.io into
# this directory's own target dir. Nothing here is built by CI.
set -euo pipefail
cd "$(dirname "$0")"
T=${CARGO_TARGET_DIR:-target}
build() { # name features
  CARGO_TARGET_DIR="$T/$1" cargo build -q --release ${2:+--features $2}
  cp "$T/$1/release/sql-analysis-harness" "$T/bin-$1"
}
build base ""; build lexer lexer; build lexfmt lexer,fmt; build parser parser
build treesitter treesitter; build full lexer,fmt,parser,full
echo "== stripped sizes (bytes)"; ls -l "$T"/bin-* | awk '{print $5, $9}'
echo "== idle memory"; for b in base lexfmt parser; do echo -n "$b: "; "$T/bin-$b" idle; done
python3 gen_corpus.py "$T/corpus" >/dev/null
cd "$T/corpus"; B="../bin-full"
for f in postgresql sqlserver sqlite mysql; do
  echo "== $f (valid samples)"
  for m in analyse parse-split format; do echo -n "$m: "; $B $m $f $f.sql 5 | cut -c1-300; done
  echo -n "treesitter: "; ../bin-treesitter treesitter $f $f.sql 1
done
for f in syntax-errors medium cap4m many longstr deep unclosed comments; do
  echo "== $f"
  for m in analyse lex parse parse-split format; do echo -n "$m: "; timeout 300 $B $m postgresql $f.sql 5 | sed -E 's/details=\[.*\] first/details=… first/' | cut -c1-300 || true; done
done
