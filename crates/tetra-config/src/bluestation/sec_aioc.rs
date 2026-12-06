use serde::Deserialize;
use toml::Value;

/// USB AIOC (G1LRO / skuep) walkie bridge — audio + PTT/COS over USB.
///
/// The AIOC is a **USB sound card + HID (CM108-style) PTT/COS + ttyACM**.
/// It does **not** retune the HT by itself; frequency/mode live in the radio.
/// Analog FM (and DMR *audio-only* rebroadcast) are in scope; a true DMR
/// timeslot/TG repeater needs MMDVM-class hardware, not speaker-mic audio.
///
/// `bridge_tetra_local` cross-links UV-5R (AIOC) audio with the **local** TETRA
/// cell only — never Brew / internet.
#[derive(Debug, Clone)]
pub struct CfgAioc {
    pub enabled: bool,
    /// `listen` | `parrot` | `beacon` | `tail_test` | `bridge` | `crossband`
    pub mode: String,
    /// `cm108` (HID) or `serial` (DTR=1 / RTS=0 on ttyACM).
    pub ptt_method: String,
    /// `hw` (HID/COS pin), `vox` (energy on RX audio), or `none`.
    pub cos_source: String,
    /// ALSA capture/playback hint, e.g. `plughw:CARD=AIOC,DEV=0` or empty = auto.
    pub alsa_device: String,
    /// USB ids (hex strings without 0x). Default G1LRO/skuep AIOC.
    pub usb_vid: String,
    pub usb_pid: String,
    pub hangtime_ms: u32,
    /// Explicit opt-in for Morse beacon TX. Default false so an existing
    /// `beacon_interval_secs > 0` in config.toml never transmits by itself.
    pub beacon_enabled: bool,
    /// Interval when `beacon_enabled` and `mode = "beacon"`. 0 = never.
    pub beacon_interval_secs: u32,
    pub beacon_text: String,
    /// 0 = off. Periodic TX burst then listen for repeater hang/tail.
    pub tail_test_interval_secs: u32,
    pub tail_test_tx_ms: u32,
    pub tail_listen_ms: u32,
    /// When true, AIOC may run while TETRA/SXceiver is up (separate USB path).
    /// When false, enabling AIOC requests exclusive front-end (dashboard switch).
    pub parallel_with_tetra: bool,
    /// Master switch: local TETRA ↔ analog (AIOC) audio bridge.
    pub bridge_tetra_local: bool,
    /// Analog/VHF RX (COS) → encode into local TETRA group.
    pub bridge_analog_to_tetra: bool,
    /// Local TETRA RX → AIOC TX / PTT on the HT.
    pub bridge_tetra_to_analog: bool,
    /// Force local-only (no Brew / no internet). Always recommended; default true.
    pub bridge_local_only: bool,
    /// Virtual ISSI that owns the bridge talker identity on TETRA.
    pub bridge_issi: u32,
    /// Local GSSI to bridge onto (must be a group on this cell). 0 = unset.
    pub bridge_gssi: u32,
    /// Which HT + control path: `baofeng_uv5r` (AIOC PTT/listen + CHIRP clone),
    /// `rt3s_stock` (AIOC audio only), `rt3s_radiofoundry` (USB/IP remote control).
    pub radio_profile: String,
    /// Serial device for UV-5R clone (empty = first ttyACM from AIOC probe).
    pub codeplug_tty: String,
    /// Cached CHIRP-compatible UV-5R image path (read/edit/write cycle).
    pub codeplug_image_path: String,
    /// RadioFoundry host (IP or `rfoundry-….local`). Empty = unset.
    pub rf_host: String,
    pub rf_http_port: u16,
    pub rf_rigctl_port: u16,
    pub rf_usrp_port: u16,
    /// Expected RF image: `amateur` (no privacy/AES) | `full` | `commercial`.
    pub rf_build_profile: String,
    /// Manufacturer stock firmware .bin (codec/key + rollback).
    pub rf_stock_firmware_path: String,
    /// Directory for RT3S / RadioFoundry backups.
    pub rf_backup_dir: String,
}

impl Default for CfgAioc {
    fn default() -> Self {
        apply_aioc_patch(CfgAiocDto::default()).expect("default aioc config must be valid")
    }
}

