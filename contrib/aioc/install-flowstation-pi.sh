#!/usr/bin/env bash
# Full FlowStation Pi update: pull main, low-RAM build, AIOC udev, restart.
# Usage: sudo bash contrib/aioc/install-flowstation-pi.sh
# Optional env:
#   FLOW_DIR=/root/flowstation
#   FEATURES=asterisk          # default: asterisk (SIP + ACELP bridge codec)
#   JOBS=1                     # cargo parallel jobs (Pi: keep 1)
#   SKIP_SWAP=1                # do not ensure extra swapfile
#   SWAP_GIB=3                 # extra /swapfile size in GiB (zram alone is not enough)
set -euo pipefail

FLOW_DIR="${FLOW_DIR:-/root/flowstation}"
FEATURES="${FEATURES:-asterisk}"
JOBS="${JOBS:-1}"
SWAP_GIB="${SWAP_GIB:-3}"

if [[ ! -d "$FLOW_DIR/.git" ]]; then
  echo "No git repo at $FLOW_DIR — set FLOW_DIR" >&2
  exit 1
fi

cd "$FLOW_DIR"

echo "==> Ensure extra swap (~${SWAP_GIB}G file) — zram alone OOMs rustc on 1GB Pi"
if [[ "${SKIP_SWAP:-0}" != "1" ]]; then
  # Previous script bailed out when zram was already on; release builds still
  # need a real disk swapfile (tetra-entities opt-level=3 ≈ 2–3G peak).
  need_bytes=$((SWAP_GIB * 1024 * 1024 * 1024))
  have_file=0
  if [[ -f /swapfile ]]; then
    have_file=$(stat -c%s /swapfile 2>/dev/null || echo 0)
  fi
  if [[ "$have_file" -lt "$need_bytes" ]]; then
    echo "creating /swapfile (${SWAP_GIB}G)…"
    swapoff /swapfile 2>/dev/null || true
    rm -f /swapfile
    if ! fallocate -l "${SWAP_GIB}G" /swapfile 2>/dev/null; then
      dd if=/dev/zero of=/swapfile bs=1M count=$((SWAP_GIB * 1024)) status=progress
    fi
    chmod 600 /swapfile
    mkswap /swapfile
  fi
  if ! swapon --show | grep -q '/swapfile'; then
    swapon /swapfile || true
  fi
  # Free page cache before the heavy rustc pass
  sync
  echo 3 >/proc/sys/vm/drop_caches 2>/dev/null || true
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

