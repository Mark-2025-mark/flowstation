use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::limits::{LimitReport, RadioLimits, TargetRadio, all_profiles};
use super::model::{
    BandFilter, ChannelMode, ModeFilter, SourceFormat, TargetFormat, UniversalChannel,
};
use crate::aioc::codeplug_uv5r::{self, MIN_IMAGE_LEN};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConvertRequest {
    pub source_format: SourceFormat,
    pub target_format: TargetFormat,
    /// Radio capability profile — enforces channel/contact ceilings.
    #[serde(default = "default_target_radio")]
    pub target_radio: TargetRadio,
    pub band: BandFilter,
    pub mode: ModeFilter,
    /// Optional tighter channel cap (cannot exceed the radio profile max).
    pub max_channels: Option<u16>,
    /// Optional base UV-5R image to overlay channels onto.
    pub uv5r_base_image_path: Option<String>,
}

fn default_target_radio() -> TargetRadio {
    TargetRadio::Generic
}

#[derive(Debug, Clone, Serialize)]
pub struct ConvertResult {
    pub ok: bool,
    pub source_count: usize,
    pub output_count: usize,
    pub dropped_band: usize,
    pub dropped_mode: usize,
    pub target_format: String,
    pub target_radio: String,
    pub limits: RadioLimits,
    pub limit_report: LimitReport,
    pub output_path: String,
    pub preview: Vec<UniversalChannel>,
    pub note: String,
    pub download_name: String,
    pub download_text: Option<String>,
    pub download_base64: Option<String>,
}

pub fn list_formats() -> serde_json::Value {
    serde_json::json!({
        "sources": ["auto", "chirp_csv", "uv5r_img", "generic_csv"],
        "targets": ["chirp_csv", "uv5r_img", "motorola_cps_csv", "dm9100_cps_csv", "universal_json"],
        "radios": all_profiles(),
        "bands": ["all", "vhf", "uhf"],
        "modes": ["all", "analog_only", "digital_only"],
        "notes": {
            "motorola": "Exports a CPS-friendly channel CSV. Profile motorola_vhf caps at 1000 channels / VHF only.",
            "dm9100": "DM9100 CSV stub — contacts/channels capped at profile limits (1000 contacts).",
            "uv5r": "128 analog memories max; digital always dropped.",
            "limits": "Target radio limits always win: never emit more channels/contacts than the radio can hold.",
            "pipeline": "Upload → filter band/mode → apply radio ceilings → export."
        }
    })
}

fn work_dir() -> PathBuf {
    PathBuf::from("/var/lib/flowstation/codeplug-convert")
}

pub fn parse_source(fmt: SourceFormat, data: &[u8], hint_name: &str) -> Result<Vec<UniversalChannel>, String> {
    let fmt = match fmt {
        SourceFormat::Auto => detect_format(data, hint_name),
        other => other,
    };
    match fmt {
        SourceFormat::ChirpCsv | SourceFormat::GenericCsv => parse_chirp_like_csv(data),
        SourceFormat::Uv5rImg => parse_uv5r(data),
        SourceFormat::Auto => unreachable!(),
    }
}

fn detect_format(data: &[u8], name: &str) -> SourceFormat {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".img") || lower.ends_with(".bin") {
        return SourceFormat::Uv5rImg;
    }
    if lower.ends_with(".csv") || data.starts_with(b"Location") || data.starts_with(b"\"Location") {
        return SourceFormat::ChirpCsv;
    }
    // Heuristic: UV-5R images are binary and at least MIN_IMAGE_LEN.
    if data.len() >= MIN_IMAGE_LEN && !data.iter().take(64).all(|b| b.is_ascii()) {
        SourceFormat::Uv5rImg
    } else {
        SourceFormat::ChirpCsv
    }
}

fn parse_uv5r(data: &[u8]) -> Result<Vec<UniversalChannel>, String> {
    let ch = codeplug_uv5r::parse_channels(data);
    if ch.is_empty() && data.len() < MIN_IMAGE_LEN {
        return Err(format!(
            "UV-5R image too small ({} < {MIN_IMAGE_LEN})",
            data.len()
        ));
    }
    Ok(ch
        .into_iter()
        .filter(|c| !c.empty)
        .map(|c| UniversalChannel {
            index: c.index,
            name: format!("CH{:03}", c.index),
            rx_hz: c.rx_hz,
            tx_hz: if c.tx_hz == 0 { c.rx_hz } else { c.tx_hz },
            mode: ChannelMode::AnalogFm,
            ctcss_rx_x10: 0,
            ctcss_tx_x10: 0,
            comment: String::new(),
        })
        .collect())
}

