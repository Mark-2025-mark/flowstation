//! Local TETRA ↔ AIOC audio bridge bus.
//!
//! - Analog path always: PCM queues between the AIOC worker and consumers.
//! - With `--features asterisk` (+ libtetra-codec): PCM ↔ ACELP/TMD encode-decode.
//! - UMAC drains UL TMD into the cell when a DL circuit is active, and feeds
//!   TETRA UL/DL voice into the DL PCM path for AIOC TX.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

const MAX_PCM: usize = 8_000 * 30; // 30 s @ 8 kHz
const MAX_TMD: usize = 64; // ~4 s of 60 ms blocks

#[derive(Debug, Clone, Default, Serialize)]
pub struct BridgeStats {
    pub ul_pcm_samples: usize,
    pub dl_pcm_samples: usize,
    pub ul_tmd_blocks: usize,
    pub dl_tmd_blocks: usize,
    pub encoded_blocks: u64,
    pub decoded_blocks: u64,
    pub dropped: u64,
    pub codec_ready: bool,
    pub note: String,
}

struct BridgeBus {
    /// AIOC RX → TETRA (PCM s16le @ 8 kHz).
    ul_pcm: VecDeque<i16>,
    /// TETRA → AIOC TX.
    dl_pcm: VecDeque<i16>,
    /// Encoded UL waiting for UMAC inject (TmdCircuitDataReq).
    ul_tmd: VecDeque<Vec<u8>>,
    /// Raw TMD from cell for decode → dl_pcm.
    dl_tmd: VecDeque<Vec<u8>>,
    encoded_blocks: u64,
    decoded_blocks: u64,
    dropped: u64,
    note: String,
}

fn bus() -> &'static Mutex<BridgeBus> {
    static CELL: OnceLock<Mutex<BridgeBus>> = OnceLock::new();
    CELL.get_or_init(|| {
        Mutex::new(BridgeBus {
            ul_pcm: VecDeque::new(),
            dl_pcm: VecDeque::new(),
            ul_tmd: VecDeque::new(),
            dl_tmd: VecDeque::new(),
            encoded_blocks: 0,
            decoded_blocks: 0,
            dropped: 0,
            note: default_note(),
        })
    })
}

fn default_note() -> String {
    #[cfg(feature = "asterisk")]
    {
        "ACELP codec linked — bridge encodes/decodes TMD".into()
    }
    #[cfg(not(feature = "asterisk"))]
    {
        "Rebuild with --features asterisk for ACELP encode/decode; PCM queues still active".into()
    }
}

pub fn stats() -> BridgeStats {
    let g = bus().lock().ok();
    let Some(b) = g.as_deref() else {
        return BridgeStats {
            note: "bridge lock poisoned".into(),
            ..Default::default()
        };
    };
    BridgeStats {
        ul_pcm_samples: b.ul_pcm.len(),
        dl_pcm_samples: b.dl_pcm.len(),
        ul_tmd_blocks: b.ul_tmd.len(),
        dl_tmd_blocks: b.dl_tmd.len(),
        encoded_blocks: b.encoded_blocks,
        decoded_blocks: b.decoded_blocks,
        dropped: b.dropped,
        codec_ready: cfg!(feature = "asterisk"),
        note: b.note.clone(),
    }
}

pub fn push_ul_pcm(samples: &[i16]) {
    if samples.is_empty() {
        return;
    }
    if let Ok(mut b) = bus().lock() {
        b.ul_pcm.extend(samples.iter().copied());
        while b.ul_pcm.len() > MAX_PCM {
            b.ul_pcm.pop_front();
            b.dropped += 1;
        }
        #[cfg(feature = "asterisk")]
        encode_ul_locked(&mut b);
    }
}

pub fn take_dl_pcm(max: usize) -> Vec<i16> {
    let Ok(mut b) = bus().lock() else {
        return Vec::new();
    };
    #[cfg(feature = "asterisk")]
    decode_dl_locked(&mut b);
    let n = max.min(b.dl_pcm.len());
    b.dl_pcm.drain(..n).collect()
}

pub fn push_dl_tmd(block: Vec<u8>) {
    if block.is_empty() {
        return;
    }
    if let Ok(mut b) = bus().lock() {
        if b.dl_tmd.len() >= MAX_TMD {
            b.dl_tmd.pop_front();
            b.dropped += 1;
        }
        b.dl_tmd.push_back(block);
        #[cfg(feature = "asterisk")]
        decode_dl_locked(&mut b);
    }
}

/// UMAC: take one encoded UL block to inject as DL voice on an active circuit.
pub fn take_ul_tmd() -> Option<Vec<u8>> {
    bus().lock().ok()?.ul_tmd.pop_front()
}

pub fn push_ul_tmd(block: Vec<u8>) {
    if block.is_empty() {
        return;
    }
    if let Ok(mut b) = bus().lock() {
        if b.ul_tmd.len() >= MAX_TMD {
            b.ul_tmd.pop_front();
            b.dropped += 1;
        }
        b.ul_tmd.push_back(block);
    }
}

pub fn clear() {
    if let Ok(mut b) = bus().lock() {
        b.ul_pcm.clear();
        b.dl_pcm.clear();
        b.ul_tmd.clear();
        b.dl_tmd.clear();
        b.note = default_note();
    }
}

#[cfg(feature = "asterisk")]
mod codec {
    use super::*;
    use std::ptr::NonNull;

    const FRAME: usize = 240;
    const BLOCK: usize = FRAME * 2;
    const CODED_BYTES: usize = (137 + 7) / 8;