echo "==> locate cargo (rustup PATH often missing under sudo)"
# shellcheck disable=SC1090
for candidate in \
  "$HOME/.cargo/env" \
  /root/.cargo/env \
  /home/*/.cargo/env
do
  if [[ -f "$candidate" ]]; then
    # shellcheck source=/dev/null
    source "$candidate"
    echo "sourced $candidate"
    break
  fi
done
# Also prepend common rustup bins if cargo still missing
for bindir in \
  "$HOME/.cargo/bin" \
  /root/.cargo/bin \
  /usr/local/cargo/bin
do
  if [[ -x "$bindir/cargo" ]]; then
    export PATH="$bindir:$PATH"
  fi
done
if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo not found. As the user that builds FlowStation, run:  source ~/.cargo/env" >&2
  echo "Or install rustup:  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
  exit 127
fi
echo "using $(command -v cargo) — $(cargo --version)"

echo "==> stop station services during compile (frees RAM)"
for unit in flowstation tetra bluestation-bs miurastation; do
  systemctl stop "$unit" 2>/dev/null || true
done

echo "==> cargo build --release -j${JOBS} --features ${FEATURES}"
export CARGO_BUILD_JOBS="$JOBS"
export CARGO_NET_GIT_FETCH_WITH_CLI=true
# Peak-RAM / stability knobs for 1GB Pi:
# - RUST_MIN_STACK: rustc 1.95 on aarch64 can SIGSEGV in LLVM InlineFunction
#   with the default thread stack (rustc itself suggests raising it).
# - codegen-units=1: one LLVM thread (codegen-units=16 caused SEGV on Pi 1GB).
# - opt-level=2: still fast enough; opt-level=3 is the heaviest LLVM pass.
# - no LTO / no incremental.
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export CARGO_PROFILE_RELEASE_LTO=false
export CARGO_PROFILE_RELEASE_DEBUG=0
export CARGO_PROFILE_RELEASE_OPT_LEVEL="${CARGO_PROFILE_RELEASE_OPT_LEVEL:-2}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-33554432}"

set +e
cargo build --release -j"$JOBS" --features "$FEATURES"
build_rc=$?
if [[ $build_rc -ne 0 ]]; then
  echo "==> first build failed (rc=$build_rc) — retry opt-level=1 + 64MiB rustc stack" >&2
  export CARGO_PROFILE_RELEASE_OPT_LEVEL=1
  export RUST_MIN_STACK=67108864
  sync
  echo 3 >/proc/sys/vm/drop_caches 2>/dev/null || true
  cargo build --release -j"$JOBS" --features "$FEATURES"
  build_rc=$?
fi
set -e
if [[ $build_rc -ne 0 ]]; then
  echo "cargo failed (rc=$build_rc). SIGKILL = RAM; SIGSEGV = try RUST_MIN_STACK=67108864" >&2
  echo "  free -h; dmesg | tail -40 | grep -i -E 'kill|oom|segfault'" >&2
  echo "Retry:  SWAP_GIB=4 RUST_MIN_STACK=67108864 sudo -E bash contrib/aioc/install-flowstation-pi.sh" >&2
  exit "$build_rc"
fi

echo "==> ensure flowstation.service (Tetra Live Monitor needs this unit name)"
BIN="$FLOW_DIR/target/release/bluestation-bs"
if [[ -f "$FLOW_DIR/contrib/systemd/flowstation.service" ]]; then
  tmp=$(mktemp)
  sed \
    -e "s|/root/flowstation/target/release/bluestation-bs|$BIN|g" \
    -e "s|/root/flowstation/config.toml|$FLOW_DIR/config.toml|g" \
    -e "s|WorkingDirectory=/root/flowstation|WorkingDirectory=$FLOW_DIR|g" \
    "$FLOW_DIR/contrib/systemd/flowstation.service" > "$tmp"
  install -m 644 "$tmp" /etc/systemd/system/flowstation.service
  rm -f "$tmp"
  systemctl daemon-reload
  systemctl enable flowstation.service 2>/dev/null || true
fi

echo "==> restart FlowStation (stop SDR competitors first)"
for unit in tmo miurastation bluestation-bs tetra dmr-tier3.target; do
  systemctl stop "$unit" 2>/dev/null || true
done
pkill -x bluestation-bs 2>/dev/null || true
pkill -x miurastation 2>/dev/null || true
sleep 1
systemctl reset-failed flowstation.service 2>/dev/null || true
if systemctl start flowstation.service 2>/dev/null; then
  systemctl --no-pager -l status flowstation.service || true
else
  echo "Could not start flowstation.service — run: bash contrib/aioc/activate-flow-for-tlm.sh" >&2
fi

# Point TLM selector at Flow so DASH FLOW unlocks without a manual switch
if [[ -d /opt/tetra-live-monitor ]]; then
  printf '%s\n' '{"station":"flowstation"}' > /opt/tetra-live-monitor/active-station.json
fi

echo "==> done. Dashboard: AIOC Walkie (presets + live RMS), Codeplug Convert."
echo "    TLM DASH FLOW needs flowstation.service active (not nohup)."
echo "    Quick unlock without rebuild: bash contrib/aioc/activate-flow-for-tlm.sh"
echo "    Bridge ACELP needs this asterisk build + an active local group call (bridge_gssi)."
