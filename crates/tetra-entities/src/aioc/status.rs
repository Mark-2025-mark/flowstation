//! Shared AIOC runtime status for the dashboard + clone coordination.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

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

/// Codeplug clone needs exclusive ttyACM: pause the AIOC session (drop arecord/aplay/PTT).
static SESSION_HOLD: AtomicBool = AtomicBool::new(false);
static SESSION_OPEN: AtomicBool = AtomicBool::new(false);

pub fn request_session_hold() {
    SESSION_HOLD.store(true, Ordering::SeqCst);
}

pub fn release_session_hold() {
    SESSION_HOLD.store(false, Ordering::SeqCst);
}

pub fn session_hold_requested() -> bool {
    SESSION_HOLD.load(Ordering::SeqCst)
}

pub fn set_session_open(open: bool) {
    SESSION_OPEN.store(open, Ordering::SeqCst);
}

pub fn session_is_open() -> bool {
    SESSION_OPEN.load(Ordering::SeqCst)
}

/// Wait until the worker has dropped its session (or timeout).
pub fn wait_session_released(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !session_is_open() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !session_is_open()
}
