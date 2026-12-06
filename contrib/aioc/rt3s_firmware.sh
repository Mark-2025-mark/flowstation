#!/usr/bin/env bash
# RT3S / MD-UV380 firmware helper around RadioFoundry `rfoundry` CLI.
# Usage: rt3s_firmware.sh backup|install_rf|restore_stock <stock.bin> <backup_dir>
#
# DFU: hold PTT + SK1 while powering on; USB 0483:DF11 on the radio cable.
# AIOC speaker-mic cannot enter HT DFU.
#
# rfoundry 0.1.0 only exposes: flash, probe, detect, key, merge, download.
# There is NO backup/restore subcommand — use the web installer for those.
set -euo pipefail

OP="${1:-}"
STOCK="${2:-}"
BAK_DIR="${3:-/var/lib/flowstation/rt3s-backup}"

mkdir -p "$BAK_DIR"

if [[ -z "$OP" ]]; then
  echo "usage: $0 backup|install_rf|restore_stock [stock.bin] [backup_dir]" >&2
  exit 2
fi

have_rfoundry() { command -v rfoundry >/dev/null 2>&1; }

case "$OP" in
  backup)
    echo "rfoundry 0.1.0 has no 'backup' command (only flash/probe/detect/key/merge/download)." >&2
    echo "Use the RadioFoundry web installer Backup at https://radiofoundry.org" >&2
    echo "with the radio in DFU (PTT+SK1 at power-on, cable 0483:DF11 — not AIOC)." >&2
    exit 1
    ;;
  install_rf)
    if [[ -z "$STOCK" || ! -f "$STOCK" ]]; then
      echo "Stock firmware file required for codec/key: pass a supported Retevis/TYT .bin" >&2
      exit 1
    fi
    if ! have_rfoundry; then
      echo "rfoundry not installed. Prefer radiofoundry.org web installer → Install (PTT+SK1 DFU)." >&2
      exit 1
    fi
    if rfoundry flash --release latest --stock "$STOCK" 2>/tmp/rt3s-rf.err; then
      echo "RadioFoundry flash OK (stock used for codec/key)"
      exit 0
    fi
    if rfoundry flash --stock "$STOCK" 2>>/tmp/rt3s-rf.err; then
      echo "RadioFoundry flash OK"
      exit 0
    fi
    echo "Flash failed — is DFU 0483:DF11 present? $(tr '\n' ' ' </tmp/rt3s-rf.err)" >&2
    exit 1
    ;;
  restore_stock)
    echo "rfoundry 0.1.0 has no 'restore' command." >&2
    echo "Restore original firmware via https://radiofoundry.org web installer" >&2
    echo "(DFU: PTT+SK1 at power-on on the radio USB cable, not AIOC)." >&2
    if [[ -n "$STOCK" && -f "$STOCK" ]]; then
      echo "Keep your stock file ready: $STOCK" >&2
    fi
    exit 1
    ;;
  *)
    echo "unknown op: $OP" >&2
    exit 2
    ;;
esac
