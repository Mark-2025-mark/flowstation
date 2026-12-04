//! RadioFoundry (RT3S / MD-UV380) remote control via Hamlib NET rigctl + HTTP probe.
//!
//! Full/Commercial builds include Basic Privacy + AES-256.
//! Amateur builds leave privacy/AES out (see radiofoundry.org/features).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct RadioFoundryStatus {
    pub configured: bool,
    pub host: String,
    pub http_port: u16,
    pub rigctl_port: u16,
    pub usrp_port: u16,
    pub build_profile: String,
    pub http_reachable: bool,
    pub rigctl_reachable: bool,
    pub freq_hz: Option<u64>,
    pub vfo: Option<String>,
    pub mode: Option<String>,
    pub ptt: Option<bool>,
    pub privacy_note: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RigctlResult {
    pub ok: bool,
    pub action: String,
    pub response: String,
    pub error: String,
}

pub fn privacy_note_for(build: &str) -> String {
    match build {
        "full" | "commercial" => {
            "This RF build can include Basic Privacy (8/16-bit scramble) and AES-256 DMR voice. \
             Basic privacy is scramble, not strong crypto. AES encrypts voice; IDs/TG stay visible. \
             Amateur bands: check local rules — encrypted/scrambled traffic is often illegal there. \
             Lost radio ⇒ rotate keys (USB can dump codeplug keys)."
                .into()
        }
        _ => {
            "Amateur RF build: Basic Privacy and AES-256 are left out. \
             Use Full or Commercial if you need DMR privacy/AES (and stay legal on the band)."
                .into()
        }
    }
}

fn port_open(host: &str, port: u16) -> bool {
    let addr = format!("{host}:{port}");
    let Ok(mut addrs) = addr.to_socket_addrs() else {
        return false;
    };
    let Some(a) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&a, Duration::from_millis(400)).is_ok()
}

fn rigctl_connect(host: &str, port: u16) -> Result<TcpStream, String> {
    let addr = format!("{host}:{port}");
    let mut addrs = addr
        .to_socket_addrs()
        .map_err(|e| format!("resolve {addr}: {e}"))?;
    let a = addrs.next().ok_or_else(|| format!("no address for {addr}"))?;
    let stream = TcpStream::connect_timeout(&a, Duration::from_millis(800))
        .map_err(|e| format!("connect {addr}: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    Ok(stream)
}

/// Hamlib NET rigctl: one command line, response until `\n` (protocol level 0/1 compatible).
pub fn rigctl_cmd(host: &str, port: u16, cmd: &str) -> Result<String, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("rf_host empty".into());
    }
    let mut s = rigctl_connect(host, port)?;
    let line = if cmd.ends_with('\n') {
        cmd.to_string()
    } else {
        format!("{cmd}\n")
    };
    s.write_all(line.as_bytes())
        .map_err(|e| format!("rigctl write: {e}"))?;
    s.flush().map_err(|e| format!("rigctl flush: {e}"))?;
    let mut buf = [0u8; 1024];
    let n = s.read(&mut buf).map_err(|e| format!("rigctl read: {e}"))?;
    Ok(String::from_utf8_lossy(&buf[..n]).trim().to_string())
}

pub fn get_freq(host: &str, port: u16) -> Result<u64, String> {
    let r = rigctl_cmd(host, port, "f")?;
    // Response may be "145500000" or multipacket; take first integer token.
    r.split_whitespace()
        .find_map(|t| t.parse::<u64>().ok())
        .ok_or_else(|| format!("bad freq reply: {r}"))
}

pub fn set_freq(host: &str, port: u16, hz: u64) -> Result<String, String> {
    rigctl_cmd(host, port, &format!("F {hz}"))
}

pub fn get_vfo(host: &str, port: u16) -> Result<String, String> {
    rigctl_cmd(host, port, "v")
}

pub fn set_vfo(host: &str, port: u16, vfo: &str) -> Result<String, String> {
    let v = vfo.trim().to_ascii_uppercase();
    let v = match v.as_str() {
        "A" | "VFOA" => "VFOA",
        "B" | "VFOB" => "VFOB",
        other => other,
    };
    rigctl_cmd(host, port, &format!("V {v}"))
}

pub fn set_ptt(host: &str, port: u16, keyed: bool) -> Result<String, String> {
    // Hamlib: t 1 = TX, t 0 = RX
    rigctl_cmd(host, port, &format!("t {}", if keyed { 1 } else { 0 }))
}

pub fn get_ptt(host: &str, port: u16) -> Result<bool, String> {
    let r = rigctl_cmd(host, port, "t")?;
    Ok(r.split_whitespace().any(|t| t == "1" || t.eq_ignore_ascii_case("true")))
}

