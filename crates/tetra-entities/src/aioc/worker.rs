//! AIOC USB walkie worker — listen / parrot / beacon / tail_test / bridge / crossband.
//!
//! Runs on its own thread. Re-reads `effective_aioc()` live so dashboard saves apply
//! without restart (USB reopen on enable edge / device change).
//!
//! AIOC supports simultaneous capture+playback (full duplex). Digital RX gain is
//! applied **only** to VOX detection — never to the recorded/retransmitted PCM.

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
/// Amplify a copy of RX for VOX only (HT speaker → AIOC mic is often quiet).
const VOX_GAIN: f32 = 10.0;
const VOX_OPEN_DELTA: f32 = 0.010; // after VOX_GAIN
const VOX_CLOSE_DELTA: f32 = 0.004;
const VOX_ABS_ON: f32 = 0.008;
const VOX_ABS_OFF: f32 = 0.004;
const MAX_RECORD_SECS: f32 = 90.0;

fn rms_with_gain(samples: &[i16], gain: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut acc = 0.0f64;
    let g = gain as f64;
    for s in samples {
        let v = ((*s as f64 / i16::MAX as f64) * g).clamp(-1.0, 1.0);
        acc += v * v;
    }
    ((acc / samples.len() as f64).sqrt()) as f32
}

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
        let mut hang_deadline = Instant::now();
        let mut beacon_deadline = Instant::now();
        let mut tail_deadline = Instant::now();
        let mut cos_latched = false;
        let mut noise_ema: f32 = 0.0;
        let mut speech_peak: f32 = 0.0;
        let mut record_peak_rms: f32 = 0.0;
        let mut tx_count: u64 = 0;
        let mut last_enabled = false;
        let mut last_mode = String::new();
        let mut last_ptt = false;

        loop {
            let aioc = self.cfg.effective_aioc();
            let probe = probe_aioc(&aioc);

            if !aioc.enabled {
                if session.take().is_some() {
                    info!("AIOC: disabled — session closed");
                }
                phase = Phase::Idle;
                record.clear();
                last_enabled = false;
                last_ptt = false;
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

            let need_open =
                session.is_none() || (!last_enabled && aioc.enabled) || last_mode != aioc.mode;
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
                        note: "USB seen but no AIOC sound card — check `cat /proc/asound/cards` and set ALSA device".into(),
                        ..Default::default()
                    });
                    thread::sleep(Duration::from_millis(800));
                    continue;
                };
                match open_session(
                    &aioc.ptt_method,
                    &device,
                    &probe.hidraw_paths,
                    &probe.tty_acm_paths,
                ) {
                    Ok(s) => {
                        info!(
                            device = %s.device,
                            ptt = %s.ptt.backend_label(),
                            hidraw = ?probe.hidraw_paths,
                            tty_acm = ?probe.tty_acm_paths,
                            mode = %aioc.mode,
                            "AIOC session open (full-duplex capture+playback)"
                        );
                        session = Some(s);
                        phase = Phase::Idle;
                        record.clear();
                        play_pos = 0;
                        last_ptt = false;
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

            let samples = match sess.capture.read_samples(CHUNK) {
                Ok(s) => s,
                Err(e) => {
                    warn!("AIOC capture error: {e}");
                    session = None;
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
            };
            if samples.is_empty() {
                warn!("AIOC capture EOF — reopening");
                session = None;
                continue;
            }

            // VOX uses gained RMS; record/playback keep raw samples.
            let last_rms = rms_with_gain(&samples, VOX_GAIN);

            if !cos_latched {
                noise_ema = if noise_ema <= 0.0 {
                    last_rms
                } else {
                    noise_ema * 0.96 + last_rms * 0.04
                };
            }
            let open_thr = (noise_ema + VOX_OPEN_DELTA).max(VOX_ABS_ON);
            let close_thr = (noise_ema + VOX_CLOSE_DELTA).max(VOX_ABS_OFF).min(open_thr);
            if last_rms >= open_thr {
                speech_peak = speech_peak.max(last_rms);
            } else {
                speech_peak *= 0.995;
            }
            let peak_hold = (speech_peak * 0.22).max(close_thr);
            let vox_open = if cos_latched {
                last_rms >= peak_hold
            } else {
                last_rms >= open_thr
            };
            if !vox_open {
                speech_peak = 0.0;
            }

            let hw_cos = sess.ptt.read_hw_cos();
            let cos = match aioc.cos_source.as_str() {
                "hw" => hw_cos == Some(true) || vox_open,
                "vox" => vox_open,
                _ => false,
            };
            if cos != cos_latched {
                if cos {
                    info!(
                        rms = format!("{last_rms:.3}"),
                        thr = format!("{open_thr:.3}"),
                        noise = format!("{noise_ema:.3}"),
                        hw = ?hw_cos,
                        "AIOC VOX/COS open"
                    );
                } else {
                    info!(
                        rms = format!("{last_rms:.3}"),
                        thr = format!("{peak_hold:.3}"),
                        "AIOC VOX/COS close"
                    );
                }
            }
            cos_latched = cos;

            let mode = aioc.mode.as_str();
            let mut note = String::new();
            let mut ptt_keyed = false;
            let prev_phase = phase;

            match mode {
                "listen" => {
                    phase = if cos { Phase::Recording } else { Phase::Idle };
                    record.extend_from_slice(&samples);
                    let max = SAMPLE_RATE as usize * 5;
                    if record.len() > max {
                        let drain = record.len() - max;
                        record.drain(..drain);
                    }
                    note = "listen — monitoring COS/audio".into();
                }
                "parrot" | "bridge" | "crossband" => {
                    if mode == "bridge"
                        && aioc.bridge_tetra_local
                        && aioc.bridge_analog_to_tetra
                        && cos
                    {
                        super::bridge::push_ul_pcm(&samples);
                    }
                    if mode == "bridge"
                        && aioc.bridge_tetra_local
                        && aioc.bridge_tetra_to_analog
                        && !cos
                        && matches!(phase, Phase::Idle | Phase::BeaconWait)
                    {
                        let dl = super::bridge::take_dl_pcm(CHUNK);
                        if dl.len() >= CHUNK / 4 {
                            set_ptt_logged(sess, true, &mut last_ptt);
                            let _ = sess.playback.write_samples(&dl);
                            set_ptt_logged(sess, false, &mut last_ptt);
                            tx_count = tx_count.saturating_add(1);
                        }
                    }
                    match phase {
                        Phase::Idle | Phase::BeaconWait | Phase::TailTx | Phase::TailListen => {
                            if cos {
                                record.clear();
                                record.extend_from_slice(&samples);
                                record_peak_rms = last_rms;
                                phase = Phase::Recording;
                            } else {
                                phase = Phase::Idle;
                            }
                        }
                        Phase::Recording => {
                            if cos {
                                record.extend_from_slice(&samples);
                                record_peak_rms = record_peak_rms.max(last_rms);
                                let max = (MAX_RECORD_SECS * SAMPLE_RATE as f32) as usize;
                                if record.len() > max {
                                    record.truncate(max);
                                }
                            } else {
                                hang_deadline = Instant::now()
                                    + Duration::from_millis(aioc.hangtime_ms as u64);
                                phase = Phase::Hang;
                                let secs = record.len() as f32 / SAMPLE_RATE as f32;
                                info!(
                                    secs = format!("{secs:.2}"),
                                    peak_rms = format!("{record_peak_rms:.3}"),
                                    "AIOC parrot record end → hang"
                                );
                            }
                        }
                        Phase::Hang => {
                            if cos {
                                record.extend_from_slice(&samples);
                                record_peak_rms = record_peak_rms.max(last_rms);
                                phase = Phase::Recording;
                            } else if Instant::now() >= hang_deadline {
                                let min_samples = SAMPLE_RATE as usize / 10;
                                if record.len() > min_samples {
                                    if mode == "bridge"
                                        && aioc.bridge_tetra_local
                                        && aioc.bridge_analog_to_tetra
                                    {
                                        super::bridge::push_ul_pcm(&record);
                                    }
                                    play_pos = 0;
                                    set_ptt_logged(sess, true, &mut last_ptt);
                                    ptt_keyed = true;
                                    phase = Phase::Playing;
                                    tx_count = tx_count.saturating_add(1);
                                    let secs = record.len() as f32 / SAMPLE_RATE as f32;
                                    info!(
                                        secs = format!("{secs:.2}"),
                                        peak_rms = format!("{record_peak_rms:.3}"),
                                        ptt = %sess.ptt.backend_label(),
                                        "AIOC parrot TX start"
                                    );
                                } else {
                                    warn!(
                                        samples = record.len(),
                                        "AIOC parrot buf too short — discard"
                                    );
                                    record.clear();
                                    phase = Phase::Idle;
                                }
                            }
                        }
                        Phase::Playing => {
                            ptt_keyed = true;
                            let end = (play_pos + CHUNK).min(record.len());
                            if play_pos < end {
                                if let Err(e) =
                                    sess.playback.write_samples(&record[play_pos..end])
                                {
                                    warn!("AIOC playback: {e}");
                                    set_ptt_logged(sess, false, &mut last_ptt);
                                    session = None;
                                    continue;
                                }
                                play_pos = end;
                            }
                            if play_pos >= record.len() {
                                let _ = sess.playback.write_samples(&vec![0i16; CHUNK]);
                                set_ptt_logged(sess, false, &mut last_ptt);
                                ptt_keyed = false;
                                info!(tx_count, "AIOC parrot TX end");
                                record.clear();
                                phase = Phase::Idle;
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
                        note = match phase {
                            Phase::Hang => format!(
                                "parrot — hang {:.0} ms then TX · buf {:.1}s · rms={last_rms:.3}",
                                aioc.hangtime_ms as f32,
                                record.len() as f32 / SAMPLE_RATE as f32
                            ),
                            Phase::Playing => format!(
                                "parrot — TX · PTT {} · {:.0}%",
                                sess.ptt.backend_label(),
                                if record.is_empty() {
                                    100.0
                                } else {
                                    100.0 * play_pos as f32 / record.len() as f32
                                }
                            ),
                            Phase::Recording => format!(
                                "parrot — recording · rms={last_rms:.3} · {:.1}s",
                                record.len() as f32 / SAMPLE_RATE as f32
                            ),
                            _ if !cos && last_rms >= open_thr * 0.6 => format!(
                                "parrot — rms={last_rms:.3} thr={open_thr:.3} (near VOX)"
                            ),
                            _ => format!(
                                "parrot (loro) — wait · thr={open_thr:.3} · PTT {}",
                                sess.ptt.backend_label()
                            ),
                        };
                    }
                }
                "beacon" => {
                    if phase == Phase::Playing {
                        ptt_keyed = true;
                        let end = (play_pos + CHUNK).min(record.len());
                        if play_pos < end {
                            if let Err(e) = sess.playback.write_samples(&record[play_pos..end]) {
                                warn!("AIOC beacon playback: {e}");
                                set_ptt_logged(sess, false, &mut last_ptt);
                                session = None;
                                continue;
                            }
                            play_pos = end;
                        }
                        if play_pos >= record.len() {
                            set_ptt_logged(sess, false, &mut last_ptt);
                            ptt_keyed = false;
                            record.clear();
                            phase = Phase::BeaconWait;
                            let iv = aioc.beacon_interval_secs.max(10) as u64;
                            beacon_deadline = Instant::now() + Duration::from_secs(iv);
                            info!(next_secs = iv, "AIOC beacon TX end");
                        }
                    } else if Instant::now() >= beacon_deadline && aioc.beacon_interval_secs > 0 {
                        record = render_morse_pcm(&aioc.beacon_text, SAMPLE_RATE);
                        play_pos = 0;
                        set_ptt_logged(sess, true, &mut last_ptt);
                        ptt_keyed = true;
                        phase = Phase::Playing;
                        tx_count = tx_count.saturating_add(1);
                        info!(
                            text = %aioc.beacon_text,
                            interval = aioc.beacon_interval_secs,
                            ptt = %sess.ptt.backend_label(),
                            "AIOC beacon TX start"
                        );
                    } else {
                        phase = Phase::BeaconWait;
                    }
                    note = format!(
                        "beacon “{}” every {}s · {}",
                        aioc.beacon_text,
                        aioc.beacon_interval_secs,
                        sess.ptt.backend_label()
                    );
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
                                set_ptt_logged(sess, false, &mut last_ptt);
                                ptt_keyed = false;
                                phase = Phase::TailListen;
                                tail_deadline = Instant::now()
                                    + Duration::from_millis(aioc.tail_listen_ms as u64);
                                note = "tail listen…".into();
                            }
                        }
                        Phase::TailListen => {
                            if last_rms >= open_thr {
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
                                let n = (SAMPLE_RATE as u64 * aioc.tail_test_tx_ms as u64 / 1000)
                                    as usize;
                                record = tone_pcm(1000.0, n);
                                play_pos = 0;
                                set_ptt_logged(sess, true, &mut last_ptt);
                                ptt_keyed = true;
                                phase = Phase::TailTx;
                                tail_deadline = Instant::now()
                                    + Duration::from_millis(aioc.tail_test_tx_ms as u64);
                                tx_count = tx_count.saturating_add(1);
                                info!("AIOC tail_test TX start");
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

            if prev_phase != Phase::Recording && phase == Phase::Recording {
                info!(rms = format!("{last_rms:.3}"), "AIOC parrot record start");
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

fn set_ptt_logged(sess: &mut Session, keyed: bool, last: &mut bool) {
    if *last == keyed {
        sess.ptt.set_ptt(keyed);
        return;
    }
    sess.ptt.set_ptt(keyed);
    *last = keyed;
    info!(
        keyed,
        method = %sess.ptt.backend_label(),
        "AIOC PTT"
    );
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
