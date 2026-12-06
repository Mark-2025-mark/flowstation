//! ALSA PCM via `arecord` / `aplay` (no libasound link — works on Pi with alsa-utils).

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use tracing::{info, warn};

pub const SAMPLE_RATE: u32 = 8000;
pub const CHANNELS: u16 = 1;
/// Silence written after PTT ON before voice, so the RT3S can ramp up TX.
pub const TX_LEAD_MS: u64 = 300;
/// Extra PTT hold after the last voice sample should have left the speaker.
pub const TX_TAIL_MS: u64 = 300;
/// aplay/plughw typical default buffer-time (µs/1000). We cannot query ALSA delay
/// through the aplay pipe, so the PTT hold assumes this drain time.
pub const APLAY_BUFFER_MS: u64 = 500;
/// Audio kept while idle and prepended when VOX opens, so the start of a word
/// that was still below VOX_ON is not lost.
pub const PREROLL_MS: u64 = 300;

pub fn samples_for_ms(ms: u64) -> usize {
    (SAMPLE_RATE as u64 * ms / 1000) as usize
}

pub fn duration_ms(samples: usize) -> u64 {
    (samples as u64 * 1000) / SAMPLE_RATE as u64
}

/// How long to hold PTT from the moment it is keyed: lead-in + PCM duration
/// + aplay/ALSA buffer drain + tail margin. Do not release when write() returns.
pub fn ptt_hold_ms(pcm_samples: usize) -> u64 {
    TX_LEAD_MS + duration_ms(pcm_samples) + APLAY_BUFFER_MS + TX_TAIL_MS
}

pub struct Capture {
    child: Child,
    stdout: ChildStdout,
}

pub struct Playback {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Capture {
    pub fn open(device: &str) -> std::io::Result<Self> {
        let mut cmd = Command::new("arecord");
        cmd.args([
            "-q",
            "-t",
            "raw",
            "-f",
            "S16_LE",
            "-r",
            &SAMPLE_RATE.to_string(),
            "-c",
            &CHANNELS.to_string(),
            "-D",
            device,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let stdout = child.stdout.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::Other, "arecord missing stdout")
        })?;
        info!(device, "AIOC capture (arecord) started");
        Ok(Self { child, stdout })
    }

    /// Read up to `max_samples` mono s16le samples. Returns empty on EOF.
    pub fn read_samples(&mut self, max_samples: usize) -> std::io::Result<Vec<i16>> {
        let mut buf = vec![0u8; max_samples * 2];
        let n = self.stdout.read(&mut buf)?;
        if n == 0 {
            return Ok(Vec::new());
        }
        let usable = n - (n % 2);
        let mut out = Vec::with_capacity(usable / 2);
        for chunk in buf[..usable].chunks_exact(2) {
            out.push(i16::from_le_bytes([chunk[0], chunk[1]]));
        }
        Ok(out)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Playback {
    pub fn open(device: &str) -> std::io::Result<Self> {
        let mut cmd = Command::new("aplay");
        cmd.args([
            "-q",
            "-t",
            "raw",
            "-f",
            "S16_LE",
            "-r",
            &SAMPLE_RATE.to_string(),
            "-c",
            &CHANNELS.to_string(),
            // Known buffer so ptt_hold_ms() can account for drain without snd_pcm_delay.
            "--buffer-time",
            "500000",
            "--period-time",
            "40000",
            "-D",
            device,
        ])
        .stdin(Stdio::piped())
        .stderr(Stdio::null());
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::Other, "aplay missing stdin")
        })?;
        info!(device, "AIOC playback (aplay) started");
        Ok(Self {
            child,
            stdin: Some(stdin),
        })
    }

    pub fn write_samples(&mut self, samples: &[i16]) -> std::io::Result<()> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Ok(());
        };
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        stdin.write_all(&bytes)?;
        stdin.flush()?;
        Ok(())
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// True if an `/proc/asound/cards` line looks like the G1LRO / skuep AIOC.
pub fn card_looks_like_aioc(line: &str) -> bool {
    let u = line.to_ascii_uppercase();
    u.contains("AIOC")
        || u.contains("ALL-IN-ONE")
        || u.contains("ALLINONE")
        || u.contains("ALL_IN_ONE")
        || (u.contains("1209") && u.contains("7388"))
}

/// Prefer configured device, else first ALSA card matching AIOC / All-In-One-Cable / USB id.
/// Returns `None` instead of `"default"` so the worker does not silently capture the wrong card.
pub fn resolve_alsa_device(configured: &str, alsa_cards: &[String]) -> Option<String> {
    let c = configured.trim();
    if !c.is_empty() {
        return Some(c.to_string());
    }
    for card in alsa_cards {
        if card_looks_like_aioc(card) {
            if let Some(idx) = card.split_whitespace().next().and_then(|s| s.parse::<u32>().ok()) {
                return Some(format!("plughw:{idx},0"));
            }
        }
    }
    if let Some(idx) = find_card_index_by_usb("1209", "7388") {
        return Some(format!("plughw:{idx},0"));
    }
    warn!("AIOC: no All-In-One-Cable / AIOC ALSA card found — set alsa_device (e.g. plughw:3,0)");
    None
}

/// Match `/proc/asound/cardN/usbid` (e.g. `1209:7388`) when the card name is generic USB Audio.
fn find_card_index_by_usb(vid: &str, pid: &str) -> Option<u32> {
    let want = format!("{}:{}", vid.to_ascii_lowercase(), pid.to_ascii_lowercase());
    for idx in 0..32u32 {
        let path = format!("/proc/asound/card{idx}/usbid");
        if let Ok(id) = std::fs::read_to_string(&path) {
            if id.trim().eq_ignore_ascii_case(&want) {
                return Some(idx);
            }
        }
    }
    None
}

/// RMS of s16 samples (0..1 approx).
pub fn rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut acc = 0.0f64;
    for s in samples {
        let v = *s as f64 / i16::MAX as f64;
        acc += v * v;
    }
    ((acc / samples.len() as f64).sqrt()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_allinonecable_card_name() {
        let line = " 3 [AllInOneCable  ]: USB-Audio - All-In-One-Cable";
        assert!(card_looks_like_aioc(line));
        let cards = vec![line.to_string()];
        assert_eq!(resolve_alsa_device("", &cards).as_deref(), Some("plughw:3,0"));
    }

    #[test]
    fn configured_device_wins() {
        assert_eq!(
            resolve_alsa_device("plughw:3,0", &[" 1 [SX1255]".into()]).as_deref(),
            Some("plughw:3,0")
        );
    }

    #[test]
    fn no_guess_default_card() {
        assert_eq!(resolve_alsa_device("", &[" 0 [Headphones]".into()]), None);
    }

    #[test]
    fn ptt_hold_covers_lead_audio_buffer_and_tail() {
        // 1 s of PCM → 300 + 1000 + 500 + 300
        assert_eq!(ptt_hold_ms(SAMPLE_RATE as usize), 2100);
        assert_eq!(samples_for_ms(300), 2400);
        assert_eq!(duration_ms(8000), 1000);
        // Live bug: 1.49 s record was keyed only ~1.13 s. Hold must exceed the PCM.
        let rec = (1.49 * SAMPLE_RATE as f32).round() as usize;
        let hold = ptt_hold_ms(rec);
        assert!(hold > duration_ms(rec));
        assert_eq!(hold, 300 + duration_ms(rec) + 500 + 300);
    }
}
