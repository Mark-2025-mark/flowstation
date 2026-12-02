//! Shared AIOC runtime status for the dashboard.

use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct AiocRuntimeStatus {
    pub running: bool,
    pub enabled: bool,
    pub mode: String,
    pub state: String,
    pub usb_present: bool,
    pub alsa_device: String,
    pub ptt_backend: String,
    pub cos_active: bool,
    pub ptt_keyed: bool,
    pub last_rms: f32,
    pub record_secs: f32,
    pub tx_count: u64,
    pub note: String,
}

impl Default for AiocRuntimeStatus {
    fn default() -> Self {
        Self {
            running: false,
            enabled: false,
            mode: "parrot".into(),
            state: "idle".into(),
            usb_present: false,
            alsa_device: String::new(),
            ptt_backend: String::new(),
            cos_active: false,
            ptt_keyed: false,
            last_rms: 0.0,
            record_secs: 0.0,
            tx_count: 0,
            note: "worker not started".into(),
        }
    }
}

fn cell() -> &'static Mutex<AiocRuntimeStatus> {
    static CELL: OnceLock<Mutex<AiocRuntimeStatus>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(AiocRuntimeStatus::default()))
}

pub fn get_status() -> AiocRuntimeStatus {
    cell().lock().map(|g| g.clone()).unwrap_or_default()
}

pub fn set_status(s: AiocRuntimeStatus) {
    if let Ok(mut g) = cell().lock() {
        *g = s;
    }
}
