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
    if snap.usb_present && snap.tty_acm_paths.is_empty() {
        snap.notes.push(
            "USB seen but no ttyACM for this VID:PID — serial PTT unavailable".into(),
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
        let device = ent.path().join("device");
        if usb_ancestor_matches(&device, vid, pid) {
            out.push(PathBuf::from(format!("/dev/{name}")));
        }
    }
    out.sort();
    out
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
        if usb_ancestor_matches(&device, vid, pid) {
            out.push(PathBuf::from(format!("/dev/{name}")));
        }
    }
    out.sort();
    out
}

/// Walk from a class device symlink up to the USB device that owns `idVendor`/`idProduct`.
///
/// `/sys/class/tty/ttyACM0/device` is a symlink; lexical `Path::pop` never reaches the USB
/// node. Resolve with `canonicalize` first, then climb parents.
pub(crate) fn usb_ancestor_matches(device: &Path, vid: &str, pid: &str) -> bool {
    let start = fs::canonicalize(device).unwrap_or_else(|_| device.to_path_buf());
    let mut cur = Some(start.as_path());
    for _ in 0..12 {
        let Some(path) = cur else {
            break;
        };
        let v = read_trimmed(path.join("idVendor"));
        let p = read_trimmed(path.join("idProduct"));
        if !v.is_empty() && !p.is_empty() {
            return hex_id_eq(&v, vid) && hex_id_eq(&p, pid);
        }
        // Fallback: uevent may carry PRODUCT=1209/7388/100 (no leading zeros).
        if let Ok(uevent) = fs::read_to_string(path.join("uevent")) {
            if uevent_matches_vid_pid(&uevent, vid, pid) {
                return true;
            }
        }
        cur = path.parent();
    }
    // Also check the unresolved device path's uevent (HID_ID / MODALIAS).
    if let Ok(uevent) = fs::read_to_string(device.join("uevent")) {
        if uevent_matches_vid_pid(&uevent, vid, pid) {
            return true;
        }
    }
    false
}

fn hex_id_eq(a: &str, b: &str) -> bool {
    let na = a.trim().trim_start_matches('0');
    let nb = b.trim().trim_start_matches('0');
    let na = if na.is_empty() { "0" } else { na };
    let nb = if nb.is_empty() { "0" } else { nb };
    na.eq_ignore_ascii_case(nb)
}

/// Match `PRODUCT=1209/7388/100`, `HID_ID=0003:00001209:00007388`, or short `1209:7388`.
pub(crate) fn uevent_matches_vid_pid(uevent: &str, vid: &str, pid: &str) -> bool {
    let u = uevent.to_ascii_lowercase();
    let vid = vid.to_ascii_lowercase();
    let pid = pid.to_ascii_lowercase();
    let vid_nz = vid.trim_start_matches('0');
    let pid_nz = pid.trim_start_matches('0');
    let vid_nz = if vid_nz.is_empty() { "0" } else { vid_nz };
    let pid_nz = if pid_nz.is_empty() { "0" } else { pid_nz };

    if u.contains(&format!("product={vid_nz}/{pid_nz}/"))
        || u.contains(&format!("product={vid}/{pid}/"))
    {
        return true;
    }
    // HID_ID uses 8 hex digits padded.
    let needle = format!(":{vid:0>8}:{pid:0>8}");
    if u.contains(&needle) {
        return true;
    }
    if u.contains(&format!("{vid}:{pid}")) || u.contains(&format!("{vid_nz}:{pid_nz}")) {
        return true;
    }
    false
}

fn find_alsa_cards_mentioning_aioc() -> Vec<String> {
    let Ok(text) = fs::read_to_string("/proc/asound/cards") else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| {
            let u = l.to_ascii_uppercase();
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
    use std::fs;
    use std::os::unix::fs::symlink;
    use tetra_config::bluestation::CfgAioc;

    #[test]
    fn probe_does_not_panic_without_device() {
        let snap = probe_aioc(&CfgAioc::default());
        assert_eq!(snap.vid_pid, "1209:7388");
        assert!(snap.notes.len() >= 1 || snap.usb_present);
    }

    #[test]
    fn uevent_product_slash_form() {
        let uevent = "DRIVER=cdc_acm\nPRODUCT=1209/7388/100\nTYPE=2/0/0\n";
        assert!(uevent_matches_vid_pid(uevent, "1209", "7388"));
        assert!(!uevent_matches_vid_pid(uevent, "0d8c", "000c"));
    }

    #[test]
    fn uevent_hid_id_padded() {
        let uevent = "HID_ID=0003:00001209:00007388\nHID_NAME=AIOC\n";
        assert!(uevent_matches_vid_pid(uevent, "1209", "7388"));
    }

    #[test]
    fn canonicalize_walk_finds_id_vendor() {
        let root = std::env::temp_dir().join(format!("aioc-probe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let usb = root.join("usb").join("1-1.2");
        let iface = usb.join("1-1.2:1.0");
        let tty_class = root.join("class").join("tty").join("ttyACM0");
        fs::create_dir_all(&iface).unwrap();
        fs::create_dir_all(&tty_class).unwrap();
        fs::write(usb.join("idVendor"), "1209\n").unwrap();
        fs::write(usb.join("idProduct"), "7388\n").unwrap();
        // Class device → symlink into interface (like real sysfs).
        symlink(&iface, tty_class.join("device")).unwrap();

        assert!(usb_ancestor_matches(
            &tty_class.join("device"),
            "1209",
            "7388"
        ));
        assert!(!usb_ancestor_matches(
            &tty_class.join("device"),
            "0d8c",
            "000c"
        ));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lexical_pop_without_canonicalize_would_miss() {
        // Document the bug: popping the unresolved "device" path never sees idVendor.
        let root = std::env::temp_dir().join(format!("aioc-probe-lex-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let usb = root.join("usb").join("1-1.2");
        let iface = usb.join("1-1.2:1.0");
        let tty_class = root.join("class").join("tty").join("ttyACM0");
        fs::create_dir_all(&iface).unwrap();
        fs::create_dir_all(&tty_class).unwrap();
        fs::write(usb.join("idVendor"), "1209\n").unwrap();
        fs::write(usb.join("idProduct"), "7388\n").unwrap();
        symlink(&iface, tty_class.join("device")).unwrap();

        let device = tty_class.join("device");
        let mut cur = device.clone();
        let mut found = false;
        for _ in 0..8 {
            let v = read_trimmed(cur.join("idVendor"));
            if !v.is_empty() {
                found = true;
                break;
            }
            if !cur.pop() {
                break;
            }
        }
        assert!(!found, "lexical pop must miss idVendor on symlink device path");
        assert!(usb_ancestor_matches(&device, "1209", "7388"));
        let _ = fs::remove_dir_all(&root);
    }
}
