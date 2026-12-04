use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    ChirpCsv,
    Uv5rImg,
    GenericCsv,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetFormat {
    ChirpCsv,
    Uv5rImg,
    /// Channel CSV for Motorola CPS import (VHF/UHF analog focus).
    MotorolaCpsCsv,
    /// Channel CSV stub for Hongkaide DM9100 CPS import (remap if columns differ).
    Dm9100CpsCsv,
    /// FlowStation universal JSON list.
    UniversalJson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandFilter {
    All,
    /// 136–174 MHz
    Vhf,
    /// 400–520 MHz (covers typical UHF HT)
    Uhf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeFilter {
    All,
    AnalogOnly,
    DigitalOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelMode {
    AnalogFm,
    DigitalDmr,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalChannel {
    pub index: u16,
    pub name: String,
    pub rx_hz: u32,
    pub tx_hz: u32,
    pub mode: ChannelMode,
    /// CTCSS Hz × 10 (e.g. 885 = 88.5) or 0.
    pub ctcss_rx_x10: u16,
    pub ctcss_tx_x10: u16,
    pub comment: String,
}

impl UniversalChannel {
    pub fn in_band(&self, band: BandFilter) -> bool {
        let hz = self.rx_hz;
        match band {
            BandFilter::All => true,
            BandFilter::Vhf => (136_000_000..=174_000_000).contains(&hz),
            BandFilter::Uhf => (400_000_000..=520_000_000).contains(&hz),
        }
    }

    pub fn matches_mode(&self, mode: ModeFilter) -> bool {
        match mode {
            ModeFilter::All => true,
            ModeFilter::AnalogOnly => matches!(self.mode, ChannelMode::AnalogFm | ChannelMode::Unknown),
            ModeFilter::DigitalOnly => matches!(self.mode, ChannelMode::DigitalDmr),
        }
    }
}
