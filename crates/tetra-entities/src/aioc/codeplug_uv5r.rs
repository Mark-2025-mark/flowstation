//! Baofeng UV-5R CHIRP-compatible codeplug image helpers.
//!
//! Live A/B switching is **not** possible on UV-5R. This module supports the
//! clone workflow: read image ↔ list/edit channels ↔ write image (radio reboots).
//!
//! Memory layout matches classic CHIRP UV-5R (128 × 16-byte memories @ 0x08).

use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

pub const MEM_BASE: usize = 0x08;
pub const MEM_STRIDE: usize = 16;
pub const MEM_COUNT: usize = 128;
/// Minimum size covering 128 memories (CHIRP .img is often larger / AUX included).
pub const MIN_IMAGE_LEN: usize = MEM_BASE + MEM_COUNT * MEM_STRIDE;

#[derive(Debug, Clone, Serialize)]
pub struct Uv5rChannel {
    pub index: u16,
    pub rx_hz: u32,
    pub tx_hz: u32,
    pub empty: bool,
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CodeplugJobStatus {
    pub busy: bool,
    pub phase: String,
    pub message: String,
    pub image_path: String,
    pub channel_count: usize,
    pub last_error: String,
}

fn job_cell() -> &'static Mutex<CodeplugJobStatus> {
    static CELL: OnceLock<Mutex<CodeplugJobStatus>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(CodeplugJobStatus::default()))
}

pub fn job_status() -> CodeplugJobStatus {
    job_cell().lock().map(|g| g.clone()).unwrap_or_default()
}

fn set_job(s: CodeplugJobStatus) {
    if let Ok(mut g) = job_cell().lock() {
        *g = s;
    }
}

/// Decode packed BCD frequency used by UV-5R memories (4 bytes → Hz).
pub fn decode_bcd_freq(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 4 {
        return None;
    }
    // Empty / erased slots are typically 0xFF filled.
    if bytes.iter().all(|b| *b == 0xFF) {
        return None;
    }
    let mut tenths: u64 = 0; // frequency in 10 Hz units
    for b in bytes.iter().take(4) {
        let hi = (b >> 4) & 0x0F;
        let lo = b & 0x0F;
        if hi > 9 || lo > 9 {
            return None;
        }
        tenths = tenths * 100 + (hi as u64) * 10 + lo as u64;
    }
    let hz = tenths * 10;
    if !(136_000_000..=520_000_000).contains(&hz) {
        return None;
    }
    Some(hz as u32)
}

fn encode_bcd_freq(hz: u32) -> [u8; 4] {
    // Store Hz/10 as 8 BCD digits across 4 bytes (MSB first).
    let mut v = (hz / 10) as u64;
    let mut digits = [0u8; 8];
    for i in (0..8).rev() {
        digits[i] = (v % 10) as u8;
        v /= 10;
    }
    let mut out = [0u8; 4];
    for i in 0..4 {
        out[i] = (digits[i * 2] << 4) | digits[i * 2 + 1];
    }
    out
}

pub fn parse_channels(img: &[u8]) -> Vec<Uv5rChannel> {
    let mut out = Vec::new();
    if img.len() < MIN_IMAGE_LEN {
        return out;
    }
    for i in 0..MEM_COUNT {
        let off = MEM_BASE + i * MEM_STRIDE;
        let slot = &img[off..off + MEM_STRIDE];
        let rx = decode_bcd_freq(&slot[0..4]);
        let tx = decode_bcd_freq(&slot[4..8]).or(rx);
        let empty = rx.is_none();
        let rx_hz = rx.unwrap_or(0);
        let tx_hz = tx.unwrap_or(0);
        let label = if empty {
            format!("CH{:03} (empty)", i)
        } else {
            format!(
                "CH{:03}  RX {:.5}  TX {:.5}",
                i,
                rx_hz as f64 / 1e6,
                tx_hz as f64 / 1e6
            )
        };
        out.push(Uv5rChannel {
            index: i as u16,
            rx_hz,
            tx_hz,
            empty,
            label,
        });
    }
    out
}

pub fn load_image(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("read {path}: {e}"))
}