fn parse_chirp_like_csv(data: &[u8]) -> Result<Vec<UniversalChannel>, String> {
    let text = String::from_utf8_lossy(data);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines
        .next()
        .ok_or_else(|| "CSV empty".to_string())?
        .trim_start_matches('\u{feff}');
    let cols: Vec<String> = split_csv_line(header)
        .into_iter()
        .map(|s| s.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let idx = |names: &[&str]| -> Option<usize> {
        cols.iter().position(|c| names.iter().any(|n| c == n))
    };
    let i_loc = idx(&["location", "loc", "channel", "ch", "no", "number", "index"]);
    let i_name = idx(&["name", "alpha tag", "alphatag", "channel name", "label"]);
    let i_freq = idx(&["frequency", "rx frequency", "rx_freq", "rxfreq", "freq"]);
    let i_tx = idx(&["tx frequency", "tx_freq", "txfreq", "transmit"]);
    let i_duplex = idx(&["duplex"]);
    let i_offset = idx(&["offset"]);
    let i_mode = idx(&["mode", "channel type", "type"]);
    let i_rtone = idx(&["rtonefreq", "r tone", "ctcss rx", "rx ctcss", "tone"]);
    let i_ctone = idx(&["ctonefreq", "c tone", "ctcss tx", "tx ctcss"]);
    let i_comment = idx(&["comment", "remarks"]);

    if i_freq.is_none() && i_tx.is_none() {
        return Err(
            "CSV needs a Frequency / RX Frequency column (CHIRP or generic channel export)".into(),
        );
    }

    let mut out = Vec::new();
    for (row_i, line) in lines.enumerate() {
        let cells = split_csv_line(line);
        let get = |i: Option<usize>| -> String {
            i.and_then(|n| cells.get(n).cloned())
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .to_string()
        };
        let rx = parse_freq_hz(&get(i_freq)).or_else(|| parse_freq_hz(&get(i_tx)));
        let Some(rx_hz) = rx else {
            continue;
        };
        let mut tx_hz = parse_freq_hz(&get(i_tx)).unwrap_or(rx_hz);
        if i_tx.is_none() {
            // CHIRP duplex/offset
            let duplex = get(i_duplex).to_ascii_lowercase();
            let offset = parse_freq_hz(&get(i_offset)).unwrap_or(0);
            tx_hz = match duplex.as_str() {
                "+" | "plus" => rx_hz.saturating_add(offset),
                "-" | "minus" => rx_hz.saturating_sub(offset),
                "split" => parse_freq_hz(&get(i_offset)).unwrap_or(rx_hz),
                _ => rx_hz,
            };
        }
        let mode_s = get(i_mode).to_ascii_lowercase();
        let mode = if mode_s.contains("dmr")
            || mode_s.contains("digital")
            || mode_s == "dn"
            || mode_s == "d"
        {
            ChannelMode::DigitalDmr
        } else if mode_s.is_empty()
            || mode_s.contains("fm")
            || mode_s.contains("nfm")
            || mode_s.contains("analog")
            || mode_s == "auto"
        {
            ChannelMode::AnalogFm
        } else {
            ChannelMode::Unknown
        };
        let index = get(i_loc)
            .parse::<u16>()
            .unwrap_or(row_i as u16)
            .min(u16::MAX);
        let name = {
            let n = get(i_name);
            if n.is_empty() {
                format!("CH{index}")
            } else {
                n.chars().take(16).collect()
            }
        };
        out.push(UniversalChannel {
            index,
            name,
            rx_hz,
            tx_hz,
            mode,
            ctcss_rx_x10: parse_ctcss_x10(&get(i_rtone)),
            ctcss_tx_x10: parse_ctcss_x10(&get(i_ctone)),
            comment: get(i_comment),
        });
    }
    if out.is_empty() {
        return Err("No channels parsed from CSV".into());
    }
    Ok(out)
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for ch in line.chars() {
        match ch {
            '"' => in_q = !in_q,
            ',' if !in_q => {
                out.push(std::mem::take(&mut cur));
            }
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn parse_freq_hz(s: &str) -> Option<u32> {
    let s = s.trim().replace(' ', "");
    if s.is_empty() || s.eq_ignore_ascii_case("none") {
        return None;
    }
    if let Ok(hz) = s.parse::<u32>() {
        if hz > 1_000_000 {
            return Some(hz);
        }
        // Maybe MHz as integer 145
        if (136..=520).contains(&hz) {
            return Some(hz * 1_000_000);
        }
    }
    let mhz: f64 = s.parse().ok()?;
    if !(1.0..=1000.0).contains(&mhz) {
        return None;
    }
    Some((mhz * 1_000_000.0).round() as u32)
}

fn parse_ctcss_x10(s: &str) -> u16 {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("none") || s == "0" {
        return 0;
    }
    if let Ok(v) = s.parse::<f64>() {
        return (v * 10.0).round().clamp(0.0, 3000.0) as u16;
    }
    0
}

fn apply_filters(
    src: Vec<UniversalChannel>,
    band: BandFilter,
    mode: ModeFilter,
) -> (Vec<UniversalChannel>, usize, usize) {
    let mut dropped_band = 0;
    let mut dropped_mode = 0;
    let mut out = Vec::new();
    for ch in src {
        if !ch.in_band(band) {
            dropped_band += 1;
            continue;
        }
        if !ch.matches_mode(mode) {
            dropped_mode += 1;
            continue;
        }
        out.push(ch);
    }
    (out, dropped_band, dropped_mode)
}

/// Enforce per-radio ceilings: band window, digital support, channel count, name length.
fn apply_radio_limits(
    mut channels: Vec<UniversalChannel>,
    lim: &RadioLimits,
    user_max: Option<u16>,
) -> (Vec<UniversalChannel>, LimitReport) {
    let mut report = LimitReport::default();
    let before = channels.len();
    channels.retain(|ch| {
        if !lim.accepts_rx(ch.rx_hz) {
            report.dropped_out_of_band += 1;
            return false;
        }
        if !lim.accepts_mode(ch.mode) {
            report.dropped_unsupported_mode += 1;
            return false;
        }
        true
    });
    let cap = user_max
        .map(|m| m.min(lim.max_channels))
        .unwrap_or(lim.max_channels) as usize;
    if channels.len() > cap {
        report.truncated_channels = channels.len() - cap;
        report.warnings.push(format!(
            "{} max_channels={} (had {before} in-range) — truncated {} extra; never write past the radio limit",
            lim.label, lim.max_channels, report.truncated_channels
        ));
        channels.truncate(cap);
    }
    if lim.max_contacts > 0 {
        let digital_n = channels
            .iter()
            .filter(|c| matches!(c.mode, ChannelMode::DigitalDmr))
            .count();
        if digital_n > lim.max_contacts as usize {
            report.warnings.push(format!(
                "{} max_contacts={} — {} digital channels present; contacts/TG book must stay ≤ {} in CPS (channels kept, do not invent extra contacts)",
                lim.label, lim.max_contacts, digital_n, lim.max_contacts
            ));
        }
    } else if channels.iter().any(|c| matches!(c.mode, ChannelMode::DigitalDmr)) {
        let before_d = channels.len();
        channels.retain(|c| !matches!(c.mode, ChannelMode::DigitalDmr));
        report.dropped_unsupported_mode += before_d - channels.len();
        report.warnings.push(format!(
            "{} is analog-only — digital/DMR rows dropped",
            lim.label
        ));
    }
    let name_max = lim.max_name_chars as usize;
    for ch in &mut channels {
        if ch.name.chars().count() > name_max {
            ch.name = ch.name.chars().take(name_max).collect();
            report.truncated_names += 1;
        }
    }
    if report.truncated_names > 0 {
        report.warnings.push(format!(
            "{} max name length {} — truncated {} name(s)",
            lim.label, lim.max_name_chars, report.truncated_names
        ));
    }
    if !lim.notes.is_empty() {
        report.warnings.push(lim.notes.clone());
    }
    (channels, report)
}

fn export_chirp_csv(channels: &[UniversalChannel]) -> String {
    let mut s = String::from(
        "Location,Name,Frequency,Duplex,Offset,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,Mode,TStep,Skip,Comment\n",
    );
    for (i, ch) in channels.iter().enumerate() {
        let loc = if ch.index == 0 { i as u16 } else { ch.index };
        let (duplex, offset) = if ch.tx_hz == ch.rx_hz {
            ("", 0.0)
        } else if ch.tx_hz > ch.rx_hz {
            ("+", (ch.tx_hz - ch.rx_hz) as f64 / 1e6)
        } else {
            ("-", (ch.rx_hz - ch.tx_hz) as f64 / 1e6)
        };
        let mode = match ch.mode {
            ChannelMode::DigitalDmr => "DMR",
            _ => "FM",
        };
        let rt = if ch.ctcss_rx_x10 > 0 {
            format!("{:.1}", ch.ctcss_rx_x10 as f64 / 10.0)
        } else {
            "88.5".into()
        };
        let ct = if ch.ctcss_tx_x10 > 0 {
            format!("{:.1}", ch.ctcss_tx_x10 as f64 / 10.0)
        } else {
            rt.clone()
        };
        let tone = if ch.ctcss_rx_x10 > 0 || ch.ctcss_tx_x10 > 0 {
            "Tone"
        } else {
            ""
        };
        s.push_str(&format!(
            "{loc},{},{:.6},{duplex},{offset:.6},{tone},{rt},{ct},023,NN,{mode},5.00,,{}\n",
            csv_escape(&ch.name),
            ch.rx_hz as f64 / 1e6,
            csv_escape(&ch.comment)
        ));
    }
    s
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn export_motorola_csv(channels: &[UniversalChannel]) -> String {
    // Practical CPS import shape (columns vary by CPS version — documented as remapable).
    let mut s = String::from(
        "Channel Number,Channel Name,RX Frequency,TX Frequency,Channel Type,Bandwidth,RX CTCSS/DCS,TX CTCSS/DCS,Power,Admit Criteria,Comment\n",
    );
    for (i, ch) in channels.iter().enumerate() {
        let n = i + 1;
        let ctype = match ch.mode {
            ChannelMode::DigitalDmr => "Digital",
            _ => "Analog",
        };
        let rx_tone = if ch.ctcss_rx_x10 > 0 {
            format!("{:.1}", ch.ctcss_rx_x10 as f64 / 10.0)
        } else {
            "None".into()
        };
        let tx_tone = if ch.ctcss_tx_x10 > 0 {
            format!("{:.1}", ch.ctcss_tx_x10 as f64 / 10.0)
        } else {
            "None".into()
        };
        s.push_str(&format!(
            "{n},{},{:.5},{:.5},{ctype},12.5,{rx_tone},{tx_tone},High,Always,{}\n",
            csv_escape(&ch.name),
            ch.rx_hz as f64 / 1e6,
            ch.tx_hz as f64 / 1e6,
            csv_escape(&ch.comment)
        ));
    }
    s
}

fn export_dm9100_csv(channels: &[UniversalChannel]) -> String {
    // Stub matching common Chinese DMR CPS channel export headers.
    let mut s = String::from(
        "No,Channel Name,Channel Type,RX Frequency(MHz),TX Frequency(MHz),Bandwidth,CTCSS/DCS Decode,CTCSS/DCS Encode,Power,Slot,Color Code,Contact,Comment\n",
    );
    for (i, ch) in channels.iter().enumerate() {
        let ctype = match ch.mode {
            ChannelMode::DigitalDmr => "Digital",
            _ => "Analog",
        };
        let dec = if ch.ctcss_rx_x10 > 0 {
            format!("{:.1}", ch.ctcss_rx_x10 as f64 / 10.0)
        } else {
            "None".into()
        };
        let enc = if ch.ctcss_tx_x10 > 0 {
            format!("{:.1}", ch.ctcss_tx_x10 as f64 / 10.0)
        } else {
            "None".into()
        };
        s.push_str(&format!(
            "{},{},{ctype},{:.5},{:.5},12.5K,{dec},{enc},High,1,1,,{}\n",
            i + 1,
            csv_escape(&ch.name),
            ch.rx_hz as f64 / 1e6,
            ch.tx_hz as f64 / 1e6,
            csv_escape(&ch.comment)
        ));
    }
    s
}

fn export_uv5r_img(
    channels: &[UniversalChannel],
    base_path: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut img = if let Some(p) = base_path.filter(|p| !p.is_empty() && Path::new(p).is_file()) {
        codeplug_uv5r::load_image(p)?
    } else {
        vec![0xFFu8; MIN_IMAGE_LEN]
    };
    if img.len() < MIN_IMAGE_LEN {
        img.resize(MIN_IMAGE_LEN, 0xFF);
    }
    let analog: Vec<_> = channels
        .iter()
        .filter(|c| !matches!(c.mode, ChannelMode::DigitalDmr))
        .collect();
    for (i, ch) in analog.iter().enumerate() {
        if i >= 128 {
            break;
        }
        codeplug_uv5r::set_channel_freq(&mut img, i as u16, ch.rx_hz, ch.tx_hz)?;
    }
    Ok(img)
}

pub fn write_export(
    req: &ConvertRequest,
    channels: &[UniversalChannel],
) -> Result<(String, String, Option<String>, Option<String>), String> {
    let _ = std::fs::create_dir_all(work_dir());
    let stamp = chrono_like_stamp();
    match req.target_format {
        TargetFormat::ChirpCsv => {
            let text = export_chirp_csv(channels);
            let name = format!("converted_chirp_{stamp}.csv");
            let path = work_dir().join(&name);
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            Ok((path.display().to_string(), name, Some(text), None))
        }
        TargetFormat::MotorolaCpsCsv => {
            let text = export_motorola_csv(channels);
            let name = format!("converted_motorola_{stamp}.csv");
            let path = work_dir().join(&name);
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            Ok((path.display().to_string(), name, Some(text), None))
        }
        TargetFormat::Dm9100CpsCsv => {
            let text = export_dm9100_csv(channels);
            let name = format!("converted_dm9100_{stamp}.csv");
            let path = work_dir().join(&name);
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            Ok((path.display().to_string(), name, Some(text), None))
        }
        TargetFormat::UniversalJson => {
            let text = serde_json::to_string_pretty(channels).map_err(|e| e.to_string())?;
            let name = format!("converted_universal_{stamp}.json");
            let path = work_dir().join(&name);
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            Ok((path.display().to_string(), name, Some(text), None))
        }
        TargetFormat::Uv5rImg => {
            let img = export_uv5r_img(channels, req.uv5r_base_image_path.as_deref())?;
            let name = format!("converted_uv5r_{stamp}.img");
            let path = work_dir().join(&name);
            std::fs::write(&path, &img).map_err(|e| e.to_string())?;
            let b64 = base64_encode(&img);
            Ok((path.display().to_string(), name, None, Some(b64)))
        }
    }
}

fn chrono_like_stamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn convert(req: &ConvertRequest, data: &[u8], hint_name: &str) -> Result<ConvertResult, String> {
    let lim = RadioLimits::for_radio(req.target_radio);
    let src = parse_source(req.source_format, data, hint_name)?;
    let source_count = src.len();
    // Auto-tighten band when the radio profile prefers VHF/UHF and user left "all".
    let band = match (req.band, lim.preferred_band) {
        (BandFilter::All, BandFilter::Vhf | BandFilter::Uhf) => lim.preferred_band,
        (b, _) => b,
    };
    let mode = if !lim.supports_digital && matches!(req.mode, ModeFilter::All | ModeFilter::DigitalOnly)
    {
        ModeFilter::AnalogOnly
    } else {
        req.mode
    };
    let (filtered, dropped_band, dropped_mode) = apply_filters(src, band, mode);
    let (filtered, limit_report) = apply_radio_limits(filtered, &lim, req.max_channels);
    // UV-5R image export always analog-only / ≤128 (already capped by profile).
    let mut filtered = filtered;
    if matches!(req.target_format, TargetFormat::Uv5rImg) {
        filtered.retain(|c| !matches!(c.mode, ChannelMode::DigitalDmr));
        if filtered.len() > 128 {
            filtered.truncate(128);
        }
    }
    let output_count = filtered.len();
    let (output_path, download_name, download_text, download_base64) =
        write_export(req, &filtered)?;
    let preview: Vec<_> = filtered.iter().take(40).cloned().collect();
    let mut note = match req.target_format {
        TargetFormat::MotorolaCpsCsv => {
            "Motorola: import the CSV in CPS (channel list). Binary codeplug not generated — remap columns if your CPS differs."
        }
        TargetFormat::Dm9100CpsCsv => {
            "DM9100: CSV stub for Hongkaide CPS Import. Send a CPS channel export sample to lock the exact headers."
        }
        TargetFormat::Uv5rImg => {
            "UV-5R image ready — digital channels dropped. Write via AIOC codeplug panel or CHIRP."
        }
        TargetFormat::ChirpCsv => "CHIRP CSV ready — File → Open in CHIRP, then copy into a radio image.",
        TargetFormat::UniversalJson => "Universal JSON channel list (FlowStation intermediate).",
    }
    .to_string();
    if !limit_report.warnings.is_empty() {
        note.push_str(" | ");
        note.push_str(&limit_report.warnings.join(" · "));
    }
    Ok(ConvertResult {
        ok: true,
        source_count,
        output_count,
        dropped_band,
        dropped_mode,
        target_format: format!("{:?}", req.target_format),
        target_radio: lim.radio.clone(),
        limits: lim,
        limit_report,
        output_path,
        preview,
        note,
        download_name,
        download_text,
        download_base64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chirp_csv_vhf_filter() {
        let csv = b"Location,Name,Frequency,Duplex,Offset,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,Mode,TStep,Skip,Comment\n\
1,VHF1,145.500000,,,Tone,88.5,88.5,023,NN,FM,5.00,,\n\
2,UHF1,433.500000,,,Tone,88.5,88.5,023,NN,FM,5.00,,\n\
3,DMR1,430.012500,,,Tone,88.5,88.5,023,NN,DMR,5.00,,\n";
        let ch = parse_chirp_like_csv(csv).unwrap();
        assert_eq!(ch.len(), 3);
        let (f, db, dm) = apply_filters(ch, BandFilter::Vhf, ModeFilter::AnalogOnly);
        assert_eq!(f.len(), 1);
        assert_eq!(db, 2);
        assert_eq!(dm, 0);
        assert_eq!(f[0].name, "VHF1");
    }

    #[test]
    fn analog_only_drops_dmr() {
        let csv = b"Location,Name,Frequency,Duplex,Offset,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,Mode,TStep,Skip,Comment\n\
1,A,145.500000,,,,,,023,NN,FM,5.00,,\n\
2,D,430.012500,,,,,,023,NN,DMR,5.00,,\n";
        let ch = parse_chirp_like_csv(csv).unwrap();
        let (f, _, dm) = apply_filters(ch, BandFilter::All, ModeFilter::AnalogOnly);
        assert_eq!(f.len(), 1);
        assert_eq!(dm, 1);
    }

    #[test]
    fn uv5r_roundtrip_export() {
        let channels = vec![UniversalChannel {
            index: 0,
            name: "RPT".into(),
            rx_hz: 145_600_000,
            tx_hz: 145_000_000,
            mode: ChannelMode::AnalogFm,
            ctcss_rx_x10: 885,
            ctcss_tx_x10: 885,
            comment: String::new(),
        }];
        let img = export_uv5r_img(&channels, None).unwrap();
        let parsed = parse_uv5r(&img).unwrap();
        assert_eq!(parsed[0].rx_hz, 145_600_000);
        assert_eq!(parsed[0].tx_hz, 145_000_000);
    }

    #[test]
    fn radio_limit_truncates_to_1000() {
        let lim = RadioLimits::for_radio(TargetRadio::MotorolaVhf);
        let src: Vec<_> = (0..1500)
            .map(|i| UniversalChannel {
                index: i,
                name: format!("CH{i}"),
                rx_hz: 145_500_000,
                tx_hz: 145_500_000,
                mode: ChannelMode::AnalogFm,
                ctcss_rx_x10: 0,
                ctcss_tx_x10: 0,
                comment: String::new(),
            })
            .collect();
        let (out, rep) = apply_radio_limits(src, &lim, None);
        assert_eq!(out.len(), 1000);
        assert_eq!(rep.truncated_channels, 500);
        assert!(!rep.warnings.is_empty());
    }

    #[test]
    fn dm9100_never_exceeds_contact_warn() {
        let lim = RadioLimits::for_radio(TargetRadio::HongkaideDm9100);
        assert_eq!(lim.max_contacts, 1000);
        let src: Vec<_> = (0..1200)
            .map(|i| UniversalChannel {
                index: i,
                name: format!("D{i}"),
                rx_hz: 430_012_500,
                tx_hz: 430_012_500,
                mode: ChannelMode::DigitalDmr,
                ctcss_rx_x10: 0,
                ctcss_tx_x10: 0,
                comment: String::new(),
            })
            .collect();
        let (_out, rep) = apply_radio_limits(src, &lim, None);
        assert!(rep.warnings.iter().any(|w| w.contains("max_contacts")));
    }
}
