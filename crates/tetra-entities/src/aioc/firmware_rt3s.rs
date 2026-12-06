//! RT3S / MD-UV380 firmware install scaffold (RadioFoundry ↔ stock).
//!
//! ## What is possible
//! Detect USB bootloader (STM DFU `0483:DF11`), keep stock `.bin` + backup dir,
//! and drive `rfoundry flash` when installed.
//!
//! ## Backup / stock restore
//! `rfoundry` 0.1.0 has **no** backup/restore CLI — only flash/probe/detect/key/merge/download.
//! Dashboard backup/restore buttons point users to https://radiofoundry.org web installer.
//!
//! ## What AIOC cannot do
//! The speaker-mic AIOC (audio + HID PTT/COS + ttyACM for CHIRP/CPS) does **not**
//! put the RT3S into DFU. Bootloader entry is **PTT + SK1 held at power-on**, then
//! the radio's **USB data / programming cable** (device “Digital Radio in USB mode”).
//! AIOC DFU (`dfu-util` on `1209:7388`) only reflashs the **cable** MCU, not the HT.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

/// STM32 DFU used by TYT/Retevis bootloader (MD-UV380 / RT3S family).
pub const DFU_VID: &str = "0483";
pub const DFU_PID: &str = "df11";

#[derive(Debug, Clone, Serialize)]
pub struct UsbRadioProbe {
    pub dfu_present: bool,
    pub dfu_vid_pid: String,
    pub aioc_present: bool,
    pub rfoundry_cli: bool,
    pub stock_firmware_path: String,
    pub stock_firmware_present: bool,
    pub backup_dir: String,
    pub backup_files: Vec<String>,
    pub dfu_howto: String,
    pub aioc_dfu_note: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FirmwareJobStatus {
    pub busy: bool,
    pub phase: String,
    pub message: String,
    pub last_error: String,
    pub last_action: String,
}

fn job_cell() -> &'static Mutex<FirmwareJobStatus> {
    static CELL: OnceLock<Mutex<FirmwareJobStatus>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(FirmwareJobStatus::default()))
}

pub fn job_status() -> FirmwareJobStatus {
    job_cell().lock().map(|g| g.clone()).unwrap_or_default()
}

fn set_job(s: FirmwareJobStatus) {
    if let Ok(mut g) = job_cell().lock() {
        *g = s;
    }
}

fn usb_vid_pid_listed(vid: &str, pid: &str) -> bool {
    let Ok(entries) = fs::read_dir("/sys/bus/usb/devices") else {
        return false;
    };
    for ent in entries.flatten() {
        let path = ent.path();
        let id_vendor = read_trimmed(path.join("idVendor"));
        let id_product = read_trimmed(path.join("idProduct"));
        if id_vendor.eq_ignore_ascii_case(vid) && id_product.eq_ignore_ascii_case(pid) {
            return true;
        }
    }
    false
}

fn read_trimmed(p: PathBuf) -> String {
    fs::read_to_string(p)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn rfoundry_on_path() -> bool {
    Command::new("rfoundry")
        .arg("--help")
        .output()
        .map(|o| o.status.success() || !o.stdout.is_empty() || !o.stderr.is_empty())
        .unwrap_or(false)
}

fn list_backups(dir: &str) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.ends_with(".zip") || n.ends_with(".bin") || n.ends_with(".img") {
                Some(e.path().display().to_string())
            } else {
                None
            }
        })
        .collect();
    out.sort();
    out
}

pub fn probe(stock_path: &str, backup_dir: &str, aioc_present: bool) -> UsbRadioProbe {
    let dfu = usb_vid_pid_listed(DFU_VID, DFU_PID);
    let stock = stock_path.trim();
    let backup = if backup_dir.trim().is_empty() {
        "/var/lib/flowstation/rt3s-backup"
    } else {
        backup_dir.trim()
    };
    let mut notes = Vec::new();
    if !dfu {
        notes.push(
            "No DFU device 0483:DF11 — hold PTT + SK1 (top side key) while powering on, \
             use the radio USB/programming cable (not AIOC speaker-mic)"
                .into(),
        );
    } else {
        notes.push("Bootloader DFU seen — ready for rfoundry flash / restore".into());
    }
    if aioc_present {
        notes.push(
            "AIOC is for audio/PTT/COS (and UV-5R clone). It cannot enter RT3S DFU."
                .into(),
        );
    }
    if !rfoundry_on_path() {
        notes.push(
            "rfoundry CLI not on PATH — install RadioFoundry kit, or use radiofoundry.org web installer"
                .into(),
        );
    }
    if stock.is_empty() || !Path::new(stock).is_file() {
        notes.push(
            "Stock firmware .bin missing — keep a supported Retevis/TYT file for codec/key and rollback"
                .into(),
        );
    }
    UsbRadioProbe {
        dfu_present: dfu,
        dfu_vid_pid: format!("{DFU_VID}:{DFU_PID}"),
        aioc_present,
        rfoundry_cli: rfoundry_on_path(),
        stock_firmware_path: stock.into(),
        stock_firmware_present: !stock.is_empty() && Path::new(stock).is_file(),
        backup_dir: backup.into(),
        backup_files: list_backups(backup),
        dfu_howto: "RT3S/MD-UV380: hold PTT + SK1 (side key above PTT) while turning power on. \
                    USB shows “Digital Radio in USB mode” (0483:DF11)."
            .into(),
        aioc_dfu_note: "AIOC DFU only reflashs the cable (1209:7388 / jumper). It never puts the walkie in DFU."
            .into(),
        notes,
    }
}

