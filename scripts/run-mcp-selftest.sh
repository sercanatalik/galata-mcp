#!/usr/bin/env bash
#
# Prove scripts/run-mcp.sh refuses each precondition it does not meet, by
# name, and is ready when all are met. Starts nothing and reaches no vault:
# `gv` here is a stand-in that only states a version.
#
#   run-mcp-selftest.sh <path to a built galata-mcp>
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROGRAM="${1:?usage: run-mcp-selftest.sh <path to a built galata-mcp>}"
[[ -x "$PROGRAM" ]] || { echo "run-mcp-selftest: no program at $PROGRAM" >&2; exit 2; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/galata-mcp-selftest.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/bin" "$WORK/old"
printf '#!/bin/sh\necho "gv 0.5.1"\n' > "$WORK/bin/gv"
printf '#!/bin/sh\necho "gv 0.4.9"\n' > "$WORK/old/gv"
chmod +x "$WORK/bin/gv" "$WORK/old/gv"
cp "$ROOT/galata-mcp.example.toml" "$WORK/good.toml"
printf 'listen = "0.0.0.0:8760"\naddress = "mcp.example.ts.net"\nmarkets = "http://127.0.0.1:1"\n\n[[login]]\nlogin = "owner@example.com"\ngrant = "trade"\n' > "$WORK/open.toml"
echo "not-a-real-token" > "$WORK/token"; chmod 600 "$WORK/token"
echo "not-a-real-token" > "$WORK/loose"; chmod 644 "$WORK/loose"

failed=0
# expect <what> <exit code> <text the output must hold> -- <environment ...>
expect() {
    local what="$1" code="$2" text="$3"; shift 4
    local said got=0
    said="$(env "$@" bash "$ROOT/scripts/run-mcp.sh" --check 2>&1)" || got=$?
    if [[ "$got" == "$code" && "$said" == *"$text"* ]]; then
        echo "ok: $what"
    else
        echo "FAILED: $what — exit $got, said: $said" >&2
        failed=1
    fi
}
good=(GALATA_MCP_BIN="$PROGRAM" GALATA_MCP_CONFIG="$WORK/good.toml" GALATA_MCP_VAULT_TOKEN="$WORK/token" GALATA_VAULT_BIN="$WORK/bin")

expect "ready when every precondition is met" 0 "ready: " -- "${good[@]}"
expect "no program" 2 "no program at" -- "${good[@]}" GALATA_MCP_BIN="$WORK/absent"
expect "no configuration" 2 "no configuration at" -- "${good[@]}" GALATA_MCP_CONFIG="$WORK/absent.toml"
expect "no vault token" 2 "no vault token at" -- "${good[@]}" GALATA_MCP_VAULT_TOKEN="$WORK/absent"
expect "a token others can read" 2 "is mode 644" -- "${good[@]}" GALATA_MCP_VAULT_TOKEN="$WORK/loose"
expect "no gv" 2 "no gv at" -- "${good[@]}" GALATA_VAULT_BIN="$WORK/absent"
expect "a gv that ignores a token file" 2 "0.5.0 is required" -- "${good[@]}" GALATA_VAULT_BIN="$WORK/old"
expect "a configuration the service refuses" 2 "is not loopback" -- "${good[@]}" GALATA_MCP_CONFIG="$WORK/open.toml"

# The check names every secret the example needs and no value.
said="$(env "${good[@]}" bash "$ROOT/scripts/run-mcp.sh" --check 2>&1)"
if [[ "$said" == *"not-a-real-token"* ]]; then echo "FAILED: the check printed the token" >&2; failed=1; else echo "ok: the check prints no token"; fi

(( failed == 0 )) || exit 1
echo "run-mcp-selftest: passed"
