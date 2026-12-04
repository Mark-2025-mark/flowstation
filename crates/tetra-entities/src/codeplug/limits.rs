//! Per-radio capability ceilings for safe codeplug conversion.
//!
//! Never emit more channels/contacts/zones than the target can hold.
//! Truncation is intentional — overflowing a CPS write can brick or reject
//! the plug; better to warn and cut at the documented limit.

use serde::{Deserialize, Serialize};

use super::model::{BandFilter, ChannelMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetRadio {
    /// Generic — no hard caps beyond optional request max_channels.
    Generic,
    BaofengUv5r,
    /// Retevis RT3S / TYT MD-UV380 class (stock CPS-ish limits).
    RetevisRt3s,
    /// Motorola CPS VHF mobile/portable (conservative common ceilings).
    MotorolaVhf,
    /// Hongkaide / Zastone DM9100.
    HongkaideDm9100,
}

impl TargetRadio {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::BaofengUv5r => "baofeng_uv5r",
            Self::RetevisRt3s => "retevis_rt3s",
            Self::MotorolaVhf => "motorola_vhf",
            Self::HongkaideDm9100 => "hongkaide_dm9100",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "baofeng_uv5r" | "uv5r" | "baofeng" => Self::BaofengUv5r,
            "retevis_rt3s" | "rt3s" | "md_uv380" | "mduv380" => Self::RetevisRt3s,
            "motorola_vhf" | "motorola" | "moto" => Self::MotorolaVhf,
            "hongkaide_dm9100" | "dm9100" | "hongkaide" => Self::HongkaideDm9100,
            _ => Self::Generic,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RadioLimits {
    pub radio: String,
    pub label: String,
    /// Hard max memories / channels.
    pub max_channels: u16,
    /// Digital contact book (0 = N/A / analog-only radio).
    pub max_contacts: u16,
    pub max_zones: u16,
    pub max_rx_groups: u16,
    pub max_name_chars: u8,
    pub supports_digital: bool,
    pub supports_analog: bool,
    /// Preferred band filter when converting “for this radio”.
    pub preferred_band: BandFilter,
    /// Absolute RX range this profile will keep (Hz).
    pub rx_min_hz: u32,
    pub rx_max_hz: u32,
    pub notes: String,
}

impl RadioLimits {
    pub fn for_radio(radio: TargetRadio) -> Self {
        match radio {
            TargetRadio::Generic => Self {
                radio: radio.as_str().into(),
                label: "Generic (no hard caps)".into(),
                max_channels: 4096,
                max_contacts: 10000,
                max_zones: 256,
                max_rx_groups: 256,
                max_name_chars: 16,
                supports_digital: true,
                supports_analog: true,
                preferred_band: BandFilter::All,
                rx_min_hz: 136_000_000,
                rx_max_hz: 520_000_000,
                notes: "No radio-specific ceiling — still apply band/mode filters you choose.".into(),
            },
            TargetRadio::BaofengUv5r => Self {
                radio: radio.as_str().into(),
                label: "Baofeng UV-5R".into(),
                max_channels: 128,
                max_contacts: 0,
                max_zones: 0,
                max_rx_groups: 0,
                max_name_chars: 7,
                supports_digital: false,
                supports_analog: true,
                preferred_band: BandFilter::All,
                rx_min_hz: 136_000_000,
                rx_max_hz: 174_000_000, // VHF half; UV-5R also does UHF — widen below
                notes: "128 analog memories, no DMR contacts. Dual-band: converter keeps 136–174 and 400–520.".into(),
            },
            TargetRadio::RetevisRt3s => Self {
                radio: radio.as_str().into(),
                label: "Retevis RT3S / MD-UV380".into(),
                max_channels: 3000,
                max_contacts: 10000,
                max_zones: 250,
                max_rx_groups: 250,
                max_name_chars: 16,
                supports_digital: true,
                supports_analog: true,
                preferred_band: BandFilter::All,
                rx_min_hz: 136_000_000,
                rx_max_hz: 480_000_000,
                notes: "Stock CPS class limits (~3k channels / 10k contacts). Do not exceed when writing.".into(),
            },
            TargetRadio::MotorolaVhf => Self {
                radio: radio.as_str().into(),
                label: "Motorola VHF (CPS CSV)".into(),
                // Conservative common CPS ceilings; many portables are 160–1000 channels.
                max_channels: 1000,
                max_contacts: 1000,
                max_zones: 50,
                max_rx_groups: 50,
                max_name_chars: 16,
                supports_digital: true,
                supports_analog: true,
                preferred_band: BandFilter::Vhf,
                rx_min_hz: 136_000_000,
                rx_max_hz: 174_000_000,
                notes: "VHF-only pass + max 1000 channels/contacts (typical CPS). Truncates with warning if source is larger.".into(),
            },
            TargetRadio::HongkaideDm9100 => Self {
                radio: radio.as_str().into(),
                label: "Hongkaide DM9100".into(),
                max_channels: 4000,
                max_contacts: 1000,
                max_zones: 250,
                max_rx_groups: 250,
                max_name_chars: 16,
                supports_digital: true,
                supports_analog: true,
                preferred_band: BandFilter::All,
                rx_min_hz: 136_000_000,
                rx_max_hz: 480_000_000,
                notes: "DM9100: contacts capped at 1000 — extra contacts are dropped, never padded past the limit.".into(),
            },
        }
    }

    /// UV-5R is dual-band; override the single preferred range used in for_radio().
    pub fn accepts_rx(&self, hz: u32) -> bool {
        if self.radio == "baofeng_uv5r" {
            return (136_000_000..=174_000_000).contains(&hz)
                || (400_000_000..=520_000_000).contains(&hz);
        }
        (self.rx_min_hz..=self.rx_max_hz).contains(&hz)
    }

    pub fn accepts_mode(&self, mode: ChannelMode) -> bool {
        match mode {
            ChannelMode::DigitalDmr => self.supports_digital,
            ChannelMode::AnalogFm => self.supports_analog,
            ChannelMode::Unknown => self.supports_analog || self.supports_digital,
        }
    }
}

pub fn all_profiles() -> Vec<RadioLimits> {
    [
        TargetRadio::Generic,
        TargetRadio::BaofengUv5r,
        TargetRadio::RetevisRt3s,
        TargetRadio::MotorolaVhf,
        TargetRadio::HongkaideDm9100,
    ]
    .into_iter()
    .map(RadioLimits::for_radio)
    .collect()
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LimitReport {
    pub truncated_channels: usize,
    pub dropped_out_of_band: usize,
    pub dropped_unsupported_mode: usize,
    pub truncated_names: usize,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dm9100_contacts_cap() {
        let lim = RadioLimits::for_radio(TargetRadio::HongkaideDm9100);
        assert_eq!(lim.max_contacts, 1000);
        assert!(lim.max_channels >= lim.max_contacts);
    }

    #[test]
    fn motorola_vhf_only_range() {
        let lim = RadioLimits::for_radio(TargetRadio::MotorolaVhf);
        assert!(lim.accepts_rx(145_500_000));
        assert!(!lim.accepts_rx(433_500_000));
        assert_eq!(lim.max_channels, 1000);
    }

    #[test]
    fn uv5r_no_digital() {
        let lim = RadioLimits::for_radio(TargetRadio::BaofengUv5r);
        assert!(!lim.supports_digital);
        assert_eq!(lim.max_channels, 128);
        assert!(lim.accepts_rx(433_000_000));
    }
}
