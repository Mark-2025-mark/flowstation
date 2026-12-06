//! AIOC USB walkie worker — listen / parrot / beacon / tail_test / bridge / crossband.
//!
//! Runs on its own thread. Re-reads `effective_aioc()` live so dashboard saves apply
//! without restart (USB reopen on enable edge / device change).

use std::thread;
use std::time::{Duration, Instant};

use tetra_config::bluestation::SharedConfig;
use tracing::{info, warn};

use super::audio::{self, Capture, Playback, SAMPLE_RATE};
use super::morse::render_morse_pcm;
use super::probe::probe_aioc;
use super::ptt::PttCos;
use super::status::{AiocRuntimeStatus, set_status};

const CHUNK: usize = 320; // 40 ms @ 8 kHz
// Soft thresholds: HT speaker → AIOC is often quiet even with the green RX LED on.
// Open must sit well above RT3S key-up / squelch-tail transients (~0.018-0.020 seen live)
// and idle noise (~0.002-0.009); real voice opens at 0.06+ (peak 0.66). Close keeps
// its lower threshold for hysteresis.
const VOX_ON: f32 = 0.030;
const VOX_OFF: f32 = 0.010;
/// Parrot/bridge: ignore VOX/COS for this long after PTT OFF (squelch tail / key-up transient).
const POST_TX_LOCKOUT_MS: u64 = 1500;
/// Parrot/bridge: recordings shorter than this are discarded (no TX).
const MIN_RECORD_SECS: f32 = 0.8;
/// Parrot/bridge: recordings whose peak RMS is below this are discarded (no TX).
const MIN_PEAK_RMS: f32 = 0.05;
const MAX_RECORD_SECS: f32 = 90.0;

pub fn spawn_aioc_worker(cfg: SharedConfig) -> Option<thread::JoinHandle<()>> {
    match thread::Builder::new()
        .name("aioc-worker".into())
        .spawn(move || AiocWorker { cfg }.run())
    {
        Ok(h) => {
            info!("AIOC: worker thread spawned");
            Some(h)
        }
        Err(e) => {
            warn!("AIOC: failed to spawn worker: {e}");
            None
        }
    }
}

struct AiocWorker {
    cfg: SharedConfig,
}

struct Session {
    capture: Capture,
    playback: Playback,
    ptt: PttCos,
    device: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Recording,
    Hang,
    Playing,
    BeaconWait,
    TailTx,
    TailListen,
}

