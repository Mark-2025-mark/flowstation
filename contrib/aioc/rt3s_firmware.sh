#!/usr/bin/env bash
# RT3S / MD-UV380 firmware helper around RadioFoundry `rfoundry` CLI.
# Usage: rt3s_firmware.sh backup|install_rf|restore_stock <stock.bin> <backup_dir>
#
# DFU: hold PTT + SK1 while powering on; USB 0483:DF11 on the radio cable.
# AIOC speaker-mic cannot enter HT DFU.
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
    if ! have_rfoundry; then
      echo "rfoundry not installed. Use https://radiofoundry.org web installer Backup, or install the rfoundry kit." >&2
      exit 1
    fi
    # Best-effort: CLI flags evolve; try common forms then fail with hint.
    STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
    OUT="$BAK_DIR/rt3s_Backup_${STAMP}.zip"
    if rfoundry backup --output "$OUT" 2>/tmp/rt3s-rf.err; then
      echo "Backup written: $OUT"
      exit 0
    fi
    if rfoundry backup "$OUT" 2>>/tmp/rt3s-rf.err; then
      echo "Backup written: $OUT"
      exit 0
    fi
    echo "rfoundry backup failed. See radiofoundry.org installing docs. $(tr '\n' ' ' </tmp/rt3s-rf.err)" >&2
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
    # Put radio in DFU first (0483:DF11).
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
    if [[ -z "$STOCK" || ! -f "$STOCK" ]]; then
      echo "Need stock .bin to restore original firmware" >&2
      exit 1
    fi
    if ! have_rfoundry; then
      echo "rfoundry not installed. Use web installer Restore → original firmware with your stock file." >&2
      exit 1
    fi
    if rfoundry restore --stock "$STOCK" 2>/tmp/rt3s-rf.err; then
      echo "Stock restore started/OK"
      exit 0
    fi
    if rfoundry flash --stock-only "$STOCK" 2>>/tmp/rt3s-rf.err; then
      echo "Stock restore via flash --stock-only"
      exit 0
    fi
    echo "Restore failed. Keep DFU cable connected (PTT+SK1). $(tr '\n' ' ' </tmp/rt3s-rf.err)" >&2
    exit 1
    ;;
  *)
    echo "unknown op: $OP" >&2
    exit 2
    ;;
esac