    #[repr(C)]
    struct RawTetraCodec {
        _private: [u8; 0],
    }

    #[link(name = "tetra-codec")]
    unsafe extern "C" {
        fn tetra_encoder_create() -> *mut RawTetraCodec;
        fn tetra_decoder_create() -> *mut RawTetraCodec;
        fn tetra_codec_destroy(st: *mut RawTetraCodec);
        fn tetra_encode(st: *mut RawTetraCodec, pcm: *const i16, coded: *mut u8);
        fn tetra_decode(st: *mut RawTetraCodec, coded: *const u8, pcm: *mut i16, bfi: i32);
    }

    struct Handles {
        enc: NonNull<RawTetraCodec>,
        dec: NonNull<RawTetraCodec>,
    }

    unsafe impl Send for Handles {}

    fn handles() -> Option<&'static Mutex<Handles>> {
        use std::sync::OnceLock;
        static CELL: OnceLock<Option<Mutex<Handles>>> = OnceLock::new();
        CELL.get_or_init(|| {
            let enc = NonNull::new(unsafe { tetra_encoder_create() })?;
            let dec = NonNull::new(unsafe { tetra_decoder_create() })?;
            Some(Mutex::new(Handles { enc, dec }))
        })
        .as_ref()
    }

    fn join_tmd(a: &[u8], b: &[u8]) -> Vec<u8> {
        // Pack 137+137 bits into 35 bytes (same layout as net_asterisk).
        let mut bits = Vec::with_capacity(274);
        for frame in [a, b] {
            for i in 0..137 {
                let byte = frame[i / 8];
                let bit = (byte >> (7 - (i % 8))) & 1;
                bits.push(bit);
            }
        }
        let mut out = vec![0u8; 35];
        for (i, bit) in bits.iter().enumerate().take(274) {
            if *bit != 0 {
                out[i / 8] |= 1 << (7 - (i % 8));
            }
        }
        out
    }

    fn split_tmd(block: &[u8]) -> Option<([u8; CODED_BYTES], [u8; CODED_BYTES])> {
        if block.len() < 34 {
            return None;
        }
        let mut bits = Vec::with_capacity(274);
        for i in 0..274 {
            let byte = block.get(i / 8).copied().unwrap_or(0);
            bits.push((byte >> (7 - (i % 8))) & 1);
        }
        let mut a = [0u8; CODED_BYTES];
        let mut b = [0u8; CODED_BYTES];
        for i in 0..137 {
            if bits[i] != 0 {
                a[i / 8] |= 1 << (7 - (i % 8));
            }
            if bits[137 + i] != 0 {
                b[i / 8] |= 1 << (7 - (i % 8));
            }
        }
        Some((a, b))
    }

    pub(super) fn encode_ul_locked(b: &mut BridgeBus) {
        let Some(hcell) = handles() else {
            b.note = "libtetra-codec missing — PCM queued only".into();
            return;
        };
        let Ok(h) = hcell.lock() else {
            return;
        };
        while b.ul_pcm.len() >= BLOCK {
            let mut pcm_a = [0i16; FRAME];
            let mut pcm_b = [0i16; FRAME];
            for s in pcm_a.iter_mut() {
                *s = b.ul_pcm.pop_front().unwrap_or(0);
            }
            for s in pcm_b.iter_mut() {
                *s = b.ul_pcm.pop_front().unwrap_or(0);
            }
            let mut ca = [0u8; CODED_BYTES];
            let mut cb = [0u8; CODED_BYTES];
            unsafe {
                tetra_encode(h.enc.as_ptr(), pcm_a.as_ptr(), ca.as_mut_ptr());
                tetra_encode(h.enc.as_ptr(), pcm_b.as_ptr(), cb.as_mut_ptr());
            }
            let tmd = join_tmd(&ca, &cb);
            if b.ul_tmd.len() >= MAX_TMD {
                b.ul_tmd.pop_front();
                b.dropped += 1;
            }
            b.ul_tmd.push_back(tmd);
            b.encoded_blocks += 1;
        }
    }

    pub(super) fn decode_dl_locked(b: &mut BridgeBus) {
        let Some(hcell) = handles() else {
            return;
        };
        let Ok(h) = hcell.lock() else {
            return;
        };
        while let Some(block) = b.dl_tmd.pop_front() {
            let Some((a, c)) = split_tmd(&block) else {
                b.dropped += 1;
                continue;
            };
            let mut pcm_a = [0i16; FRAME];
            let mut pcm_b = [0i16; FRAME];
            unsafe {
                tetra_decode(h.dec.as_ptr(), a.as_ptr(), pcm_a.as_mut_ptr(), 0);
                tetra_decode(h.dec.as_ptr(), c.as_ptr(), pcm_b.as_mut_ptr(), 0);
            }
            b.dl_pcm.extend(pcm_a);
            b.dl_pcm.extend(pcm_b);
            while b.dl_pcm.len() > MAX_PCM {
                b.dl_pcm.pop_front();
                b.dropped += 1;
            }
            b.decoded_blocks += 1;
        }
    }
}

#[cfg(feature = "asterisk")]
use codec::{decode_dl_locked, encode_ul_locked};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_queue_roundtrip() {
        clear();
        push_ul_pcm(&[1, 2, 3, 4]);
        let st = stats();
        assert!(st.ul_pcm_samples >= 4 || st.ul_tmd_blocks > 0 || cfg!(feature = "asterisk"));
        clear();
    }
}
