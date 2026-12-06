//! Discover AIOC USB endpoints without opening audio streams.

use std::fs;
use std::path::{Path, PathBuf};

use tetra_config::bluestation::CfgAioc;

#[derive(Debug, Clone, Default)]
pub struct AiocDeviceSnapshot {
    pub usb_present: bool,
    pub vid_pid: String,
    pub hidraw_paths: Vec<PathBuf>,
    pub tty_acm_paths: Vec<PathBuf>,
    pub alsa_cards: Vec<String>,
    pub notes: Vec<String>,
}

/// Best-effort scan of sysfs /dev for AIOC VID:PID and related nodes.
pub fn probe_aioc(cfg: &CfgAioc) -> AiocDeviceSnapshot {
    let want_vid = cfg.usb_vid.to_ascii_lowercase();
    let want_pid = cfg.usb_pid.to_ascii_lowercase();
    let mut snap = AiocDeviceSnapshot {
        vid_pid: format!("{want_vid}:{want_pid}"),
        ..Default::default()
    };

    snap.hidraw_paths = find_hidraw_for_vid_pid(&want_vid, &want_pid);
    snap.tty_acm_paths = find_tty_acm_for_vid_pid(&want_vid, &want_pid);
    snap.alsa_cards = find_alsa_cards_mentioning_aioc();
    snap.usb_present = !snap.hidraw_paths.is_empty()
        || !snap.tty_acm_paths.is_empty()
        || usb_vid_pid_listed(&want_vid, &want_pid);

    if snap.usb_present && snap.hidraw_paths.is_empty() {
        snap.notes.push(
            "USB seen but no hidraw — install contrib/aioc/99-aioc.rules and replug".into(),
        );
    }
    if snap.usb_present && snap.alsa_cards.is_empty() {
        snap.notes
            .push("No ALSA card labelled AIOC yet — check `cat /proc/asound/cards`".into());
    }
    if !snap.usb_present {
        snap.notes.push(format!(
            "No USB device {want_vid}:{want_pid} — plug AIOC or check VID/PID override"
        ));
    }
    snap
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

fn find_hidraw_for_vid_pid(vid: &str, pid: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return out;
    };
    for ent in entries.flatten() {
        let name = ent.file_name();
        let name = name.to_string_lossy();
        // uevent DEVICE=/dev/hidrawN; climb to USB interface for idVendor
        let device = ent.path().join("device");
        if hid_device_matches(&device, vid, pid) {
            out.push(PathBuf::from(format!("/dev/{name}")));
        }
    }
    out.sort();
    out
}

fn hid_device_matches(device: &Path, vid: &str, pid: &str) -> bool {
    // Walk up a few levels looking for idVendor/idProduct. `device` is a sysfs
    // symlink (e.g. /sys/class/tty/ttyACM0/device -> .../1-1.1.2:1.4); resolve it
    // first, otherwise popping components walks /sys/class/... and never reaches
    // the USB device directory that holds idVendor/idProduct.
    let mut cur = fs::canonicalize(device).unwrap_or_else(|_| device.to_path_buf());
    for _ in 0..8 {
        let v = read_trimmed(cur.join("idVendor"));
        let p = read_trimmed(cur.join("idProduct"));
        if !v.is_empty() && !p.is_empty() {
            return v.eq_ignore_ascii_case(vid) && p.eq_ignore_ascii_case(pid);
        }
        if !cur.pop() {
            break;
        }
    }
    // Fallback: uevent HID_ID=0003:00001209:00007388
    if let Ok(uevent) = fs::read_to_string(device.join("uevent")) {
        let needle = format!(
            ":{:0>8}:{:0>8}",
            vid.to_ascii_lowercase(),
            pid.to_ascii_lowercase()
        );
        // HID_ID uses 8 hex digits; also accept short form in MODALIAS
        let lower = uevent.to_ascii_lowercase();
        if lower.contains(&format!("{vid}:{pid}")) || lower.contains(&needle) {
            return true;
        }
        // USB interface uevent: PRODUCT=1209/7388/100 (lowercase hex, no leading zeros).
        let v = vid.trim_start_matches('0').to_ascii_lowercase();
        let p = pid.trim_start_matches('0').to_ascii_lowercase();
        let product = format!("product={v}/{p}/");
        if lower.lines().any(|l| l.trim().starts_with(&product)) {
            return true;
        }
    }
    false
}

fn find_tty_acm_for_vid_pid(vid: &str, pid: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/tty") else {
        return out;
    };
    for ent in entries.flatten() {
        let name = ent.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("ttyACM") {
            continue;
        }
        let device = ent.path().join("device");
        if hid_device_matches(&device, vid, pid) {
            out.push(PathBuf::from(format!("/dev/{name}")));
        }
    }
    out.sort();
    out
}

fn find_alsa_cards_mentioning_aioc() -> Vec<String> {
    let Ok(text) = fs::read_to_string("/proc/asound/cards") else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| {
            let u = l.to_ascii_uppercase();
            // G1LRO enumerates as "All-In-One-Cable" / "AllInOneCable", not always "AIOC".
            u.contains("AIOC")
                || u.contains("ALL-IN-ONE")
                || u.contains("ALLINONE")
                || u.contains("ALL_IN_ONE")
                || u.contains("1209")
                || u.contains("CM108")
        })
        .map(|l| l.trim().to_string())
        .collect()
}

fn read_trimmed(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tetra_config::bluestation::CfgAioc;

    #[test]
    fn probe_does_not_panic_without_device() {
        let snap = probe_aioc(&CfgAioc::default());
        assert_eq!(snap.vid_pid, "1209:7388");
        // May or may not be present in CI; just ensure struct fills.
        assert!(snap.notes.len() >= 1 || snap.usb_present);
    }
}

#[cfg(test)]
mod hotfix_tests {
    use super::*;

    #[test]
    fn usb_interface_uevent_product_matches() {
        let dir = std::env::temp_dir().join(format!("aioc-probe-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("uevent"),
            "DEVTYPE=usb_interface\nDRIVER=cdc_acm\nPRODUCT=1209/7388/100\nTYPE=239/2/1\n",
        )
        .unwrap();
        assert!(hid_device_matches(&dir, "1209", "7388"));
        assert!(!hid_device_matches(&dir, "1209", "7389"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
