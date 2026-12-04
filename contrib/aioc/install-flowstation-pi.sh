#!/usr/bin/env bash
# Full FlowStation Pi update: pull main, low-RAM build, AIOC udev, restart.
# Usage: sudo bash contrib/aioc/install-flowstation-pi.sh
# Optional env:
#   FLOW_DIR=/root/flowstation
#   FEATURES=asterisk          # default: asterisk (SIP + ACELP bridge codec)
#   JOBS=1                     # cargo parallel jobs (Pi: keep 1)
#   SKIP_SWAP=1                # do not ensure 2G swap
set -euo pipefail

FLOW_DIR="${FLOW_DIR:-/root/flowstation}"
FEATURES="${FEATURES:-asterisk}"
JOBS="${JOBS:-1}"

if [[ ! -d "$FLOW_DIR/.git" ]]; then
  echo "No git repo at $FLOW_DIR — set FLOW_DIR" >&2
  exit 1
fi

cd "$FLOW_DIR"

echo "==> Ensure swap (~2G) for low-RAM cargo link"
if [[ "${SKIP_SWAP:-0}" != "1" ]]; then
  if ! swapon --show | grep -q .; then
    if [[ ! -f /swapfile ]]; then
      fallocate -l 2G /swapfile || dd if=/dev/zero of=/swapfile bs=1M count=2048
      chmod 600 /swapfile
      mkswap /swapfile
    fi
    swapon /swapfile || true
  fi
  swapon --show || true
  free -h || true
fi

echo "==> git pull origin main"
git fetch origin main
git checkout main
git pull --ff-only origin main

echo "==> AIOC udev / alsa helpers"
if [[ -f contrib/aioc/install-aioc-pi.sh ]]; then
  bash contrib/aioc/install-aioc-pi.sh || true
fi

echo "==> cargo build --release -j${JOBS} --features ${FEATURES}"
export CARGO_BUILD_JOBS="$JOBS"
# Cap linker parallelism on tiny Pis
export CARGO_NET_GIT_FETCH_WITH_CLI=true
cargo build --release -j"$JOBS" --features "$FEATURES"

echo "==> restart service"
if systemctl list-unit-files | grep -q '^flowstation'; then
  systemctl restart flowstation
  systemctl --no-pager -l status flowstation || true
elif systemctl list-unit-files | grep -q '^tetra\.service'; then
  systemctl restart tetra
  systemctl --no-pager -l status tetra || true
else
  echo "No flowstation/tetra systemd unit found — start your binary manually from target/release/"
fi

echo "==> done. Dashboard: AIOC Walkie (RF control + firmware + bridge), Codeplug Convert."
echo "    Bridge ACELP needs this asterisk build + an active local group call (bridge_gssi)."