#[derive(Deserialize)]
pub struct CfgAiocDto {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default = "default_ptt_method")]
    pub ptt_method: String,
    #[serde(default = "default_cos_source")]
    pub cos_source: String,
    #[serde(default)]
    pub alsa_device: String,
    #[serde(default = "default_usb_vid")]
    pub usb_vid: String,
    #[serde(default = "default_usb_pid")]
    pub usb_pid: String,
    #[serde(default = "default_hangtime_ms")]
    pub hangtime_ms: u32,
    #[serde(default)]
    pub beacon_enabled: bool,
    #[serde(default)]
    pub beacon_interval_secs: u32,
    #[serde(default = "default_beacon_text")]
    pub beacon_text: String,
    #[serde(default)]
    pub tail_test_interval_secs: u32,
    #[serde(default = "default_tail_test_tx_ms")]
    pub tail_test_tx_ms: u32,
    #[serde(default = "default_tail_listen_ms")]
    pub tail_listen_ms: u32,
    #[serde(default = "default_parallel")]
    pub parallel_with_tetra: bool,
    #[serde(default)]
    pub bridge_tetra_local: bool,
    #[serde(default = "default_true")]
    pub bridge_analog_to_tetra: bool,
    #[serde(default = "default_true")]
    pub bridge_tetra_to_analog: bool,
    #[serde(default = "default_true")]
    pub bridge_local_only: bool,
    #[serde(default = "default_bridge_issi")]
    pub bridge_issi: u32,
    #[serde(default)]
    pub bridge_gssi: u32,
    #[serde(default = "default_radio_profile")]
    pub radio_profile: String,
    #[serde(default)]
    pub codeplug_tty: String,
    #[serde(default = "default_codeplug_path")]
    pub codeplug_image_path: String,
    #[serde(default)]
    pub rf_host: String,
    #[serde(default = "default_rf_http_port")]
    pub rf_http_port: u16,
    #[serde(default = "default_rf_rigctl_port")]
    pub rf_rigctl_port: u16,
    #[serde(default = "default_rf_usrp_port")]
    pub rf_usrp_port: u16,
    #[serde(default = "default_rf_build")]
    pub rf_build_profile: String,
    #[serde(default)]
    pub rf_stock_firmware_path: String,
    #[serde(default = "default_rf_backup_dir")]
    pub rf_backup_dir: String,

    #[serde(flatten)]
    pub extra: std::collections::HashMap<String, Value>,
}

impl Default for CfgAiocDto {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_mode(),
            ptt_method: default_ptt_method(),
            cos_source: default_cos_source(),
            alsa_device: String::new(),
            usb_vid: default_usb_vid(),
            usb_pid: default_usb_pid(),
            hangtime_ms: default_hangtime_ms(),
            beacon_enabled: false,
            beacon_interval_secs: 0,
            beacon_text: default_beacon_text(),
            tail_test_interval_secs: 0,
            tail_test_tx_ms: default_tail_test_tx_ms(),
            tail_listen_ms: default_tail_listen_ms(),
            parallel_with_tetra: default_parallel(),
            bridge_tetra_local: false,
            bridge_analog_to_tetra: true,
            bridge_tetra_to_analog: true,
            bridge_local_only: true,
            bridge_issi: default_bridge_issi(),
            bridge_gssi: 0,
            radio_profile: default_radio_profile(),
            codeplug_tty: String::new(),
            codeplug_image_path: default_codeplug_path(),
            rf_host: String::new(),
            rf_http_port: default_rf_http_port(),
            rf_rigctl_port: default_rf_rigctl_port(),
            rf_usrp_port: default_rf_usrp_port(),
            rf_build_profile: default_rf_build(),
            rf_stock_firmware_path: String::new(),
            rf_backup_dir: default_rf_backup_dir(),
            extra: Default::default(),
        }
    }
}

