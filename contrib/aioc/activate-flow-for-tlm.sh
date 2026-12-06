#!/usr/bin/env bash
# Make Tetra Live Monitor treat FlowStation as the active station (no cargo rebuild).
#
# Why: TLM's DASH FLOW /flow-iframe shows
#   "Solo disponible cuando FLOWSTATION / MIURASTATION es la estación activa"
# unless systemd reports flowstation.service (or miurastation.service) as active.
# A nohup ./bluestation-bs … is invisible to that check.
#
# Usage (on the Pi, as root):
#   bash contrib/aioc/activate-flow-for-tlm.sh
# Optional:
#   FLOW_DIR=/root/flowstation
#   BIN=/root/flowstation/target/release/bluestation-bs
#   CONFIG=/root/flowstation/config.toml
#   TLM_DIR=/opt/tetra-live-monitor
#   SKIP_HOTFIX=1   # skip JS double-comma binary patch
set -euo pipefail

FLOW_DIR="${FLOW_DIR:-/root/flowstation}"
BIN="${BIN:-$FLOW_DIR/target/release/bluestation-bs}"
CONFIG="${CONFIG:-$FLOW_DIR/config.toml}"
TLM_DIR="${TLM_DIR:-/opt/tetra-live-monitor}"
UNIT_SRC="$FLOW_DIR/contrib/systemd/flowstation.service"
UNIT_DST=/etc/systemd/system/flowstation.service

if [[ ! -x "$BIN" ]]; then
  echo "Binary not found/executable: $BIN" >&2
  echo "Build once, or set BIN= to your bluestation-bs path." >&2
  exit 1
fi
if [[ ! -f "$CONFIG" ]]; then
  echo "Config not found: $CONFIG" >&2
  exit 1
fi
if ! grep -qE '^\s*\[dashboard\]' "$CONFIG"; then
  echo "WARNING: no [dashboard] section in $CONFIG — TLM flow-iframe needs port = 8080" >&2
fi

# Optional: heal SPA SyntaxError from AIOC i18n ,, without rebuild
if [[ "${SKIP_HOTFIX:-0}" != "1" && -x "$FLOW_DIR/contrib/aioc/hotfix-dashboard-js-comma.sh" ]]; then
  echo "==> hotfix dashboard JS comma (if present)"
  bash "$FLOW_DIR/contrib/aioc/hotfix-dashboard-js-comma.sh" "$BIN" || true
fi

echo "==> stop competing station processes/units (one SX1255 owner)"
for unit in tmo miurastation bluestation-bs flowstation dmr-tier3.target tetra; do
  systemctl stop "$unit" 2>/dev/null || true
  systemctl disable "$unit" 2>/dev/null || true
done
pkill -x bluestation-bs 2>/dev/null || true
pkill -x miurastation 2>/dev/null || true
sleep 2

echo "==> install flowstation.service for TLM"
tmp=$(mktemp)
sed \
  -e "s|/root/flowstation/target/release/bluestation-bs|$BIN|g" \
  -e "s|/root/flowstation/config.toml|$CONFIG|g" \
  -e "s|WorkingDirectory=/root/flowstation|WorkingDirectory=$FLOW_DIR|g" \
  "$UNIT_SRC" > "$tmp"
install -m 644 "$tmp" "$UNIT_DST"
rm -f "$tmp"
systemctl daemon-reload
systemctl enable flowstation.service
systemctl reset-failed flowstation.service 2>/dev/null || true
systemctl start flowstation.service

echo "==> wait for dashboard :8080"
ok=0
for i in $(seq 1 30); do
  if curl -fsS -o /dev/null -w '' http://127.0.0.1:8080/ 2>/dev/null; then
    ok=1
    break
  fi
  sleep 1
done
systemctl --no-pager -l status flowstation.service || true
if [[ "$ok" -ne 1 ]]; then
  echo "WARNING: :8080 not up yet — check: journalctl -u flowstation -n 50 --no-pager" >&2
fi

# Persist selector so TLM features (SDS/DGNA/DASH FLOW) use FlowStation
if [[ -d "$TLM_DIR" ]]; then
  echo "==> set TLM active-station.json → flowstation"
  printf '%s\n' '{"station":"flowstation"}' > "$TLM_DIR/active-station.json"
  chmod 644 "$TLM_DIR/active-station.json" || true
fi

echo
echo "Done. In the browser:"
echo "  1) Open http://<pi>:5000 — selector should show FLOW (or refresh)."
echo "  2) DASH FLOW / http://<pi>:5000/flow-iframe/ should load AIOC Walkie."
echo "  3) Direct: http://<pi>:8080"
echo
echo "Check: systemctl is-active flowstation && curl -sS -o /dev/null -w '%{http_code}\\n' http://127.0.0.1:8080/"
