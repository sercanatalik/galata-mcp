#!/usr/bin/env bash
# Refuse a real account, login, strategy or machine name in what is tracked.
#
# This repository is written to the family's rule for public repositories:
# fixtures, tests and documents use placeholders (`acct`, `acct_s1`,
# `example-paper`, `example`, `owner@example.com`, `mcp.example.ts.net`).
# The patterns are kept loose on purpose: a false alarm costs a rename, a
# miss publishes a name.
#
# The real names are private, so this file does not hold them: they come from
# a names file the repository does not track, `var/names.local` (or the file
# GALATA_NAMES_FILE names), one line each, an extended regular expression, a
# tab, then what it is. Where there is no such file, a fixture name nobody
# uses stands in, so CI still runs every check.
#
# Usage: scripts/check-names.sh [directory]   (default: the repository)
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
root="${1:-$here}"
names_file="${GALATA_NAMES_FILE:-$here/var/names.local}"
cd "$root"

# Each line: an extended regular expression, then what it is. These name no
# one: a real mail address and a tailnet machine name, by their shape.
patterns='
@(gmail|googlemail|icloud|outlook|hotmail|proton|protonmail|yahoo)\.	a real mail address
[a-z0-9-]+\.[a-z0-9-]+\.ts\.net	a tailnet machine name
'

if [ -f "$names_file" ]; then
  private="$(grep -v '^[[:space:]]*#' "$names_file" | grep -v '^[[:space:]]*$' || true)"
  if [ -z "$private" ]; then
    echo "check-names: $names_file names nothing — refusing to pass on it" >&2
    exit 2
  fi
  if printf '%s\n' "$private" | grep -qv $'\t'; then
    echo "check-names: every line of $names_file is a pattern, a tab, then what it is" >&2
    exit 2
  fi
else
  private=$'(^|[^a-z-])fixture-name-nobody-uses([^a-z]|$)\ta fixture name, where there is no names file'
fi
patterns="$patterns$private"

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
