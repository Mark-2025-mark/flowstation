#!/usr/bin/env bash
# DEPRECATED — do not use on production Pis.
# Softvol / capture boost distorted levels; the worker applies VOX-only digital
# gain and leaves recorded PCM untouched. Capture on AIOC is typically already
# at 0 dB / max. Prefer a current FlowStation build instead of this script.
#
# Usage (legacy only):
#   sudo bash contrib/aioc/boost-aioc-capture.sh
set -euo pipefail
echo "WARNING: boost-aioc-capture.sh is deprecated — aborting. Use worker VOX gain." >&2
exit 1
# --- legacy body kept below for reference (unreachable) ---

CARD="${1:-}"
if [[ -z "$CARD" ]]; then
  # Prefer USB id 1209:7388 (AIOC)
  for i in $(seq 0 7); do
    if [[ -f "/proc/asound/card$i/usbid" ]] && grep -qi '1209:7388' "/proc/asound/card$i/usbid"; then
      CARD=$i
      break
    fi
  done
fi
if [[ -z "${CARD:-}" ]]; then
  # Fallback: card name
  CARD=$(awk -F'[][]' '/AllInOneCable|AIOC|All-In-One/{print $2; exit}' /proc/asound/cards || true)
fi
if [[ -z "${CARD:-}" ]]; then
  echo "Could not find AIOC sound card. Pass card index: $0 1" >&2
  cat /proc/asound/cards >&2 || true
  exit 1
fi

echo "==> AIOC ALSA card: $CARD"
amixer -c "$CARD" scontrols 2>/dev/null || true
amixer -c "$CARD" contents 2>/dev/null | head -80 || true

# Max every likely capture control (names vary by kernel/CM108)
boosted=0
for ctl in Mic Capture 'Mic Capture' Speaker PCM Headset 'Digital Capture' 'Capture Volume'; do
  if amixer -c "$CARD" sget "$ctl" >/dev/null 2>&1; then
    echo "==> amixer -c $CARD sset '$ctl' 100% unmute"
    amixer -c "$CARD" sset "$ctl" 100% unmute 2>/dev/null || amixer -c "$CARD" sset "$ctl" 100% 2>/dev/null || true
    boosted=1
  fi
done

ASOUND="${HOME}/.asoundrc"
[[ "$(id -u)" -eq 0 && -d /root ]] && ASOUND=/root/.asoundrc
echo "==> softvol pcm 'aiocgain' → $ASOUND"
# Idempotent: rewrite our block
tmp=$(mktemp)
if [[ -f "$ASOUND" ]]; then
  awk '
    BEGIN{skip=0}
    /^# BEGIN flowstation-aioc-gain/{skip=1; next}
    /^# END flowstation-aioc-gain/{skip=0; next}
    !skip{print}
  ' "$ASOUND" > "$tmp"
else
  : > "$tmp"
fi
cat >> "$tmp" <<EOF
# BEGIN flowstation-aioc-gain
pcm.aiocgain {
  type softvol
  slave.pcm "plughw:${CARD},0"
  control {
    name "AIOCGain"
    card ${CARD}
  }
  min_dB -5.0
  max_dB 40.0
  resolution 100
}
# END flowstation-aioc-gain
EOF
mv "$tmp" "$ASOUND"
chmod 644 "$ASOUND"

# Instantiate control by opening the pcm once (ignore record failure)
timeout 1 arecord -q -D aiocgain -f S16_LE -r 8000 -c 1 -d 1 /dev/null 2>/dev/null || true
amixer -c "$CARD" sset AIOCGain 85% 2>/dev/null || amixer -c "$CARD" sset AIOCGain 80 2>/dev/null || true

echo
echo "Done (mixer boosted=$boosted)."
echo "In FlowStation → AIOC Walkie → Advanced → ALSA device, set:"
echo "  aiocgain"
echo "Save, wait ~2s, talk on the other HT — COS should flip on and parrot TX after hangtime."
echo "Also: RT3S on analog channel, volume UP, walkie VOX OFF."
echo
echo "Quick check (speak into the other HT while this runs):"
echo "  arecord -D aiocgain -f S16_LE -r 8000 -c 1 -d 3 /tmp/aioc-test.raw && ls -l /tmp/aioc-test.raw"
