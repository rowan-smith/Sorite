#!/bin/sh
# Build the extension both ways, then everything else. Needs
# `rustup target add wasm32-wasip1 wasm32-wasip2`.
set -e
cd "$(dirname "$0")"
cargo build --locked --release -p ert-guest --target wasm32-wasip1 --target wasm32-wasip2
cargo build --locked "$@"
