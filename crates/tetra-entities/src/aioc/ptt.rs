//! AIOC PTT / COS via HID (CM108-style) or serial (DTR/RTS).

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use tracing::{debug, info, warn};

/// CM108 / AIOC HID output report: GPIO bit commonly used as PTT (GPIO3 / bit2).
const HID_PTT_BIT: u8 = 0x04;
/// CM108 volume-button / GPIO input bits used as COS on G1LRO HW-COS builds.
const HID_COS_MASK: u8 = 0x02;

pub struct PttCos {
    method: Method,
    keyed: Option<bool>,
}

enum Method {
    Hid { file: std::fs::File, path: PathBuf },
    Serial { file: std::fs::File, path: PathBuf },
    None,
}

impl PttCos {
    pub fn open(ptt_method: &str, hidraw: &[PathBuf], tty_acm: &[PathBuf]) -> Self {
        let method = ptt_method.trim().to_ascii_lowercase();
        if method == "serial" {
            if let Some(path) = tty_acm.first() {
                match open_rw(path) {
                    Ok(file) => {
                        let mut s = Self {
                            method: Method::Serial {
                                file,
                                path: path.clone(),
                            },
                            keyed: None,
                        };
                        s.set_ptt(false);
                        return s;
                    }
                    Err(e) => warn!("AIOC: cannot open serial {}: {e}", path.display()),
                }
            } else {
                warn!("AIOC: ptt_method=serial but no ttyACM found");
            }
        }
        // Default / fallback: HID CM108
        if let Some(path) = hidraw.first() {
            match open_rw(path) {
                Ok(file) => {
                    let mut s = Self {
                        method: Method::Hid {
                            file,
                            path: path.clone(),
                        },
                        keyed: None,
                    };
                    s.set_ptt(false);
                    return s;
                }
                Err(e) => warn!("AIOC: cannot open hidraw {}: {e}", path.display()),
            }
        }
        warn!("AIOC: no PTT device — TX will be silent (audio only if VPTT on firmware)");
        Self {
            method: Method::None,
            keyed: None,
        }
    }

    pub fn backend_label(&self) -> String {
        match &self.method {
            Method::Hid { path, .. } => format!("hid:{}", path.display()),
            Method::Serial { path, .. } => format!("serial:{}", path.display()),
            Method::None => "none".into(),
        }
    }

    pub fn set_ptt(&mut self, keyed: bool) {
        if self.keyed != Some(keyed) {
            info!(keyed, backend = %self.backend_label(), "AIOC PTT {}", if keyed { "ON" } else { "OFF" });
            self.keyed = Some(keyed);
        }
        match &mut self.method {
            Method::Hid { file, .. } => {
                // CM108 / AIOC HID output report (hamlib/direwolf layout):
                // [report id 0, 0x00, GPIO data, GPIO direction mask, 0x00].
                // PTT on GPIO3 (bit2): keyed 00 00 04 04 00, unkeyed 00 00 00 04 00.
                let report = [
                    0u8,
                    0u8,
                    if keyed { HID_PTT_BIT } else { 0u8 },
                    HID_PTT_BIT,
                    0u8,
                ];
                if let Err(e) = file.write_all(&report) {
                    warn!("AIOC HID PTT write failed: {e}");
                } else {
                    let _ = file.flush();
                    debug!(keyed, "AIOC HID PTT");
                }
            }
            Method::Serial { file, .. } => {
                // Classic USB-serial PTT: DTR=1, RTS=0 when keyed; both clear when idle.
                set_serial_lines(file.as_raw_fd(), keyed);
                debug!(keyed, "AIOC serial PTT");
            }
            Method::None => {}
        }
    }

    /// Hardware COS from HID input report when available. `None` = unknown / unsupported.
    pub fn read_hw_cos(&mut self) -> Option<bool> {
        match &mut self.method {
            Method::Hid { file, .. } => {
                let mut buf = [0u8; 5];
                match file.read(&mut buf) {
                    Ok(n) if n >= 2 => Some((buf[1] & HID_COS_MASK) != 0 || (buf[0] & HID_COS_MASK) != 0),
                    Ok(_) => None,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
                    Err(_) => None,
                }
            }
            _ => None,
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
    // Linux tty ioctls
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
        bits &= !(TIOCM_DTR | TIOCM_RTS);
    }
    let r = unsafe { libc::ioctl(fd, TIOCMSET, &bits) };
    if r != 0 {
        warn!("AIOC: TIOCMSET failed");
    }
}

#[cfg(not(unix))]
fn set_serial_lines(_fd: i32, _keyed: bool) {}