impl AiocWorker {
    fn run(self) {
        let mut session: Option<Session> = None;
        let mut phase = Phase::Idle;
        let mut record: Vec<i16> = Vec::new();
        let mut play_pos: usize = 0;
        let mut play_lead_left: usize = 0;
        let mut ptt_off_at: Option<Instant> = None;
        let mut play_record_secs: f32 = 0.0;
        let mut play_hold_secs: f32 = 0.0;
        let mut preroll: Vec<i16> = Vec::new();
        let mut hang_deadline = Instant::now();
        let mut beacon_deadline = Instant::now();
        let mut tail_deadline = Instant::now();
        let mut cos_latched = false;
        let mut rec_peak: f32 = 0.0;
        let mut lockout_until: Option<Instant> = None;
        let mut was_tx = false;
        let mut tx_count: u64 = 0;
        let mut last_enabled = false;
        let mut last_mode = String::new();

        loop {
            let aioc = self.cfg.effective_aioc();
            let probe = probe_aioc(&aioc);

            if !aioc.enabled {
                if session.take().is_some() {
                    info!("AIOC: disabled — session closed");
                }
                super::status::set_session_open(false);
                phase = Phase::Idle;
                record.clear();
                preroll.clear();
                play_lead_left = 0;
                ptt_off_at = None;
                last_enabled = false;
                set_status(AiocRuntimeStatus {
                    running: true,
                    enabled: false,
                    mode: aioc.mode.clone(),
                    state: "disabled".into(),
                    usb_present: probe.usb_present,
                    note: "Enable AIOC in dashboard or [aioc] enabled=true".into(),
                    ..Default::default()
                });
                thread::sleep(Duration::from_millis(500));
                continue;
            }

            // UV-5R clone needs exclusive ttyACM — drop session (releases PTT + serial).
            if super::status::session_hold_requested() {
                if session.take().is_some() {
                    info!("AIOC: session paused for codeplug clone (ttyACM released)");
                }
                super::status::set_session_open(false);
                phase = Phase::Idle;
                record.clear();
                preroll.clear();
                play_lead_left = 0;
                ptt_off_at = None;
                last_enabled = false;
                set_status(AiocRuntimeStatus {
                    running: true,
                    enabled: true,
                    mode: aioc.mode.clone(),
                    state: "paused_clone".into(),
                    usb_present: probe.usb_present,
                    note: "AIOC paused — UV-5R codeplug clone in progress".into(),
                    ..Default::default()
                });
                thread::sleep(Duration::from_millis(100));
                continue;
            }

            // Open / reopen session when enabled edge or mode change needs fresh pipes.
            let need_open = session.is_none() || (!last_enabled && aioc.enabled) || last_mode != aioc.mode;
            if need_open {
                session.take();
                if !probe.usb_present {
                    set_status(AiocRuntimeStatus {
                        running: true,
                        enabled: true,
                        mode: aioc.mode.clone(),
                        state: "waiting_usb".into(),
                        usb_present: false,
                        note: probe.notes.join(" · "),
                        ..Default::default()
                    });
                    thread::sleep(Duration::from_millis(800));
                    continue;
                }
                let Some(device) =
                    audio::resolve_alsa_device(&aioc.alsa_device, &probe.alsa_cards)
                else {
                    set_status(AiocRuntimeStatus {
                        running: true,
                        enabled: true,
                        mode: aioc.mode.clone(),
                        state: "waiting_alsa".into(),
                        usb_present: probe.usb_present,
                        note: "USB seen but no AIOC sound card — check `cat /proc/asound/cards` and set ALSA device (do not use the system default)".into(),
                        ..Default::default()
                    });
                    thread::sleep(Duration::from_millis(800));
                    continue;
                };
                match open_session(&aioc.ptt_method, &device, &probe.hidraw_paths, &probe.tty_acm_paths)
                {
                    Ok(s) => {
                        info!(
                            device = %s.device,
                            ptt = %s.ptt.backend_label(),
                            mode = %aioc.mode,
                            "AIOC session open"
                        );
                        session = Some(s);
                        super::status::set_session_open(true);
                        phase = Phase::Idle;
                        record.clear();
                        preroll.clear();
                        play_pos = 0;
                        play_lead_left = 0;
                        ptt_off_at = None;
                        beacon_deadline = Instant::now()
                            + Duration::from_secs(aioc.beacon_interval_secs.max(1) as u64);
                        if aioc.mode == "tail_test" && aioc.tail_test_interval_secs > 0 {
                            tail_deadline = Instant::now()
                                + Duration::from_secs(aioc.tail_test_interval_secs as u64);
                        }
                    }
                    Err(e) => {
                        warn!("AIOC: open failed: {e}");
                        set_status(AiocRuntimeStatus {
                            running: true,
                            enabled: true,
                            mode: aioc.mode.clone(),
                            state: "error".into(),
                            usb_present: probe.usb_present,
                            alsa_device: device,
                            note: format!(
                                "Open failed: {e}. Install alsa-utils (arecord/aplay) and check device."
                            ),
                            ..Default::default()
                        });
                        thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                }
            }
            last_enabled = true;
            last_mode = aioc.mode.clone();

            let Some(sess) = session.as_mut() else {
                thread::sleep(Duration::from_millis(200));
                continue;
            };

            // Capture a chunk
            let samples = match sess.capture.read_samples(CHUNK) {
                Ok(s) => s,
                Err(e) => {
                    warn!("AIOC capture error: {e}");
                    session = None;
                    super::status::set_session_open(false);
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
            };
            if samples.is_empty() {
                warn!("AIOC capture EOF — reopening");
                session = None;
                super::status::set_session_open(false);
                continue;
            }
            let last_rms = audio::rms(&samples);

            // Parrot-style modes must never hear their own TX (or the RT3S key-up / squelch
            // tail right after it): gate COS/VOX while playing and for a lockout after PTT OFF.
            let gate_mode = matches!(aioc.mode.as_str(), "parrot" | "bridge" | "crossband");
            let tx_now = matches!(phase, Phase::Playing | Phase::TailTx);
            if gate_mode && was_tx && !tx_now {
                lockout_until = Some(Instant::now() + Duration::from_millis(POST_TX_LOCKOUT_MS));
            }
            was_tx = tx_now;
            let gated = gate_mode
                && (tx_now || lockout_until.is_some_and(|t| Instant::now() < t));
            if !gated {
                lockout_until = None;
            }

            let hw_cos = if gated { None } else { sess.ptt.read_hw_cos() };
            let vox_open = if gated {
                false
            } else if cos_latched {
                last_rms >= VOX_OFF
            } else {
                last_rms >= VOX_ON
            };
            // `hw` alone is a trap on stock AIOC+HT without SPK-COS / VCOS enabled:
            // HID often returns Some(false) forever, so parrot never records. Treat
            // asserted HID COS as busy, otherwise fall back to audio energy (same as vox).
            let cos = match aioc.cos_source.as_str() {
                "hw" => hw_cos == Some(true) || vox_open,
                "vox" => vox_open,
                _ => false,
            };
            if cos != cos_latched {
                info!(rms = last_rms, source = %aioc.cos_source, "AIOC VOX/COS {}", if cos { "open" } else { "close" });
            }
            cos_latched = cos;
            if cos {
                rec_peak = rec_peak.max(last_rms);
            }

            // Keep a short ring of pre-VOX audio so a raised open threshold does
            // not clip the first syllable. Only fill while truly idle.
            if matches!(phase, Phase::Idle | Phase::BeaconWait) && !cos && !gated {
                preroll.extend_from_slice(&samples);
                let max = audio::samples_for_ms(audio::PREROLL_MS);
                if preroll.len() > max {
                    let drain = preroll.len() - max;
                    preroll.drain(..drain);
                }
            }

            let mode = aioc.mode.as_str();
            let mut note = String::new();
            let mut ptt_keyed = false;

            match mode {
                "listen" => {
                    phase = if cos { Phase::Recording } else { Phase::Idle };
                    // Keep a rolling buffer for diagnostics only (last 5 s).
                    record.extend_from_slice(&samples);
                    let max = SAMPLE_RATE as usize * 5;
                    if record.len() > max {
                        let drain = record.len() - max;
                        record.drain(..drain);
                    }
                    note = "listen — monitoring COS/audio".into();
                }
                "parrot" | "bridge" | "crossband" => {
                    // Analog parrot / store-and-forward. Bridge also feeds the TETRA bus.
                    if mode == "bridge"
                        && aioc.bridge_tetra_local
                        && aioc.bridge_analog_to_tetra
                        && cos
                    {
                        super::bridge::push_ul_pcm(&samples);
                    }
                    // TETRA → AIOC TX when bridge downlink has PCM and channel is idle.
                    if mode == "bridge"
                        && aioc.bridge_tetra_local
                        && aioc.bridge_tetra_to_analog
                        && !cos
                        && matches!(phase, Phase::Idle | Phase::BeaconWait)
                    {
                        let dl = super::bridge::take_dl_pcm(CHUNK);
                        if dl.len() >= CHUNK / 4 {
                            sess.ptt.set_ptt(true);
                            let _ = sess.playback.write_samples(&dl);
                            sess.ptt.set_ptt(false);
                            lockout_until =
                                Some(Instant::now() + Duration::from_millis(POST_TX_LOCKOUT_MS));
                            tx_count = tx_count.saturating_add(1);
                        }
                    }
                    match phase {
                        Phase::Idle | Phase::BeaconWait | Phase::TailTx | Phase::TailListen => {
                            if cos {
                                record.clear();
                                record.extend_from_slice(&preroll);
                                record.extend_from_slice(&samples);
                                preroll.clear();
                                rec_peak = last_rms.max(audio::rms(&record));
                                info!(mode, "AIOC parrot record start");
                                phase = Phase::Recording;
                            } else {
                                phase = Phase::Idle;
                            }
                        }
                        Phase::Recording => {
                            if cos {
                                record.extend_from_slice(&samples);
                                let max = (MAX_RECORD_SECS * SAMPLE_RATE as f32) as usize;
                                if record.len() > max {
                                    record.truncate(max);
                                }
                            } else {
                                hang_deadline = Instant::now()
                                    + Duration::from_millis(aioc.hangtime_ms as u64);
                                phase = Phase::Hang;
                            }
                        }
                        Phase::Hang => {
                            if cos {
                                record.extend_from_slice(&samples);
                                phase = Phase::Recording;
                            } else if Instant::now() >= hang_deadline {
                                info!(
                                    secs = record.len() as f32 / SAMPLE_RATE as f32,
                                    peak_rms = rec_peak,
                                    "AIOC parrot record end"
                                );
                                if record_acceptable(
                                    record.len() as f32 / SAMPLE_RATE as f32,
                                    rec_peak,
                                ) {
                                    if mode == "bridge"
                                        && aioc.bridge_tetra_local
                                        && aioc.bridge_analog_to_tetra
                                    {
                                        super::bridge::push_ul_pcm(&record);
                                    }
                                    arm_playback(
                                        record.len(),
                                        &mut play_pos,
                                        &mut play_lead_left,
                                        &mut ptt_off_at,
                                        &mut play_record_secs,
                                        &mut play_hold_secs,
                                    );
                                    info!(
                                        record_secs = play_record_secs,
                                        hold_secs = play_hold_secs,
                                        "AIOC PTT ON"
                                    );
                                    sess.ptt.set_ptt(true);
                                    ptt_keyed = true;
                                    phase = Phase::Playing;
                                    tx_count = tx_count.saturating_add(1);
                                } else {
                                    info!(
                                        secs = record.len() as f32 / SAMPLE_RATE as f32,
                                        peak_rms = rec_peak,
                                        "AIOC parrot record discarded"
                                    );
                                    record.clear();
                                    phase = Phase::Idle;
                                }
                            }
                        }
                        Phase::Playing => {
                            ptt_keyed = true;
                            match drive_playback(
                                &mut sess.playback,
                                &record,
                                &mut play_pos,
                                &mut play_lead_left,
                                ptt_off_at,
                            ) {
                                Err(e) => {
                                    warn!("AIOC playback: {e}");
                                    sess.ptt.set_ptt(false);
                                    ptt_off_at = None;
                                    session = None;
                                    super::status::set_session_open(false);
                                    continue;
                                }
                                Ok(false) => {
                                    info!(
                                        record_secs = play_record_secs,
                                        hold_secs = play_hold_secs,
                                        "AIOC PTT OFF"
                                    );
                                    sess.ptt.set_ptt(false);
                                    ptt_keyed = false;
                                    record.clear();
                                    ptt_off_at = None;
                                    play_lead_left = 0;
                                    phase = Phase::Idle;
                                }
                                Ok(true) => {}
                            }
                        }
                    }
                    if mode == "bridge" {
                        let st = super::bridge::stats();
                        note = if aioc.bridge_tetra_local {
                            format!(
                                "bridge GSSI {} ISSI {} · UL pcm/tmd {}/{} · DL pcm/tmd {}/{} · {}",
                                aioc.bridge_gssi,
                                aioc.bridge_issi,
                                st.ul_pcm_samples,
                                st.ul_tmd_blocks,
                                st.dl_pcm_samples,
                                st.dl_tmd_blocks,
                                st.note
                            )
                        } else {
                            "bridge mode — enable bridge_tetra_local + GSSI".into()
                        };
                    } else if mode == "crossband" {
                        note = "crossband needs 2× AIOC (RX COS→TX PTT) — single AIOC runs as parrot".into();
                    } else {
                        note = if !cos && last_rms >= VOX_ON * 0.5 {
                            format!(
                                "parrot — audio rms={last_rms:.3} but COS idle (set COS=vox; RT3S must be analog + volume up)"
                            )
                        } else {
                            "parrot (loro) — record on COS/VOX, TX after hangtime".into()
                        };
                    }
                }
                "beacon" => {
                    if phase == Phase::Playing {
                        ptt_keyed = true;
                        match drive_playback(
                            &mut sess.playback,
                            &record,
                            &mut play_pos,
                            &mut play_lead_left,
                            ptt_off_at,
                        ) {
                            Err(e) => {
                                warn!("AIOC playback: {e}");
                                sess.ptt.set_ptt(false);
                                ptt_off_at = None;
                                session = None;
                                super::status::set_session_open(false);
                                continue;
                            }
                            Ok(false) => {
                                info!(
                                    record_secs = play_record_secs,
                                    hold_secs = play_hold_secs,
                                    "AIOC PTT OFF"
                                );
                                sess.ptt.set_ptt(false);
                                ptt_keyed = false;
                                record.clear();
                                ptt_off_at = None;
                                play_lead_left = 0;
                                phase = Phase::BeaconWait;
                                let iv = aioc.beacon_interval_secs.max(10) as u64;
                                beacon_deadline = Instant::now() + Duration::from_secs(iv);
                            }
                            Ok(true) => {}
                        }
                    } else if aioc.beacon_enabled
                        && aioc.beacon_interval_secs > 0
                        && Instant::now() >= beacon_deadline
                    {
                        record = render_morse_pcm(&aioc.beacon_text, SAMPLE_RATE);
                        arm_playback(
                            record.len(),
                            &mut play_pos,
                            &mut play_lead_left,
                            &mut ptt_off_at,
                            &mut play_record_secs,
                            &mut play_hold_secs,
                        );
                        info!(
                            record_secs = play_record_secs,
                            hold_secs = play_hold_secs,
                            "AIOC PTT ON"
                        );
                        sess.ptt.set_ptt(true);
                        ptt_keyed = true;
                        phase = Phase::Playing;
                        tx_count = tx_count.saturating_add(1);
                    } else {
                        phase = Phase::BeaconWait;
                    }
                    note = if aioc.beacon_enabled && aioc.beacon_interval_secs > 0 {
                        format!(
                            "beacon “{}” every {}s · {}",
                            aioc.beacon_text,
                            aioc.beacon_interval_secs,
                            sess.ptt.backend_label()
                        )
                    } else {
                        format!(
                            "beacon idle — set beacon_enabled=true (interval={}) · {}",
                            aioc.beacon_interval_secs,
                            sess.ptt.backend_label()
                        )
                    };
                }
                "tail_test" => {
                    match phase {
                        Phase::TailTx => {
                            ptt_keyed = true;
                            let end = (play_pos + CHUNK).min(record.len());
                            if play_pos < end {
                                let _ = sess.playback.write_samples(&record[play_pos..end]);
                                play_pos = end;
                            }
                            if play_pos >= record.len() || Instant::now() >= tail_deadline {
                                sess.ptt.set_ptt(false);
                                ptt_keyed = false;
                                phase = Phase::TailListen;
                                tail_deadline = Instant::now()
                                    + Duration::from_millis(aioc.tail_listen_ms as u64);
                                note = "tail listen…".into();
                            }
                        }
                        Phase::TailListen => {
                            if last_rms >= VOX_ON {
                                note = format!("tail detected (rms={last_rms:.3})");
                            }
                            if Instant::now() >= tail_deadline {
                                phase = Phase::Idle;
                                let iv = aioc.tail_test_interval_secs.max(30) as u64;
                                tail_deadline = Instant::now() + Duration::from_secs(iv);
                            }
                        }
                        _ => {
                            if aioc.tail_test_interval_secs > 0 && Instant::now() >= tail_deadline {
                                // TX burst: 1 kHz tone
                                let n = (SAMPLE_RATE as u64 * aioc.tail_test_tx_ms as u64 / 1000)
                                    as usize;
                                record = tone_pcm(1000.0, n);
                                play_pos = 0;
                                sess.ptt.set_ptt(true);
                                ptt_keyed = true;
                                phase = Phase::TailTx;
                                tail_deadline = Instant::now()
                                    + Duration::from_millis(aioc.tail_test_tx_ms as u64);
                                tx_count = tx_count.saturating_add(1);
                            } else {
                                phase = Phase::Idle;
                            }
                        }
                    }
                    if note.is_empty() {
                        note = "tail_test — TX burst then listen for repeater hang".into();
                    }
                }
                _ => {
                    note = format!("unknown mode {}", aioc.mode);
                    phase = Phase::Idle;
                }
            }

            let record_secs = record.len() as f32 / SAMPLE_RATE as f32;
            set_status(AiocRuntimeStatus {
                running: true,
                enabled: true,
                mode: aioc.mode.clone(),
                state: phase_name(phase).into(),
                usb_present: true,
                alsa_device: sess.device.clone(),
                ptt_backend: sess.ptt.backend_label(),
                cos_active: cos,
                ptt_keyed,
                last_rms,
                record_secs,
                tx_count,
                note,
            });
        }
    }
}

/// Parrot/bridge gate: a recording is only worth transmitting if it is long and strong enough.
fn record_acceptable(secs: f32, peak_rms: f32) -> bool {
    secs >= MIN_RECORD_SECS && peak_rms >= MIN_PEAK_RMS
}

fn arm_playback(
    record_len: usize,
    play_pos: &mut usize,
    play_lead_left: &mut usize,
    ptt_off_at: &mut Option<Instant>,
    play_record_secs: &mut f32,
    play_hold_secs: &mut f32,
) {
    *play_pos = 0;
    *play_lead_left = audio::samples_for_ms(audio::TX_LEAD_MS);
    let hold_ms = audio::ptt_hold_ms(record_len);
    *ptt_off_at = Some(Instant::now() + Duration::from_millis(hold_ms));
    *play_record_secs = record_len as f32 / SAMPLE_RATE as f32;
    *play_hold_secs = hold_ms as f32 / 1000.0;
}

/// Write lead-in silence, then PCM, then hold until `ptt_off_at`.
/// `Ok(true)` = still playing, `Ok(false)` = PTT may be released.
fn drive_playback(
    playback: &mut Playback,
    record: &[i16],
    play_pos: &mut usize,
    play_lead_left: &mut usize,
    ptt_off_at: Option<Instant>,
) -> Result<bool, String> {
    if *play_lead_left > 0 {
        let n = (*play_lead_left).min(CHUNK);
        playback
            .write_samples(&vec![0i16; n])
            .map_err(|e| e.to_string())?;
        *play_lead_left -= n;
        return Ok(true);
    }
    if *play_pos < record.len() {
        let end = (*play_pos + CHUNK).min(record.len());
        playback
            .write_samples(&record[*play_pos..end])
            .map_err(|e| e.to_string())?;
        *play_pos = end;
        return Ok(true);
    }
    Ok(ptt_off_at.map(|t| Instant::now() < t).unwrap_or(false))
}

fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Idle => "idle",
        Phase::Recording => "recording",
        Phase::Hang => "hangtime",
        Phase::Playing => "tx",
        Phase::BeaconWait => "beacon_wait",
        Phase::TailTx => "tail_tx",
        Phase::TailListen => "tail_listen",
    }
}

