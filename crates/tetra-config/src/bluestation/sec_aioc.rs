use serde::Deserialize;
use toml::Value;

/// USB AIOC (G1LRO / skuep) walkie bridge — audio + PTT/COS over USB.
///
/// The AIOC is a **USB sound card + HID (CM108-style) PTT/COS + ttyACM**.
/// It does **not** retune the HT by itself; frequency/mode live in the radio.
/// Analog FM (and DMR *audio-only* rebroadcast) are in scope; a true DMR
/// timeslot/TG repeater needs MMDVM-class hardware, not speaker-mic audio.
#[derive(Debug, Clone)]
pub struct CfgAioc {
    pub enabled: bool,
    /// `listen` | `parrot` | `beacon` | `tail_test`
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
    /// 0 = beacon off. Morse/CW courtesy over PTT when idle.
    pub beacon_interval_secs: u32,
    pub beacon_text: String,
    /// 0 = off. Periodic TX burst then listen for repeater hang/tail.
    pub tail_test_interval_secs: u32,
    pub tail_test_tx_ms: u32,
    pub tail_listen_ms: u32,
    /// When true, AIOC may run while TETRA/SXceiver is up (separate USB path).
    /// When false, enabling AIOC requests exclusive front-end (dashboard switch).
    pub parallel_with_tetra: bool,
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
            beacon_interval_secs: 0,
            beacon_text: default_beacon_text(),
            tail_test_interval_secs: 0,
            tail_test_tx_ms: default_tail_test_tx_ms(),
            tail_listen_ms: default_tail_listen_ms(),
            parallel_with_tetra: default_parallel(),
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
    "hw".to_string()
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

pub fn apply_aioc_patch(src: CfgAiocDto) -> Result<CfgAioc, String> {
    if !src.extra.is_empty() {
        let keys: Vec<_> = src.extra.keys().collect();
        return Err(format!("aioc: unrecognized fields {keys:?}"));
    }
    let mode = src.mode.trim().to_ascii_lowercase();
    match mode.as_str() {
        "listen" | "parrot" | "beacon" | "tail_test" => {}
        _ => {
            return Err(
                "aioc: mode must be \"listen\", \"parrot\", \"beacon\" or \"tail_test\"".into(),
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
    Ok(CfgAioc {
        enabled: src.enabled,
        mode,
        ptt_method: ptt,
        cos_source: cos,
        alsa_device: src.alsa_device.trim().to_string(),
        usb_vid: vid,
        usb_pid: pid,
        hangtime_ms: src.hangtime_ms,
        beacon_interval_secs: src.beacon_interval_secs.min(86_400),
        beacon_text: src.beacon_text.trim().chars().take(64).collect(),
        tail_test_interval_secs: src.tail_test_interval_secs.min(86_400),
        tail_test_tx_ms: src.tail_test_tx_ms.clamp(200, 10_000),
        tail_listen_ms: src.tail_listen_ms.clamp(500, 30_000),
        parallel_with_tetra: src.parallel_with_tetra,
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
        assert_eq!(cfg.usb_vid, "1209");
        assert_eq!(cfg.usb_pid, "7388");
        assert!(cfg.parallel_with_tetra);
    }

    #[test]
    fn rejects_bad_mode() {
        let mut dto = CfgAiocDto::default();
        dto.mode = "dmr_slot_magic".into();
        assert!(apply_aioc_patch(dto).unwrap_err().contains("mode"));
    }
}
