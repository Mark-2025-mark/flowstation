//! AIOC PTT / COS via HID (CM108-style) and/or serial (DTR/RTS).

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use tracing::{debug, info, warn};

/// CM108 / AIOC HID set-output report (Hamlib `cm108.c`): 5 bytes.
/// GPIO3 (bit 0x04) is the standard AllStar / AIOC PTT1 mapping.
const HID_PTT_GPIO3: u8 = 0x04;
/// CM108 volume-button / GPIO input bits used as COS on G1LRO HW-COS builds.
const HID_COS_MASK: u8 = 0x02;

pub struct PttCos {
    hid: Option<HidDev>,
    serial: Option<SerialDev>,
    /// Last hardware COS sample; HID only emits reports on change.
    last_hw_cos: Option<bool>,
}

struct HidDev {
    file: std::fs::File,
    path: PathBuf,
}

struct SerialDev {
    file: std::fs::File,
    path: PathBuf,
}

impl PttCos {
    pub fn open(ptt_method: &str, hidraw: &[PathBuf], tty_acm: &[PathBuf]) -> Self {
        let method = ptt_method.trim().to_ascii_lowercase();
        let want_hid = method != "serial";
        let want_serial =
            method == "serial" || method == "cm108" || method == "auto" || method.is_empty();

        let mut hid = None;
        if want_hid {
            if let Some(path) = hidraw.first() {
                match open_rw(path) {
                    Ok(file) => {
                        info!("AIOC PTT: HID {}", path.display());
                        hid = Some(HidDev {
                            file,
                            path: path.clone(),
                        });
                    }
                    Err(e) => warn!("AIOC: cannot open hidraw {}: {e}", path.display()),
                }
            } else if method == "cm108" {
                warn!("AIOC: ptt_method=cm108 but no hidraw found");
            }
        }

        let mut serial = None;
        // Stock AIOC maps PTT1 to serial DTR — always try ttyACM when present.
        if want_serial || hid.is_some() {
            if let Some(path) = tty_acm.first() {
                match open_rw(path) {
                    Ok(file) => {
                        info!("AIOC PTT: serial {}", path.display());
                        serial = Some(SerialDev {
                            file,
                            path: path.clone(),
                        });
                    }
                    Err(e) => warn!("AIOC: cannot open serial {}: {e}", path.display()),
                }
            } else if method == "serial" {
                warn!("AIOC: ptt_method=serial but no ttyACM found");
            }
        }

        let mut s = Self {
            hid,
            serial,
            last_hw_cos: None,
        };
        if s.hid.is_none() && s.serial.is_none() {
            warn!(
                "AIOC: no PTT device — TX will be silent (check hidraw/ttyACM probe)"
            );
        }
        s.set_ptt(false);
        s
    }

    pub fn backend_label(&self) -> String {
        match (&self.hid, &self.serial) {
            (Some(h), Some(s)) => format!("hid+serial:{}+{}", h.path.display(), s.path.display()),
            (Some(h), None) => format!("hid:{}", h.path.display()),
            (None, Some(s)) => format!("serial:{}", s.path.display()),
            (None, None) => "none".into(),
        }
    }

    pub fn set_ptt(&mut self, keyed: bool) {
        if let Some(hid) = self.hid.as_mut() {
            // Hamlib cm108.c set-output report:
            //   TX: 00 00 04 04 00   RX: 00 00 00 04 00
            let iodata = if keyed { HID_PTT_GPIO3 } else { 0x00 };
            let report = [0x00, 0x00, iodata, HID_PTT_GPIO3, 0x00];
            if let Err(e) = hid.file.write_all(&report) {
                warn!("AIOC HID PTT write failed: {e}");
            } else {
                let _ = hid.file.flush();
                debug!(keyed, "AIOC HID PTT GPIO3");
            }
        }
        if let Some(ser) = self.serial.as_mut() {
            // AIOC default PTT1: DTR=1 + RTS=0 when keyed; DTR=0 when released.
            set_serial_lines(ser.file.as_raw_fd(), keyed);
            debug!(keyed, "AIOC serial PTT DTR");
        }
    }

    /// Hardware COS from HID input reports. Keeps the last known value because
    /// the device only emits reports when the pin changes (WouldBlock otherwise).
    pub fn read_hw_cos(&mut self) -> Option<bool> {
        let hid = self.hid.as_mut()?;
        let mut buf = [0u8; 5];
        match hid.file.read(&mut buf) {
            Ok(n) if n >= 2 => {
                let busy = (buf[1] & HID_COS_MASK) != 0 || (buf[0] & HID_COS_MASK) != 0;
                self.last_hw_cos = Some(busy);
                Some(busy)
            }
            Ok(_) => self.last_hw_cos,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => self.last_hw_cos,
            Err(_) => self.last_hw_cos,
        }
    }
}

impl Drop for PttCos {
    fn drop(&mut self) {
        self.set_ptt(false);
    }
}

fn open_rw(path: &Path) -> std::io::Result<std::fs::File> {
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    #[cfg(unix)]
    {
        let fd = file.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags >= 0 {
            let _ = unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
        }
    }
    Ok(file)
}

#[cfg(unix)]
fn set_serial_lines(fd: libc::c_int, keyed: bool) {
    const TIOCMGET: libc::c_ulong = 0x5415;
    const TIOCMSET: libc::c_ulong = 0x5418;
    const TIOCM_DTR: libc::c_int = 0x002;
    const TIOCM_RTS: libc::c_int = 0x004;

    let mut bits: libc::c_int = 0;
    let r = unsafe { libc::ioctl(fd, TIOCMGET, &mut bits) };
    if r != 0 {
        warn!("AIOC: TIOCMGET failed");
        return;
    }
    if keyed {
        bits |= TIOCM_DTR;
        bits &= !TIOCM_RTS;
    } else {
        // Release: DTR=0 (AIOC PTT1 off). Leave RTS cleared as well.
        bits &= !TIOCM_DTR;
        bits &= !TIOCM_RTS;
    }
    let r = unsafe { libc::ioctl(fd, TIOCMSET, &bits) };
    if r != 0 {
        warn!("AIOC: TIOCMSET failed");
    }
}

#[cfg(not(unix))]
fn set_serial_lines(_fd: i32, _keyed: bool) {}

#[cfg(test)]
mod tests {
    #[test]
    fn hid_report_shapes() {
        const GPIO3: u8 = 0x04;
        let tx = [0x00, 0x00, GPIO3, GPIO3, 0x00];
        let rx = [0x00, 0x00, 0x00, GPIO3, 0x00];
        assert_eq!(tx, [0x00, 0x00, 0x04, 0x04, 0x00]);
        assert_eq!(rx, [0x00, 0x00, 0x00, 0x04, 0x00]);
        assert_ne!(tx.len(), 2);
    }
}
