#!/usr/bin/env bash
# Everything a change must pass: the build, the tests, clippy with no
# warning, and the guard against real names. CI runs exactly this.
set -euo pipefail

cd "$(dirname "$0")/.."

echo "== names"
scripts/check-names.sh
scripts/check-names-selftest.sh

echo "== scripts"
for script in scripts/*.sh; do bash -n "$script"; done

echo "== build"
cargo build --locked --all-targets

echo "== clippy"
cargo clippy --locked --all-targets -- -D warnings

echo "== tests"
cargo test --locked

echo "== launcher"
# Where cargo built it: its own target directory, where one is set.
scripts/run-mcp-selftest.sh "${CARGO_TARGET_DIR:-target}/debug/galata-mcp"

echo "check-all: passed"