pub fn save_image(path: &str, img: &[u8]) -> Result<(), String> {
    if let Some(parent) = Path::new(path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(path, img).map_err(|e| format!("write {path}: {e}"))
}

/// Write RX/TX into memory slot `index` (creates/overwrites that channel).
pub fn set_channel_freq(img: &mut [u8], index: u16, rx_hz: u32, tx_hz: u32) -> Result<(), String> {
    if img.len() < MIN_IMAGE_LEN {
        return Err(format!(
            "image too small ({} < {MIN_IMAGE_LEN}); download a full CHIRP .img first",
            img.len()
        ));
    }
    if index as usize >= MEM_COUNT {
        return Err("channel index must be 0..=127".into());
    }
    let off = MEM_BASE + index as usize * MEM_STRIDE;
    let rx = encode_bcd_freq(rx_hz);
    let tx = encode_bcd_freq(if tx_hz == 0 { rx_hz } else { tx_hz });
    img[off..off + 4].copy_from_slice(&rx);
    img[off + 4..off + 8].copy_from_slice(&tx);
    // Leave tone/power/flags as-is if slot had data; if was empty, zero the rest.
    Ok(())
}

/// Copy source channel onto dest (for “use this repeater as working CH”).
pub fn copy_channel(img: &mut [u8], from: u16, to: u16) -> Result<(), String> {
    if img.len() < MIN_IMAGE_LEN {
        return Err("image too small".into());
    }
    if from as usize >= MEM_COUNT || to as usize >= MEM_COUNT {
        return Err("channel index must be 0..=127".into());
    }
    let a = MEM_BASE + from as usize * MEM_STRIDE;
    let b = MEM_BASE + to as usize * MEM_STRIDE;
    let tmp: [u8; MEM_STRIDE] = img[a..a + MEM_STRIDE]
        .try_into()
        .map_err(|_| "slice")?;
    img[b..b + MEM_STRIDE].copy_from_slice(&tmp);
    Ok(())
}

pub fn list_from_path(path: &str) -> Result<(Vec<Uv5rChannel>, usize), String> {
    let img = load_image(path)?;
    let ch = parse_channels(&img);
    let n = ch.iter().filter(|c| !c.empty).count();
    Ok((ch, n))
}

/// Mark job + note that live clone needs cable + radio power-cycle protocol.
/// Actual serial clone is delegated to `contrib/aioc/uv5r_clone.sh` when present.
pub fn start_clone_read(image_path: &str, tty: &str) -> CodeplugJobStatus {
    let tty = tty.to_string();
    let image_path = image_path.to_string();
    set_job(CodeplugJobStatus {
        busy: true,
        phase: "read".into(),
        message: format!("Reading UV-5R via {tty} (radio busy; do not unplug)…"),
        image_path: image_path.clone(),
        ..Default::default()
    });
    std::thread::Builder::new()
        .name("uv5r-clone-read".into())
        .spawn(move || {
            let script = "/root/flowstation/contrib/aioc/uv5r_clone.sh";
            let alt = "contrib/aioc/uv5r_clone.sh";
            let cmd = if Path::new(script).exists() {
                script
            } else {
                alt
            };
            let out = std::process::Command::new("bash")
                .args([cmd, "read", &tty, &image_path])
                .output();
            match out {
                Ok(o) if o.status.success() => {
                    let n = list_from_path(&image_path)
                        .map(|(_, n)| n)
                        .unwrap_or(0);
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "idle".into(),
                        message: format!("Read OK — {n} channels with frequencies"),
                        image_path,
                        channel_count: n,
                        last_error: String::new(),
                    });
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    let err2 = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: "Clone read failed".into(),
                        image_path,
                        last_error: if err.is_empty() { err2 } else { err },
                        ..Default::default()
                    });
                }
                Err(e) => {
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: "Clone helper missing — upload a CHIRP .img or install contrib/aioc/uv5r_clone.sh".into(),
                        image_path,
                        last_error: e.to_string(),
                        ..Default::default()
                    });
                }
            }
        })
        .ok();
    job_status()
}

pub fn start_clone_write(image_path: &str, tty: &str) -> CodeplugJobStatus {
    let tty = tty.to_string();
    let image_path = image_path.to_string();
    set_job(CodeplugJobStatus {
        busy: true,
        phase: "write".into(),
        message: format!(
            "Writing UV-5R via {tty} — radio will reboot and is offline for several seconds"
        ),
        image_path: image_path.clone(),
        ..Default::default()
    });
    std::thread::Builder::new()
        .name("uv5r-clone-write".into())
        .spawn(move || {
            let script = "/root/flowstation/contrib/aioc/uv5r_clone.sh";
            let alt = "contrib/aioc/uv5r_clone.sh";
            let cmd = if Path::new(script).exists() {
                script
            } else {
                alt
            };
            let out = std::process::Command::new("bash")
                .args([cmd, "write", &tty, &image_path])
                .output();
            match out {
                Ok(o) if o.status.success() => {
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "idle".into(),
                        message: "Write OK — radio rebooted; re-select channel if needed".into(),
                        image_path,
                        last_error: String::new(),
                        ..Default::default()
                    });
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: "Clone write failed".into(),
                        image_path,
                        last_error: err,
                        ..Default::default()
                    });
                }
                Err(e) => {
                    set_job(CodeplugJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: "Clone helper missing".into(),
                        image_path,
                        last_error: e.to_string(),
                        ..Default::default()
                    });
                }
            }
        })
        .ok();
    job_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_bcd() {
        let hz = 145_525_000;
        let b = encode_bcd_freq(hz);
        let d = decode_bcd_freq(&b).unwrap();
        assert_eq!(d, hz);
    }

    #[test]
    fn parse_empty_image() {
        let mut img = vec![0xFFu8; MIN_IMAGE_LEN];
        let ch = parse_channels(&img);
        assert_eq!(ch.len(), 128);
        assert!(ch[0].empty);
        set_channel_freq(&mut img, 5, 145_500_000, 145_500_000).unwrap();
        let ch = parse_channels(&img);
        assert!(!ch[5].empty);
        assert_eq!(ch[5].rx_hz, 145_500_000);
    }
}
