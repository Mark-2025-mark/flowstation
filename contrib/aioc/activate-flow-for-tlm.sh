#!/usr/bin/env bash
# Make Tetra Live Monitor treat FlowStation as the active station.
#
# Why: TLM's DASH FLOW /flow-iframe shows
#   "Solo disponible cuando FLOWSTATION / MIURASTATION es la estación activa"
# unless systemd reports flowstation.service (or miurastation.service) as active.
#
# Usage (on the Pi, as root):
#   bash contrib/aioc/activate-flow-for-tlm.sh
# Optional:
#   FLOW_DIR=/root/flowstation
#   BIN=/root/flowstation/target/release/bluestation-bs
#   CONFIG=/root/flowstation/config.toml
#   TLM_DIR=/opt/tetra-live-monitor
#   DASH_PORT=8078   # override; else read from config.toml [dashboard] port
#
# Does NOT stop/disable tmo / miurastation / dmr — switch those from TLM if needed.
set -euo pipefail

FLOW_DIR="${FLOW_DIR:-/root/flowstation}"
BIN="${BIN:-$FLOW_DIR/target/release/bluestation-bs}"
CONFIG="${CONFIG:-$FLOW_DIR/config.toml}"
TLM_DIR="${TLM_DIR:-/opt/tetra-live-monitor}"
UNIT_SRC="$FLOW_DIR/contrib/systemd/flowstation.service"
UNIT_DST=/etc/systemd/system/flowstation.service

if [[ ! -x "$BIN" ]]; then
  echo "Binary not found/executable: $BIN" >&2
  exit 1
fi
if [[ ! -f "$CONFIG" ]]; then
  echo "Config not found: $CONFIG" >&2
  exit 1
fi

DASH_PORT="${DASH_PORT:-}"
if [[ -z "$DASH_PORT" ]]; then
  DASH_PORT=$(awk '
    /^\[dashboard\]/{in_d=1; next}
    /^\[/{in_d=0}
    in_d && /^[[:space:]]*port[[:space:]]*=/{
      gsub(/[^0-9]/, "", $0); print; exit
    }
  ' "$CONFIG" || true)
fi
DASH_PORT="${DASH_PORT:-8078}"

if ! grep -qE '^\s*\[dashboard\]' "$CONFIG"; then
  echo "WARNING: no [dashboard] section in $CONFIG — expected port = ${DASH_PORT}" >&2
fi

echo "==> install flowstation.service for TLM (no USB reset; After=network-online)"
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
systemctl restart flowstation.service

echo "==> wait for dashboard :${DASH_PORT}"
ok=0
for _ in $(seq 1 30); do
  if curl -fsS -o /dev/null -w '' "http://127.0.0.1:${DASH_PORT}/" 2>/dev/null; then
    ok=1
    break
  fi
  sleep 1
done
systemctl --no-pager -l status flowstation.service || true
if [[ "$ok" -ne 1 ]]; then
  echo "WARNING: :${DASH_PORT} not up yet — journalctl -u flowstation -n 50 --no-pager" >&2
fi

if [[ -d "$TLM_DIR" ]]; then
  echo "==> set TLM active-station.json → flowstation"
  printf '%s\n' '{"station":"flowstation"}' > "$TLM_DIR/active-station.json"
  chmod 644 "$TLM_DIR/active-station.json" || true
fi

echo
echo "Done. Direct dashboard: http://<pi>:${DASH_PORT}"
echo "Check: systemctl is-active flowstation && curl -sS -o /dev/null -w '%{http_code}\\n' http://127.0.0.1:${DASH_PORT}/"