fn default_mode() -> String {
    "parrot".to_string()
}
fn default_ptt_method() -> String {
    "cm108".to_string()
}
fn default_cos_source() -> String {
    // VOX works on stock AIOC+HT without G1LRO SPK-COS / firmware VCOS.
    // `hw` still falls back to VOX in the worker when HID COS never asserts.
    "vox".to_string()
}
fn default_usb_vid() -> String {
    "1209".to_string()
}
fn default_usb_pid() -> String {
    "7388".to_string()
}
fn default_hangtime_ms() -> u32 {
    1000
}
fn default_beacon_text() -> String {
    "VVV DE FLOW".to_string()
}
fn default_tail_test_tx_ms() -> u32 {
    1500
}
fn default_tail_listen_ms() -> u32 {
    4000
}
fn default_parallel() -> bool {
    true
}
fn default_true() -> bool {
    true
}
fn default_bridge_issi() -> u32 {
    900_001
}
fn default_radio_profile() -> String {
    "baofeng_uv5r".to_string()
}
fn default_codeplug_path() -> String {
    "/var/lib/flowstation/uv5r-codeplug.img".to_string()
}
fn default_rf_http_port() -> u16 {
    80
}
fn default_rf_rigctl_port() -> u16 {
    4532
}
fn default_rf_usrp_port() -> u16 {
    34001
}
fn default_rf_build() -> String {
    "amateur".to_string()
}
fn default_rf_backup_dir() -> String {
    "/var/lib/flowstation/rt3s-backup".to_string()
}

