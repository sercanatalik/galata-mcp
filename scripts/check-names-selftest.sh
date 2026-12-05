#!/usr/bin/env bash
# Prove the name guard bites: each planted name must fail it, and each
# placeholder must pass.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/check-names.XXXXXX")"
trap 'rm -rf "$work"' EXIT

fails() {
  printf '%s\n' "$1" >"$work/planted.md"
  if "$here/check-names.sh" "$work" >/dev/null 2>&1; then
    echo "check-names-selftest: the guard let through: $1" >&2
    exit 1
  fi
}

passes() {
  printf '%s\n' "$1" >"$work/planted.md"
  if ! "$here/check-names.sh" "$work" >/dev/null 2>&1; then
    echo "check-names-selftest: the guard refused a placeholder: $1" >&2
    exit 1
  fi
}

# Built from parts, so this file holds no real name itself.
s1="_s1"
fails "account ma""in$s1 holds it"
fails "hyperliquid/ma""in"
fails '{"account": "ow''ner"}'
fails "ow""ner_s3"
fails "the paper account meas""ure-p"
fails "strategy pun""ter"
fails "pro""be-a"
fails "account=emp""ty"
fails "someone@gma""il.com"
fails "mac-mini.tail1234.ts"".net"
fails "heli""xio"

passes "account acct_s1, hyperliquid/acct"
passes "owner@example.com holds trade"
passes "the main dex, src/main.rs, an empty allow-list"
passes "https://mcp.example.ts.net:8444/mcp and <mac>.<tailnet>.ts.net"
passes "the paper account example-paper, strategy example"

echo "check-names-selftest: the guard bites"
