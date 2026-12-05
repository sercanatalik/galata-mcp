#!/usr/bin/env bash
# Everything a change must pass: the build, the tests, clippy with no
# warning, and the guard against real names. CI runs exactly this.
set -euo pipefail

cd "$(dirname "$0")/.."

echo "== names"
scripts/check-names.sh
scripts/check-names-selftest.sh

echo "== build"
cargo build --locked --all-targets

echo "== clippy"
cargo clippy --locked --all-targets -- -D warnings

echo "== tests"
cargo test --locked

echo "check-all: passed"
