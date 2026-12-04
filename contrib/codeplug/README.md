# Codeplug converter (FlowStation)

Upload a codeplug / channel list on the dashboard (**Codeplug Convert**), filter it, and export for another radio.

## Pipeline

```
source (CHIRP CSV | UV-5R .img | generic CSV)
  → universal channels
  → band filter (all | VHF 136–174 | UHF 400–520)
  → mode filter (all | analog_only | digital_only)
  → target (CHIRP CSV | UV-5R .img | Motorola CPS CSV | DM9100 CPS CSV | JSON)
```

## Radio limits (mandatory)

The converter always applies a **target radio profile**. Examples:

| Radio | max channels | max contacts | Notes |
|-------|-------------|--------------|-------|
| Baofeng UV-5R | 128 | 0 (N/A) | Analog only; digital dropped |
| Motorola VHF | 1000 | 1000 | VHF band forced when profile selected |
| Hongkaide DM9100 | 4000 | **1000** | Never packs 1500 contacts into a 1000 slot |
| Retevis RT3S | ~3000 | ~10000 | Stock CPS-class ceilings |

Overflow is **truncated with a warning** — never written past the limit (avoids CPS reject / brick risk).

## What works today

| Path | Status |
|------|--------|
| CHIRP CSV → filter → CHIRP CSV | Yes |
| UV-5R image → filter → UV-5R / CHIRP | Yes (analog memories) |
| → Motorola CPS **CSV** (for CPS Import) | Yes (column map may need tweak per CPS version) |
| → Hongkaide DM9100 CPS **CSV** | Stub headers — bring a CPS “Export channels” sample to lock columns |
| Native Motorola `.hex` / `.eeh` binary | Not yet |
| Native DM9100 CPS binary | Not yet (proprietary; needs sample reverse-engineering) |

## Examples

- **Motorola VHF only:** source CHIRP/RT3S CSV → band `vhf` → target `motorola_cps_csv` → Import in CPS.
- **Baofeng UV-5R (no digital):** source DMR CSV → mode `analog_only` → target `uv5r_img` → write with AIOC/CHIRP.
- **DM9100:** same filters → `dm9100_cps_csv` → Import in Hongkaide CPS (adjust columns if needed).

## API

- `GET /api/codeplug/formats`
- `POST /api/codeplug/convert` with `content_text` or `content_base64`, plus `source_format`, `target_format`, `band`, `mode`.
