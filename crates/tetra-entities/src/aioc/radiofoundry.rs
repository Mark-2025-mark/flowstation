//! RadioFoundry (RT3S / MD-UV380) remote-control scaffolding.
//!
//! Full/Commercial builds include Basic Privacy + AES-256.
//! Amateur builds leave privacy/AES out (see radiofoundry.org/features).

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
    pub privacy_note: String,
    pub message: String,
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
            privacy_note: privacy_note_for(build),
            message: "Set rf_host (radio IP or rfoundry-….local) after flashing RadioFoundry"
                .into(),
        };
    }
    let http_ok = port_open(host, http);
    let rig_ok = port_open(host, rigctl);
    let _ = usrp; // USRP is UDP; TCP probe not applicable
    RadioFoundryStatus {
        configured: true,
        host: host.into(),
        http_port: http,
        rigctl_port: rigctl,
        usrp_port: usrp,
        build_profile: build.into(),
        http_reachable: http_ok,
        rigctl_reachable: rig_ok,
        privacy_note: privacy_note_for(build),
        message: if http_ok || rig_ok {
            "RadioFoundry ports responding — use web UI / rigctl for VFO, A/B, zones".into()
        } else {
            "Host set but HTTP/rigctl not reachable (USB network / mDNS up?)".into()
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
