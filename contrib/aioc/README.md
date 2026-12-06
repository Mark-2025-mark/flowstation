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

## Target radios: Baofeng UV-5R + Retevis RT3S

This is the intended FlowStation AIOC pair.

### Baofeng UV-5R (primary AIOC radio)

| Item | Detail |
|------|--------|
| Connector | Kenwood/Baofeng **K1** (2.5 + 3.5 mm) — native AIOC fit |
| Mode | Analog FM only |
| HW COS (G1LRO red) | Bridge **SPK COS** pad; `aioc-util --enable-hwcos --store` |
| Programming | **CHIRP via AIOC `ttyACM`** (AIOC = programming cable) |
| Best uses | Loro, baliza/foxhunt, test cola de rpt, APRS/Direwolf, nodo ASL, monitor |

EMI tip: UV-5R + stock whip can upset USB on TX — ferrite / lower power / counterpoise.

### Retevis RT3S (DMR + analog)

| Item | Detail |
|------|--------|
| Connector | Same **K1** jack for speaker/mic — AIOC audio + PTT work in **analog FM** |
| DMR path | AIOC only hears/speaks **decoded speaker audio** — no slot/TG/ID/color code |
| Programming | **Not via AIOC serial.** RT3S uses its OEM USB cable (USB inside the radio / CPS). Keep the Retevis cable for codeplugs |
| Best uses | (1) Analog FM channel with AIOC for parrot/crossband; (2) DMR as a normal handheld while UV-5R+AIOC runs the Pi node; (3) with a **second AIOC**, analog crossband UV-5R ↔ RT3S |
| Parrot tip | RT3S must be on an **analog** channel (not DMR), volume up, same freq as the talker. Set `cos_source = "vox"` (default). AIOC parrot is **not** the SXceiver PMR Repeater page |

### Recommended station layout

```
Pi + FlowStation + SXceiver (TETRA / PMR446)
        │
        └── AIOC #1 ── UV-5R     ← loro / cola / APRS / ASL (analog)
RT3S (hand)                  ← DMR network / talkgroups (own cable for CPS)
optional AIOC #2 ── RT3S analog  ← crossband bridge to UV-5R
```

Do **not** expect AIOC to turn the RT3S into a DMR repeater. For DMR hotspot/repeater use an **MMDVM** (or a commercial DMR repeater), not speaker-mic audio.

## Simultaneous with TETRA / PMR-SXceiver

AIOC is a separate USB device: it does **not** steal the SXceiver RF path. On a Pi 3B+ the limit is **CPU/RAM**, not USB exclusivity.

- Default: `parallel_with_tetra = true` — AIOC can run while TETRA is on air.
- If the box struggles: set `parallel_with_tetra = false` and use the dashboard front-end switch (TETRA ↔ PMR exclusive ↔ AIOC).

## Local TETRA ↔ analog bridge (no internet)

Dashboard page **AIOC Walkie** exposes the checkboxes:

| Flag | Meaning |
|------|---------|
| `parallel_with_tetra` | Keep USB AIOC up while TETRA/SXceiver is on |
| `bridge_tetra_local` | Master: cross-link this cell’s TETRA audio with AIOC |
| `bridge_analog_to_tetra` | COS/RX on HT → local TETRA group (`bridge_gssi`) |
| `bridge_tetra_to_analog` | Local TETRA RX → AIOC PTT/TX on the HT |
| `bridge_local_only` | **Forced true** when bridging — never Brew / never internet |
| `bridge_issi` / `bridge_gssi` | Virtual talker ISSI + local group (GSSI required if bridge on) |

**Pi readiness today**

| Piece | Ready? |
|-------|--------|
| udev + `install-aioc-pi.sh` (+ `alsa-utils`) | Yes |
| `[aioc]` config + USB probe | Yes |
| Dashboard **AIOC Walkie** (all modes + live status) | Yes |
| **listen / parrot (loro) / beacon / tail_test** | Yes — ALSA `arecord`/`aplay` + HID/serial PTT |
| Local TETRA bridge + ACELP bus | Yes — PCM always; ACELP with `--features asterisk`; inject on active DL circuit |
| Crossband (2× AIOC) | Partial — falls back to parrot on one AIOC |
| Foxhunt Morse on USB power alone | AIOC **firmware** (`aioc-util`), not FlowStation |
| Dual path: Baofeng UV-5R vs RT3S | Yes — `radio_profile` |
| UV-5R CHIRP codeplug read/select/write+reboot | Yes (`contrib/aioc/uv5r_clone.sh` + dashboard) |
| RT3S + RadioFoundry remote (VFO/A-B/PTT/freq) | Yes — Hamlib NET rigctl from dashboard |
| RT3S firmware wizard (backup / RF / stock) | Yes — needs `rfoundry` or web installer; DFU = PTT+SK1 (not AIOC) |
| Codeplug converter + radio limits | Yes — dashboard **Codeplug Convert** |

### Radio profiles

| `radio_profile` | Focus |
|-----------------|--------|
| `baofeng_uv5r` | AIOC **PTT / listen** + local TETRA bridge + CHIRP-compatible codeplug (no live A/B; write reboots) |
| `rt3s_stock` | Full AIOC modes as today (audio-only on DMR) |
| `rt3s_radiofoundry` | Same AIOC audio + RadioFoundry host for remote control |

