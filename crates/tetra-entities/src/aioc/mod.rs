//! USB AIOC walkie bridge (G1LRO / skuep All-In-One Cable).
//!
//! Hardware presents:
//! - ALSA USB audio (RX = HT speaker → mic ADC, TX = DAC → HT mic)
//! - HID CM108-compatible GPIO (PTT out, COS in on G1LRO HW-COS builds)
//! - ttyACM for HT programming / serial PTT (DTR=1, RTS=0)
//!
//! Runtime modes (dashboard **AIOC Walkie** / `[aioc] mode`):
//! - `listen` — monitor COS / levels
//! - `parrot` — store-and-forward loro (record on COS, TX after hangtime)
//! - `beacon` — periodic Morse ID over PTT
//! - `tail_test` — TX burst then listen for repeater hang/cola
//! - `bridge` — parrot + local TETRA↔AIOC bus (ACELP when built with `--features asterisk`)
//! - `crossband` — dual-AIOC path when available; single AIOC falls back to parrot
//!
//! Foxhunt Morse on USB power alone is **firmware** (`aioc-util` / flash UI), not this worker.

pub mod audio;
pub mod bridge;
pub mod codeplug_uv5r;
pub mod firmware_rt3s;
pub mod morse;
pub mod probe;
pub mod ptt;
pub mod radiofoundry;
pub mod status;
pub mod worker;

pub use probe::{AiocDeviceSnapshot, probe_aioc};
pub use status::{
    AiocRuntimeStatus, get_status as get_aioc_status, release_session_hold, request_session_hold,
    session_hold_requested, wait_session_released,
};
pub use worker::spawn_aioc_worker;
