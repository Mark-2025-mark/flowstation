//! USB AIOC walkie bridge (G1LRO / skuep All-In-One Cable).
//!
//! Hardware presents:
//! - ALSA USB audio (RX = HT speaker → mic ADC, TX = DAC → HT mic)
//! - HID CM108-compatible GPIO (PTT out, COS in on G1LRO HW-COS builds)
//! - ttyACM for HT programming / serial PTT (DTR=1, RTS=0)
//!
//! This module probes the bus and (later) runs listen / parrot / beacon /
//! repeater-tail tests. Frequency and DMR channel/slot stay in the HT —
//! AIOC cannot retune or preserve DMR TDMA metadata over speaker audio.

pub mod probe;

pub use probe::{AiocDeviceSnapshot, probe_aioc};