pub fn apply_aioc_patch(src: CfgAiocDto) -> Result<CfgAioc, String> {
    if !src.extra.is_empty() {
        let keys: Vec<_> = src.extra.keys().collect();
        return Err(format!("aioc: unrecognized fields {keys:?}"));
    }
    let mode = src.mode.trim().to_ascii_lowercase();
    match mode.as_str() {
        "listen" | "parrot" | "beacon" | "tail_test" | "bridge" | "crossband" => {}
        _ => {
            return Err(
                "aioc: mode must be \"listen\", \"parrot\", \"beacon\", \"tail_test\", \"bridge\" or \"crossband\""
                    .into(),
            )
        }
    }
    let ptt = src.ptt_method.trim().to_ascii_lowercase();
    if ptt != "cm108" && ptt != "serial" {
        return Err("aioc: ptt_method must be \"cm108\" or \"serial\"".into());
    }
    let cos = src.cos_source.trim().to_ascii_lowercase();
    if cos != "hw" && cos != "vox" && cos != "none" {
        return Err("aioc: cos_source must be \"hw\", \"vox\" or \"none\"".into());
    }
    let vid = src.usb_vid.trim().to_ascii_lowercase();
    let pid = src.usb_pid.trim().to_ascii_lowercase();
    if u16::from_str_radix(&vid, 16).is_err() || u16::from_str_radix(&pid, 16).is_err() {
        return Err("aioc: usb_vid/usb_pid must be hex (e.g. 1209 / 7388)".into());
    }
    if src.hangtime_ms < 50 || src.hangtime_ms > 30_000 {
        return Err("aioc: hangtime_ms must be 50..=30000".into());
    }
    if src.bridge_issi == 0 || src.bridge_issi > 16_777_215 {
        return Err("aioc: bridge_issi must be a valid ISSI 1..=16777215".into());
    }
    if src.bridge_gssi > 16_777_215 {
        return Err("aioc: bridge_gssi must be 0..=16777215".into());
    }
    if src.bridge_tetra_local && src.bridge_gssi == 0 {
        return Err(
            "aioc: bridge_tetra_local requires bridge_gssi (local group) to be set".into(),
        );
    }
    if src.bridge_tetra_local && !src.bridge_analog_to_tetra && !src.bridge_tetra_to_analog {
        return Err(
            "aioc: bridge_tetra_local needs at least one direction (analog→TETRA or TETRA→analog)"
                .into(),
        );
    }
    // Local-only is mandatory when bridging: never leak AIOC audio to Brew/net.
    let bridge_local_only = if src.bridge_tetra_local {
        true
    } else {
        src.bridge_local_only
    };
    let profile = src.radio_profile.trim().to_ascii_lowercase();
    match profile.as_str() {
        "baofeng_uv5r" | "rt3s_stock" | "rt3s_radiofoundry" => {}
        _ => {
            return Err(
                "aioc: radio_profile must be \"baofeng_uv5r\", \"rt3s_stock\" or \"rt3s_radiofoundry\""
                    .into(),
            )
        }
    }
    let rf_build = src.rf_build_profile.trim().to_ascii_lowercase();
    match rf_build.as_str() {
        "amateur" | "full" | "commercial" => {}
        _ => {
            return Err("aioc: rf_build_profile must be \"amateur\", \"full\" or \"commercial\"".into())
        }
    }
    if src.rf_http_port == 0 || src.rf_rigctl_port == 0 || src.rf_usrp_port == 0 {
        return Err("aioc: RadioFoundry ports cannot be 0".into());
    }
    Ok(CfgAioc {
        enabled: src.enabled,
        mode,
        ptt_method: ptt,
        cos_source: cos,
        alsa_device: src.alsa_device.trim().to_string(),
        usb_vid: vid,
        usb_pid: pid,
        hangtime_ms: src.hangtime_ms,
        beacon_enabled: src.beacon_enabled,
        beacon_interval_secs: src.beacon_interval_secs.min(86_400),
        beacon_text: src.beacon_text.trim().chars().take(64).collect(),
        tail_test_interval_secs: src.tail_test_interval_secs.min(86_400),
        tail_test_tx_ms: src.tail_test_tx_ms.clamp(200, 10_000),
        tail_listen_ms: src.tail_listen_ms.clamp(500, 30_000),
        parallel_with_tetra: src.parallel_with_tetra,
        bridge_tetra_local: src.bridge_tetra_local,
        bridge_analog_to_tetra: src.bridge_analog_to_tetra,
        bridge_tetra_to_analog: src.bridge_tetra_to_analog,
        bridge_local_only,
        bridge_issi: src.bridge_issi,
        bridge_gssi: src.bridge_gssi,
        radio_profile: profile,
        codeplug_tty: src.codeplug_tty.trim().to_string(),
        codeplug_image_path: {
            let p = src.codeplug_image_path.trim();
            if p.is_empty() {
                default_codeplug_path()
            } else {
                p.to_string()
            }
        },
        rf_host: src.rf_host.trim().to_string(),
        rf_http_port: src.rf_http_port,
        rf_rigctl_port: src.rf_rigctl_port,
        rf_usrp_port: src.rf_usrp_port,
        rf_build_profile: rf_build,
        rf_stock_firmware_path: src.rf_stock_firmware_path.trim().to_string(),
        rf_backup_dir: {
            let p = src.rf_backup_dir.trim();
            if p.is_empty() { default_rf_backup_dir() } else { p.to_string() }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_ok() {
        let cfg = CfgAioc::default();
        assert!(!cfg.enabled);
        assert_eq!(cfg.mode, "parrot");
        assert!(!cfg.bridge_tetra_local);
        assert!(cfg.parallel_with_tetra);
        assert!(cfg.bridge_local_only);
        assert_eq!(cfg.bridge_issi, 900_001);
        assert_eq!(cfg.radio_profile, "baofeng_uv5r");
        assert_eq!(cfg.rf_build_profile, "amateur");
        assert!(!cfg.beacon_enabled);
    }

    #[test]
    fn beacon_interval_alone_does_not_enable_tx() {
        let mut dto = CfgAiocDto::default();
        dto.beacon_interval_secs = 10;
        dto.beacon_text = "VVV DE FLOW".into();
        dto.mode = "beacon".into();
        let cfg = apply_aioc_patch(dto).unwrap();
        assert!(!cfg.beacon_enabled);
        assert_eq!(cfg.beacon_interval_secs, 10);
    }

    #[test]
    fn bridge_requires_gssi() {
        let mut dto = CfgAiocDto::default();
        dto.bridge_tetra_local = true;
        dto.bridge_gssi = 0;
        assert!(apply_aioc_patch(dto).unwrap_err().contains("bridge_gssi"));
    }

    #[test]
    fn bridge_ok_with_gssi() {
        let mut dto = CfgAiocDto::default();
        dto.bridge_tetra_local = true;
        dto.bridge_gssi = 9001;
        dto.mode = "bridge".into();
        let cfg = apply_aioc_patch(dto).unwrap();
        assert!(cfg.bridge_tetra_local);
        assert!(cfg.bridge_local_only);
        assert_eq!(cfg.bridge_gssi, 9001);
    }
}
