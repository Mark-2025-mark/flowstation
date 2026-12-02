#!/usr/bin/env bash
# Install AIOC udev rules + groups on a Raspberry Pi running FlowStation.
# Safe to re-run. Does not build FlowStation itself.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
RULES_SRC="${ROOT}/99-aioc.rules"
RULES_DST="/etc/udev/rules.d/99-aioc.rules"

if [[ "$(id -u)" -ne 0 ]]; then
  echo "Re-run as root: sudo $0" >&2
  exit 1
fi

install -m 0644 "$RULES_SRC" "$RULES_DST"
udevadm control --reload-rules
udevadm trigger

# arecord/aplay drive the AIOC PCM path (no libasound link in FlowStation).
if command -v apt-get >/dev/null 2>&1; then
  if ! command -v arecord >/dev/null 2>&1 || ! command -v aplay >/dev/null 2>&1; then
    apt-get update -qq || true
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq alsa-utils || true
  fi
fi

# Groups for HID + serial (Debian/Raspberry Pi OS).
for g in plugdev dialout audio; do
  getent group "$g" >/dev/null 2>&1 || groupadd --system "$g" || true
done

# Prefer the user that owns the FlowStation tree / service.
TARGET_USER="${SUDO_USER:-${FLOWSTATION_USER:-}}"
if [[ -z "${TARGET_USER}" && -d /root/flowstation ]]; then
  TARGET_USER=root
fi
if [[ -n "${TARGET_USER}" && "${TARGET_USER}" != "root" ]]; then
  usermod -aG plugdev,dialout,audio "$TARGET_USER" || true
  echo "Added $TARGET_USER to plugdev,dialout,audio — log out/in for groups."
fi

echo "--- USB AIOC candidates (1209:7388) ---"
lsusb | grep -i '1209:7388' || echo "(none plugged — plug AIOC and re-run lsusb)"

echo "--- ALSA cards ---"
cat /proc/asound/cards 2>/dev/null || true

echo "--- hidraw / ttyACM ---"
ls -l /dev/hidraw* /dev/ttyACM* 2>/dev/null || true

echo
echo "Done. Unplug/replug AIOC if it was already connected."
echo "Then enable [aioc] in config.toml and restart flowstation."