fn helper_script() -> &'static str {
    let script = "/root/flowstation/contrib/aioc/rt3s_firmware.sh";
    let alt = "contrib/aioc/rt3s_firmware.sh";
    if Path::new(script).exists() {
        script
    } else {
        alt
    }
}

fn spawn_action(action: &str, stock: &str, backup_dir: &str) -> FirmwareJobStatus {
    let action_s = action.to_string();
    let stock = stock.to_string();
    let backup_dir = backup_dir.to_string();
    set_job(FirmwareJobStatus {
        busy: true,
        phase: action_s.clone(),
        message: format!("Starting {action_s}…"),
        last_action: action_s.clone(),
        last_error: String::new(),
    });
    let _ = fs::create_dir_all(&backup_dir);
    std::thread::Builder::new()
        .name(format!("rt3s-fw-{action_s}"))
        .spawn(move || {
            let cmd = helper_script();
            let out = Command::new("bash")
                .args([cmd, &action_s, &stock, &backup_dir])
                .output();
            match out {
                Ok(o) if o.status.success() => {
                    let msg = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    set_job(FirmwareJobStatus {
                        busy: false,
                        phase: "idle".into(),
                        message: if msg.is_empty() {
                            format!("{action_s} OK")
                        } else {
                            msg.chars().take(400).collect()
                        },
                        last_action: action_s,
                        last_error: String::new(),
                    });
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
                    set_job(FirmwareJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: format!("{action_s} failed"),
                        last_action: action_s,
                        last_error: if err.is_empty() { out } else { err }
                            .chars()
                            .take(600)
                            .collect(),
                    });
                }
                Err(e) => {
                    set_job(FirmwareJobStatus {
                        busy: false,
                        phase: "error".into(),
                        message: "Helper missing — install contrib/aioc/rt3s_firmware.sh + rfoundry"
                            .into(),
                        last_action: action_s,
                        last_error: e.to_string(),
                    });
                }
            }
        })
        .ok();
    job_status()
}

pub fn start_backup(_stock: &str, _backup_dir: &str) -> FirmwareJobStatus {
    let msg = "rfoundry 0.1.0 has no backup command. Use https://radiofoundry.org \
               web installer → Backup (DFU: PTT+SK1 at power-on on the radio USB cable, not AIOC).";
    set_job(FirmwareJobStatus {
        busy: false,
        phase: "error".into(),
        message: "Backup not available via CLI".into(),
        last_action: "backup".into(),
        last_error: msg.into(),
    });
    job_status()
}

pub fn start_install_radiofoundry(stock: &str, backup_dir: &str) -> FirmwareJobStatus {
    spawn_action("install_rf", stock, backup_dir)
}

pub fn start_restore_stock(stock: &str, _backup_dir: &str) -> FirmwareJobStatus {
    let hint = if stock.trim().is_empty() {
        String::new()
    } else {
        format!(" Keep stock file ready: {stock}.")
    };
    let msg = format!(
        "rfoundry 0.1.0 has no restore command. Use https://radiofoundry.org \
         web installer → Restore original firmware (DFU: PTT+SK1).{hint}"
    );
    set_job(FirmwareJobStatus {
        busy: false,
        phase: "error".into(),
        message: "Stock restore not available via CLI".into(),
        last_action: "restore_stock".into(),
        last_error: msg,
    });
    job_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_without_dfu_mentions_keys() {
        let p = probe("", "/tmp/rt3s-bak-test", false);
        assert_eq!(p.dfu_vid_pid, "0483:df11");
        assert!(p.dfu_howto.to_ascii_lowercase().contains("ptt"));
        assert!(p.aioc_dfu_note.to_ascii_lowercase().contains("aioc"));
    }
}
