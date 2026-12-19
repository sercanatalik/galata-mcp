#!/usr/bin/env bash
# Prove the name guard bites: each planted name must fail it, and each
# placeholder must pass. The private names come from a names file; this
# proves the guard with a fixture one, so it names no real name itself.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/check-names.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir "$work/tree"

names="$work/names.local"
printf '%s\t%s\n' \
  '(^|[^a-z_])fixture_s[0-9]+([^a-z0-9_]|$)' 'a fixture ledger alias' \
  '(^|[^a-z-])fixture-algo([^a-z]|$)' 'a fixture strategy' >"$names"

guard() { GALATA_NAMES_FILE="$1" "$here/check-names.sh" "$work/tree" >/dev/null 2>&1; }

fails() {
  printf '%s\n' "$1" >"$work/tree/planted.md"
  if guard "$names"; then
    echo "check-names-selftest: the guard let through: $1" >&2
    exit 1
  fi
}

passes() {
  printf '%s\n' "$1" >"$work/tree/planted.md"
  if ! guard "$names"; then
    echo "check-names-selftest: the guard refused a placeholder: $1" >&2
    exit 1
  fi
  # The real names file, where this machine has one, must pass it too.
  if [ -f "$here/../var/names.local" ] && ! guard "$here/../var/names.local"; then
    echo "check-names-selftest: the names file refuses a placeholder: $1" >&2
    exit 1
  fi
}

# Built from parts, so this file holds no machine or mail name itself.
fails "account fixture_s1 holds it"
fails "strategy fixture-algo"
fails "someone@gma""il.com"
fails "mac-mini.tail1234.ts"".net"

passes "account acct_s1, hyperliquid/acct"
passes "owner@example.com holds trade"
passes "the main dex, src/main.rs, an empty allow-list"
passes "https://mcp.example.ts.net:8444/mcp and <mac>.<tailnet>.ts.net"
passes "the paper account example-paper, strategy example"

# With no names file, the fixture name stands in.
printf 'strategy fixture-name-nobody-''uses\n' >"$work/tree/planted.md"
if guard "$work/absent"; then
  echo "check-names-selftest: with no names file, the fixture name got through" >&2
  exit 1
fi

# A names file that names nothing is refused, not passed.
printf '# nothing\n' >"$work/empty"
printf 'nothing here\n' >"$work/tree/planted.md"
set +e; GALATA_NAMES_FILE="$work/empty" "$here/check-names.sh" "$work/tree" >/dev/null 2>&1; code=$?; set -e
if [ "$code" -ne 2 ]; then
  echo "check-names-selftest: an empty names file was not refused (exit $code)" >&2
  exit 1
fi

echo "check-names-selftest: the guard bites"
