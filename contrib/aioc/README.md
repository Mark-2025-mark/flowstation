# AIOC walkie bridge (FlowStation)

USB **All-In-One Cable** (G1LRO “red one” / [skuep/AIOC](https://github.com/skuep/AIOC)): this is **not** a radio codec. It is three USB functions:

1. **ALSA sound card** — mono mic ADC + mono speaker DAC (8–48 kHz)
2. **`ttyACM` serial** — HT programming (CHIRP) + classic PTT (`DTR=1`, `RTS=0`)
3. **HID CM108-compatible** — GPIO PTT, COS/buttons, and (fw ≥1.3) config registers

Default USB id: **`1209:7388`**. G1LRO kit ships fw **≥1.4** with HW COS options.

## Firmware capabilities (skuep ≥1.3 / 1.4, HW ≥1.2)

| Feature | How | Notes |
|--------|-----|--------|
| Dual PTT (PTT1/PTT2) | `AIOC_IOMUX0/1` | Map CM108 GPIO1–4, serial DTR/RTS combos, or **VPTT** |
| Virtual PTT (auto-key) | `VPTT_LVLCTRL` / `VPTT_TIMCTRL` | Keys TX when PC→radio audio exceeds threshold |
| Virtual COS | `VCOS_LVLCTRL` / `VCOS_TIMCTRL` | Software squelch from RX audio level / tail timing |
| Hardware COS (G1LRO) | IN1/IN2 → CM108 button | Speaker-bias or logic-level carrier detect |
| RX gain 1×–16× | `AUDIO_RX` | Match HT speaker → USB |
| TX boost on/off | `AUDIO_TX` | Mic-level vs line-level into HT |
| **Foxhunt beacon** | `FOXHUNT_*` | Morse ID, WPM, interval, volume — **standalone on USB power**, no Pi needed once stored |
| Remap USB VID:PID | `USBID` | e.g. emulate stock CM108 `0d8c:000c` |
| Store / recall / reboot | HID commands | Persist to flash; DFU for firmware updates |

Tools: [`aioc-util`](https://github.com/hrafnkelle/aioc-util), web UI https://flash.na6d.com / https://aioc-util.tf3hr.net/

## Software that already speaks AIOC

| Stack | Use |
|-------|-----|
| AllStarLink ASL3 | Simplex/hotspot node (`1209:7388` in `res_usbradio.conf`) |
| Direwolf | APRS / AX.25 with `PTT CM108` |
| CHIRP | Program Baofeng / Wouxun / etc. via ttyACM |
| Quansheng Dock / Egzumer | UV-K5 control (serial+audio) |
| VARA FM | Digital messaging with DTR PTT |
| Dual AIOC on one Pi | Full-duplex / crossband (RX AIOC COS → TX AIOC PTT) |

## What FlowStation can do with one AIOC + one HT

| Feature | Analog FM HT | DMR HT (speaker audio) |
|--------|--------------|-------------------------|
| Listen / record | Yes | Audio only (no slot/TG/ID) |
| TX / PTT (HID, serial, or VPTT) | Yes | Keys radio — **not** a DMR repeater |
| Store-and-forward parrot + hang | Yes | Audio echo only |
| Morse / courtesy beacon (SW or foxhunt FW) | Yes | Same |
| Scheduled repeater **tail/cola** test | Yes (TX burst → listen for hang) | Only analog / audio path |
| Change frequency from Pi | Only if HT has live CAT; Baofeng = CHIRP offline | Same |
| Channel scanner | Needs CAT or manual HT VFO | Same |
| True DMR same-freq dual-slot repeater | — | **No** — needs MMDVM / real repeater |
| Cross-band repeater | Needs **2 HTs + 2 AIOCs** (RX COS → TX PTT) | Audio bridge only |
| APRS digi / iGate | Direwolf on same AIOC | — |
| ASL node | Optional alongside / instead of FS parrot | — |

**Important:** AIOC ≠ TETRA ACELP codec and ≠ DMR AMBE. Those live in `tetra-codec` / the HT / an MMDVM board.

## Simultaneous with TETRA / PMR-SXceiver

AIOC is a separate USB device: it does **not** steal the SXceiver RF path. On a Pi 3B+ the limit is **CPU/RAM**, not USB exclusivity.

- Default: `parallel_with_tetra = true` — AIOC can run while TETRA is on air.
- If the box struggles: set `parallel_with_tetra = false` and use the dashboard front-end switch (TETRA ↔ PMR exclusive ↔ AIOC).

## Pi install

```bash
cd /root/flowstation   # or your clone
sudo bash contrib/aioc/install-aioc-pi.sh
# unplug/replug AIOC; new SSH session if groups changed
lsusb | grep 1209:7388
cat /proc/asound/cards
```

Optional HW-COS (G1LRO):

```bash
# from https://github.com/G1LRO/aioc-config
./aioc-util.py --enable-hwcos --store
```

## Config sketch

```toml
[aioc]
enabled = true
mode = "parrot"              # listen | parrot | beacon | tail_test
ptt_method = "cm108"         # or "serial"
cos_source = "hw"            # hw | vox | none
alsa_device = ""             # empty = auto-detect
usb_vid = "1209"
usb_pid = "7388"
hangtime_ms = 1000
beacon_interval_secs = 0
beacon_text = "VVV DE FLOW"
tail_test_interval_secs = 0
tail_test_tx_ms = 1500
tail_listen_ms = 4000
parallel_with_tetra = true
```

## EMI tip

HT TX into a stock whip can upset USB. Use ferrite on the AIOC leads / lower power / counterpoise — classic AIOC issue.