fn open_session(
    ptt_method: &str,
    device: &str,
    hidraw: &[std::path::PathBuf],
    tty: &[std::path::PathBuf],
) -> Result<Session, String> {
    let capture = Capture::open(device).map_err(|e| format!("arecord: {e}"))?;
    let playback = Playback::open(device).map_err(|e| format!("aplay: {e}"))?;
    let ptt = PttCos::open(ptt_method, hidraw, tty);
    Ok(Session {
        capture,
        playback,
        ptt,
        device: device.to_string(),
    })
}

fn tone_pcm(freq: f64, n: usize) -> Vec<i16> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / SAMPLE_RATE as f64;
        let s = (2.0 * std::f64::consts::PI * freq * t).sin();
        out.push((s * 0.3 * i16::MAX as f64) as i16);
    }
    out
}

#[cfg(test)]
mod gating_tests {
    use super::*;

    #[test]
    fn thresholds_sane() {
        // Live: tail/key-up transient ~0.020, idle noise <=0.009, real voice >=0.06.
        assert!(VOX_ON > 0.020 * 1.2);
        assert!(VOX_ON < 0.06);
        assert!(VOX_OFF < VOX_ON && VOX_OFF > 0.009);
    }

    #[test]
    fn short_or_weak_records_are_discarded() {
        assert!(record_acceptable(1.49, 0.66)); // the first real voice record
        assert!(!record_acceptable(0.33, 0.019)); // squelch tail loop from 21:38
        assert!(!record_acceptable(0.41, 0.021));
        assert!(!record_acceptable(0.79, 0.66)); // too short
        assert!(!record_acceptable(2.0, 0.049)); // too weak
        assert!(record_acceptable(0.8, 0.05));
    }

    #[test]
    fn playback_hold_is_longer_than_the_recording() {
        let rec = (1.49 * SAMPLE_RATE as f32).round() as usize;
        let hold = audio::ptt_hold_ms(rec);
        // The 21:38 first TX was shorter than the recording; this must not happen.
        assert!(hold as f32 / 1000.0 > 1.49);
        assert_eq!(
            hold,
            audio::TX_LEAD_MS + audio::duration_ms(rec) + audio::APLAY_BUFFER_MS + audio::TX_TAIL_MS
        );
        assert_eq!(audio::samples_for_ms(audio::PREROLL_MS), 2400);
        assert_eq!(audio::samples_for_ms(audio::TX_LEAD_MS), 2400);
    }
}
