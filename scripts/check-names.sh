#!/usr/bin/env bash
# Refuse a real account, login, strategy or machine name in what is tracked.
#
# This repository is written to the family's rule for public repositories:
# fixtures, tests and documents use placeholders (`acct`, `acct_s1`,
# `example-paper`, `example`, `owner@example.com`, `mcp.example.ts.net`).
# The patterns are kept loose on purpose: a false alarm costs a rename, a
# miss publishes a name.
#
# Usage: scripts/check-names.sh [directory]   (default: the repository)
set -euo pipefail

root="${1:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$root"

# Each line: an extended regular expression, then what it is.
patterns='
(^|[^a-z_])(main|owner)_s[0-9]+([^a-z0-9_]|$)	a real ledger alias
(hyperliquid|derive|account[=":/ ]+|alias[=":/ ]+)[/"'"'"' ]*(main|owner)(["'"'"' /,]|$)	a real ledger alias
(^|[^a-z-])measure-p([^a-z]|$)	a real paper account
(^|[^a-z-])punter([^a-z]|$)	a real paper account or strategy
(^|[^a-z-])probe-[ab]([^a-z]|$)	a real strategy
(account|alias|paper)[=":/ ]+[/"'"'"' ]*empty(["'"'"' /,]|$)	a real paper account
helixio|helixrs	the previous reference implementation, by name
@(gmail|googlemail|icloud|outlook|hotmail|proton|protonmail|yahoo)\.	a real mail address
[a-z0-9-]+\.[a-z0-9-]+\.ts\.net	a tailnet machine name
'

files() {
  if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    # Tracked files, and files about to be: nothing ignored.
    git ls-files --cached --others --exclude-standard
  else
    find . -type f -not -path './target/*' -not -path './var/*' -not -path './.git/*' | sed 's|^\./||'
  fi
}

found=0
while IFS=$'\t' read -r pattern what; do
  [ -n "$pattern" ] || continue
  while IFS= read -r file; do
    [ -f "$file" ] || continue
    case "$file" in
      scripts/check-names.sh | Cargo.lock) continue ;;
    esac
    # `mcp.example.ts.net` and `<name>.<tailnet>.ts.net` are the placeholders for a tailnet name.
    hits="$(grep -nEi -- "$pattern" "$file" 2>/dev/null | grep -vE 'example\.ts\.net|<[a-z-]+>\.<[a-z-]+>\.ts\.net' || true)"
    if [ -n "$hits" ]; then
      found=1
      printf '%s\n' "$hits" | while IFS= read -r hit; do
        printf 'check-names: %s:%s  (%s)\n' "$file" "$hit" "$what" >&2
      done
    fi
  done < <(files)
done <<<"$patterns"

if [ "$found" -ne 0 ]; then
  echo "check-names: a real name is in the tree; use a placeholder (acct, example-paper, owner@example.com, mcp.example.ts.net)" >&2
  exit 1
fi
echo "check-names: no real account, login, strategy or machine name"