pub fn set_mode(host: &str, port: u16, mode: &str) -> Result<String, String> {
    // e.g. "M FM 12500" or "M FM"
    let m = mode.trim();
    if m.is_empty() {
        return Err("mode empty".into());
    }
    if m.starts_with('M') || m.starts_with('\\') {
        rigctl_cmd(host, port, m)
    } else {
        rigctl_cmd(host, port, &format!("M {m}"))
    }
}

pub fn get_mode(host: &str, port: u16) -> Result<String, String> {
    rigctl_cmd(host, port, "m")
}

pub fn probe(host: &str, http: u16, rigctl: u16, usrp: u16, build: &str) -> RadioFoundryStatus {
    let host = host.trim();
    if host.is_empty() {
        return RadioFoundryStatus {
            configured: false,
            host: String::new(),
            http_port: http,
            rigctl_port: rigctl,
            usrp_port: usrp,
            build_profile: build.into(),
            http_reachable: false,
            rigctl_reachable: false,
            freq_hz: None,
            vfo: None,
            mode: None,
            ptt: None,
            privacy_note: privacy_note_for(build),
            message: "Set rf_host (radio IP or rfoundry-….local) after flashing RadioFoundry"
                .into(),
        };
    }
    let http_ok = port_open(host, http);
    let rig_ok = port_open(host, rigctl);
    let _ = usrp;
    let (freq_hz, vfo, mode, ptt) = if rig_ok {
        (
            get_freq(host, rigctl).ok(),
            get_vfo(host, rigctl).ok(),
            get_mode(host, rigctl).ok(),
            get_ptt(host, rigctl).ok(),
        )
    } else {
        (None, None, None, None)
    };
    RadioFoundryStatus {
        configured: true,
        host: host.into(),
        http_port: http,
        rigctl_port: rigctl,
        usrp_port: usrp,
        build_profile: build.into(),
        http_reachable: http_ok,
        rigctl_reachable: rig_ok,
        freq_hz,
        vfo,
        mode,
        ptt,
        privacy_note: privacy_note_for(build),
        message: if http_ok || rig_ok {
            "RadioFoundry reachable — use dashboard controls or web UI for VFO/A-B/PTT".into()
        } else {
            "Host set but HTTP/rigctl not reachable (USB network / mDNS up?)".into()
        },
    }
}

pub fn run_action(
    host: &str,
    rigctl_port: u16,
    action: &str,
    freq_hz: Option<u64>,
    vfo: Option<&str>,
    mode: Option<&str>,
    ptt: Option<bool>,
) -> RigctlResult {
    let action = action.trim().to_ascii_lowercase();
    let res = match action.as_str() {
        "get" | "status" | "probe" => match (
            get_freq(host, rigctl_port),
            get_vfo(host, rigctl_port),
            get_mode(host, rigctl_port),
            get_ptt(host, rigctl_port),
        ) {
            (Ok(f), Ok(v), Ok(m), Ok(p)) => Ok(format!("freq={f} vfo={v} mode={m} ptt={p}")),
            (f, v, m, p) => Err(format!("partial: freq={f:?} vfo={v:?} mode={m:?} ptt={p:?}")),
        },
        "set_freq" => {
            let hz = freq_hz.ok_or_else(|| "freq_hz required".to_string());
            hz.and_then(|hz| set_freq(host, rigctl_port, hz))
        }
        "set_vfo" => {
            let v = vfo.ok_or_else(|| "vfo required".to_string());
            v.and_then(|v| set_vfo(host, rigctl_port, v))
        }
        "set_ptt" => {
            let k = ptt.ok_or_else(|| "ptt bool required".to_string());
            k.and_then(|k| set_ptt(host, rigctl_port, k))
        }
        "set_mode" => {
            let m = mode.ok_or_else(|| "mode required".to_string());
            m.and_then(|m| set_mode(host, rigctl_port, m))
        }
        "raw" => {
            let m = mode.ok_or_else(|| "pass raw command in mode field".to_string());
            m.and_then(|m| rigctl_cmd(host, rigctl_port, m))
        }
        _ => Err("action must be get|set_freq|set_vfo|set_ptt|set_mode|raw".into()),
    };
    match res {
        Ok(response) => RigctlResult {
            ok: true,
            action,
            response,
            error: String::new(),
        },
        Err(error) => RigctlResult {
            ok: false,
            action,
            response: String::new(),
            error,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amateur_has_no_aes_claim() {
        let n = privacy_note_for("amateur");
        assert!(n.to_ascii_lowercase().contains("amateur"));
        assert!(!n.contains("AES-256 are available"));
    }

    #[test]
    fn full_mentions_aes() {
        let n = privacy_note_for("full");
        assert!(n.contains("AES-256"));
    }
}
