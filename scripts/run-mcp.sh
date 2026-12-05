#!/usr/bin/env bash
#
# Start galata-mcp on this machine, in the foreground, for launchd.
#
#   run-mcp.sh            start it
#   run-mcp.sh --check    every precondition, and start nothing
#
#   what                    where
#   the program             target/release/galata-mcp
#   its configuration       var/galata-mcp.toml        (untracked)
#   its vault token         var/tokens/mcp.gvt, 0600   (untracked)
#   its record and log      var/record.jsonl, var/logs/mcp.log
#
# **The service's secrets come from the vault, through this service's own
# token**, which can read the names its configuration needs and no other.
# The names are asked of the program (`galata-mcp secrets`), so a client
# added to the configuration is a name asked for at the next start. `gv run`
# execs: nothing resident holds the values but the service.
#
# The vault is galata-vault 0.5.0 or newer: an older `gv` ignored a token
# file and read through the owner's key, which would hand the service every
# secret.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin"

PROGRAM="${GALATA_MCP_BIN:-$ROOT/target/release/galata-mcp}"
CONFIG="${GALATA_MCP_CONFIG:-$ROOT/var/galata-mcp.toml}"
TOKEN="${GALATA_MCP_VAULT_TOKEN:-$ROOT/var/tokens/mcp.gvt}"
GV="${GALATA_VAULT_BIN:-${CARGO_HOME:-$HOME/.cargo}/bin}/gv"
GV_FLOOR="0.5.0"

refuse() { echo "run-mcp: REFUSED — $1" >&2; exit 2; }

CHECK=0
[[ "${1:-}" == --check ]] && CHECK=1

[[ -x "$PROGRAM" ]] || refuse "no program at $PROGRAM — cargo build --release"
[[ -f "$CONFIG" ]] || refuse "no configuration at $CONFIG — start from galata-mcp.example.toml"
[[ -f "$TOKEN" ]] || refuse "no vault token at $TOKEN"
# GNU's form first: GNU stat takes BSD's `-f` as "file system status" and succeeds.
mode="$(stat -c %a "$TOKEN" 2>/dev/null || stat -f %Lp "$TOKEN")"
[[ "$mode" == 600 || "$mode" == 400 ]] || refuse "$TOKEN is mode $mode; a token must be 0600 or 0400"
[[ -x "$GV" ]] || refuse "no gv at $GV — install galata-vault $GV_FLOOR or newer, or set GALATA_VAULT_BIN"
have="$("$GV" --version 2>/dev/null </dev/null | awk 'NR == 1 { print $NF }')"
at_least() {  # at_least <have> <want>, both MAJOR.MINOR.PATCH
    local h w i
    local IFS=.
    # shellcheck disable=SC2206  # split on the dots, on purpose
    local hs=(${1%%[-+]*}) ws=($2)
    for i in 0 1 2; do
        h="${hs[$i]:-0}"; w="${ws[$i]:-0}"
        [[ "$h" =~ ^[0-9]+$ ]] || return 1
        (( h > w )) && return 0
        (( h < w )) && return 1
    done
    return 0
}
at_least "${have:-0}" "$GV_FLOOR" || refuse "$GV is gv ${have:-of an unreadable version}; $GV_FLOOR is required, since an older gv ignores a token file"

# The names this configuration needs. A configuration the service would
# refuse is refused here, with its reason.
if ! names="$("$PROGRAM" secrets --config "$CONFIG" 2>&1 </dev/null)"; then
    refuse "${names#galata-mcp: }"
fi
only="$(printf '%s' "$names" | tr '\n' ',' | sed 's/,$//')"
[[ -n "$only" ]] || refuse "the configuration names no secret, which cannot be"

if (( CHECK )); then
    echo "ready: $PROGRAM serve --config $CONFIG, with $(printf '%s\n' "$names" | wc -l | tr -d ' ') secret(s) from the vault through $TOKEN"
    exit 0
fi

mkdir -p "$ROOT/var/logs"
export GV_SERVER="${GV_SERVER:-http://127.0.0.1:8750}"
export GV_TOKEN_FILE="$TOKEN"
cd "$ROOT"
exec "$GV" run --only "$only" -- "$PROGRAM" serve --config "$CONFIG"
