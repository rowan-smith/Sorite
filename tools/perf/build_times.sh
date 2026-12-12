#!/bin/bash
# Phase 3A budget B-9 build timings (advisory; never a gate).
# Usage: tools/perf/build_times.sh <manifest-dir> <empty-target-dir> <label>
# Clean `cargo build --locked --timings` (dev profile, default incremental),
# then one-line edits (a comment appended and removed) in ide-text,
# ide-core and one language module (since 013D the Rust ecosystem crate;
# LANG_FILE overrides), each followed by `cargo build --locked`.
set -e
dir=$1; tgt=$2; label=$3
cd "$dir"
unset CARGO_INCREMENTAL
export CARGO_TARGET_DIR=$tgt
rm -rf "$tgt"
t0=$(date +%s.%N); cargo build --locked --timings -q; t1=$(date +%s.%N)
echo "$label clean $(echo "$t1 - $t0" | bc)"
echo "timings report: $tgt/cargo-timings"
R=$(git rev-parse --show-toplevel)
for f in crates/ide-text/src/lib.rs crates/ide-core/src/lib.rs ${LANG_FILE:-extensions/languages/rust/src/providers.rs}; do
  cp "$R/$f" "$tgt/bak.rs"
  echo "// pf-001 timing edit" >> "$R/$f"
  t0=$(date +%s.%N); cargo build --locked -q; t1=$(date +%s.%N)
  echo "$label incremental $f $(echo "$t1 - $t0" | bc)"
  cp "$tgt/bak.rs" "$R/$f"
done
cargo build --locked -q
