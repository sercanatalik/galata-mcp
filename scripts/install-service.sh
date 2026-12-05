#!/usr/bin/env bash
#
# Install, remove or report galata-mcp's launchd job on this Mac.
#
#   install-service.sh             write the job and start it (again)
#   install-service.sh --status    whether it is installed and running
#   install-service.sh --remove    stop it and remove the job
#
# The job runs scripts/run-mcp.sh, which refuses to start on a precondition
# it does not meet; an install runs that check first, so a job that cannot
# start is never written.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LABEL="com.galata.mcp"
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
DOMAIN="gui/$(id -u)"
LOG="$ROOT/var/logs/mcp.log"

[[ "$(uname -s)" == Darwin ]] || { echo "install-service: launchd is macOS's; on another system run scripts/run-mcp.sh under its own supervisor" >&2; exit 2; }

running() { launchctl print "$DOMAIN/$LABEL" 2>/dev/null | awk '/^[[:space:]]*state = / { print $3; exit }'; }

case "${1:-}" in
    --status)
        if [[ -f "$PLIST" ]]; then
            echo "$LABEL: installed, state $(running || true)"
        else
            echo "$LABEL: not installed"
        fi
        exit 0 ;;
    --remove)
        launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
        rm -f "$PLIST"
        echo "$LABEL: removed"
        exit 0 ;;
    "") ;;
    *) echo "usage: install-service.sh [--status|--remove]" >&2; exit 2 ;;
esac

bash "$ROOT/scripts/run-mcp.sh" --check
mkdir -p "$ROOT/var/logs" "$(dirname "$PLIST")"
cat >"$PLIST" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>$LABEL</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/bash</string>
        <string>$ROOT/scripts/run-mcp.sh</string>
    </array>
    <key>WorkingDirectory</key><string>$ROOT</string>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
    <key>ThrottleInterval</key><integer>30</integer>
    <key>ProcessType</key><string>Standard</string>
    <key>StandardOutPath</key><string>$LOG</string>
    <key>StandardErrorPath</key><string>$LOG</string>
</dict>
</plist>
PLIST
launchctl bootout "$DOMAIN/$LABEL" 2>/dev/null || true
launchctl bootstrap "$DOMAIN" "$PLIST"
echo "$LABEL: installed; log at $LOG"