**RadioFoundry privacy:** Amateur builds omit Basic Privacy / AES-256. Full and Commercial can include Basic Privacy (scramble) and AES-256 voice — check local band rules; IDs/TG stay visible with AES.

### Firmware wizard (RT3S ↔ RadioFoundry)

Yes, FlowStation can orchestrate: probe USB DFU → backup → install RadioFoundry → restore stock — via dashboard **Firmware wizard** + `contrib/aioc/rt3s_firmware.sh` (`rfoundry` when installed, else use [radiofoundry.org](https://radiofoundry.org) web installer).

| Step | How |
|------|-----|
| Detect model / DFU | USB `0483:DF11` (“Digital Radio in USB mode”) |
| Backup | `rfoundry backup` → `rf_backup_dir` |
| Stock file | Keep a supported Retevis/TYT `.bin` (`rf_stock_firmware_path`) for codec/key + rollback |
| Install RadioFoundry | Put radio in DFU, then `install_rf` |
| Restore stock | DFU + `restore_stock` with the same `.bin` |

**AIOC cannot enter HT DFU.** DFU = hold **PTT + SK1** at power-on on the **radio USB/programming cable**. AIOC DFU only reflashs the cable MCU (`1209:7388`).

Rebuild FlowStation after pulling this code (`cargo build --release -j1`, keep `--features asterisk` if you already use SIP).

## Parrot hears audio (RMS moves) but never TX

1. RT3S on **analog** channel, **volume UP**, walkie **VOX OFF**.
2. Do **not** use `boost-aioc-capture.sh` / softvol — capture is already hot; digital gain is VOX-only inside the worker.
3. Confirm PTT backend shows `hid+serial:…` (probe must find `/dev/ttyACM*` for this VID:PID). If only `hid:…`, serial PTT is missing.
4. Watch `journalctl -u flowstation -f` for `AIOC VOX/COS`, `parrot TX start`, `AIOC PTT`.

## Tetra Live Monitor (port 5000) — DASH FLOW

TLM only unlocks **DASH FLOW** / `/flow-iframe/` when **`flowstation.service`** (or `miurastation.service`) is **systemd-active**. Starting with `nohup ./bluestation-bs …` leaves the message:

> Solo disponible cuando FLOWSTATION / MIURASTATION es la estación activa

Without a rebuild:

```bash
cd /root/flowstation
sudo bash contrib/aioc/activate-flow-for-tlm.sh
# then refresh http://<pi>:5000/flow-dash  (or /flow-iframe/)
```

## Pi install / full update (low RAM)

One shot (swap ~2G, `cargo -j1 --features asterisk`, restart):

```bash
cd /root/flowstation   # or your clone
sudo bash contrib/aioc/install-flowstation-pi.sh
```

AIOC udev only:

```bash
cd /root/flowstation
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
mode = "parrot"              # listen | parrot | beacon | tail_test | bridge | crossband
ptt_method = "cm108"         # or "serial"
cos_source = "vox"           # vox (recommended) | hw (HID/SPK COS + VOX fallback) | none
alsa_device = ""             # empty = auto-detect
usb_vid = "1209"
usb_pid = "7388"
hangtime_ms = 1000
beacon_interval_secs = 0     # e.g. 600 for 10 min Morse ID
beacon_text = "VVV DE FLOW"
tail_test_interval_secs = 0  # e.g. 3600 hourly cola probe
tail_test_tx_ms = 1500
tail_listen_ms = 4000
parallel_with_tetra = true
bridge_tetra_local = false
bridge_analog_to_tetra = true
bridge_tetra_to_analog = true
bridge_local_only = true
bridge_issi = 900001
bridge_gssi = 0              # set to a local group when bridging
radio_profile = "baofeng_uv5r"  # or rt3s_stock / rt3s_radiofoundry
codeplug_tty = ""
codeplug_image_path = "/var/lib/flowstation/uv5r-codeplug.img"
rf_host = ""                 # set when using rt3s_radiofoundry
rf_http_port = 80
rf_rigctl_port = 4532
rf_usrp_port = 34001
rf_build_profile = "amateur" # amateur | full | commercial
rf_stock_firmware_path = ""  # path to manufacturer .bin
rf_backup_dir = "/var/lib/flowstation/rt3s-backup"
```

### Modes quick guide

| Mode | Behaviour |
|------|-----------|
| `listen` | Monitor COS / RMS only |
| `parrot` | Record while COS, wait hangtime, TX playback (loro). No auto Morse — set `beacon_interval_secs = 0` |
| `beacon` | Periodic Morse over PTT only when `beacon_interval_secs > 0` |
| `tail_test` | TX tone burst, then listen for repeater hang |
| `bridge` | Same as parrot + local TETRA bridge flags |
| `crossband` | Intended RX-AIOC→TX-AIOC; one cable ≈ parrot |


## EMI tip

HT TX into a stock whip can upset USB. Use ferrite on the AIOC leads / lower power / counterpoise — classic AIOC issue.
