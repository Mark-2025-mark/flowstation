#!/usr/bin/env bash
# UV-5R clone read/write via CHIRP Python API when available.
# Usage: uv5r_clone.sh read|write <tty> <image.img>
# The radio is offline during the transfer and reboots after write.
set -euo pipefail

OP="${1:-}"
TTY="${2:-}"
IMG="${3:-}"

if [[ -z "$OP" || -z "$TTY" || -z "$IMG" ]]; then
  echo "usage: $0 read|write /dev/ttyACM0 /path/to/uv5r.img" >&2
  exit 2
fi

if [[ ! -e "$TTY" ]]; then
  echo "tty not found: $TTY" >&2
  exit 1
fi

# Prefer chirp's Python module (chirp-daily / chirp next).
python3 - <<PY
import sys
op, tty, img = "$OP", "$TTY", "$IMG"
try:
    from chirp import directory
    from chirp.drivers import baofeng_uv5r
except Exception as e:
    print("CHIRP Python not installed. apt/pip install chirp, or download .img on a PC and upload it in the dashboard.", file=sys.stderr)
    print(str(e), file=sys.stderr)
    sys.exit(1)

# Resolve a concrete UV-5R class from the directory if needed.
Radio = getattr(baofeng_uv5r, "UV5R", None) or getattr(baofeng_uv5r, "BaofengUV5R", None)
if Radio is None:
    # Fall back: first matching registered class
    matches = [c for n, c in directory.DRV_TO_RADIO.items() if "UV-5R" in n or "UV5R" in n]
    if not matches:
        print("No UV-5R driver in this CHIRP install", file=sys.stderr)
        sys.exit(1)
    Radio = matches[0]

import serial
from chirp import memmap

ser = serial.Serial(tty, baudrate=9600, timeout=1)
try:
    radio = Radio(ser)
    if op == "read":
        radio.sync_in()
        data = bytes(radio._mmap.get_packed())
        open(img, "wb").write(data)
        print(f"wrote {len(data)} bytes to {img}")
    elif op == "write":
        raw = open(img, "rb").read()
        radio._mmap = memmap.MemoryMapBytes(raw)
        radio.sync_out()
        print(f"uploaded {len(raw)} bytes; radio should reboot")
    else:
        print("op must be read|write", file=sys.stderr)
        sys.exit(2)
finally:
    ser.close()
PY
