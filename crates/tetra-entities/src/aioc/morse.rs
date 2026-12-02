//! Simple CW / Morse tone generator for AIOC beacon mode (PCM s16le mono).

const MORSE: &[(&str, &str)] = &[
    ("A", ".-"),
    ("B", "-..."),
    ("C", "-.-."),
    ("D", "-.."),
    ("E", "."),
    ("F", "..-."),
    ("G", "--."),
    ("H", "...."),
    ("I", ".."),
    ("J", ".---"),
    ("K", "-.-"),
    ("L", ".-.."),
    ("M", "--"),
    ("N", "-."),
    ("O", "---"),
    ("P", ".--."),
    ("Q", "--.-"),
    ("R", ".-."),
    ("S", "..."),
    ("T", "-"),
    ("U", "..-"),
    ("V", "...-"),
    ("W", ".--"),
    ("X", "-..-"),
    ("Y", "-.--"),
    ("Z", "--.."),
    ("0", "-----"),
    ("1", ".----"),
    ("2", "..---"),
    ("3", "...--"),
    ("4", "....-"),
    ("5", "....."),
    ("6", "-...."),
    ("7", "--..."),
    ("8", "---.."),
    ("9", "----."),
    ("/", "-..-."),
    ("=", "-...-"),
    ("?", "..--.."),
    (".", ".-.-.-"),
    (",", "--..--"),
    (" ", " "),
];

fn pattern_for(ch: char) -> Option<&'static str> {
    let up = ch.to_ascii_uppercase();
    let key = up.to_string();
    MORSE.iter().find(|(k, _)| *k == key).map(|(_, p)| *p)
}

/// Render `text` as 800 Hz Morse at `sample_rate`, ~18 WPM (dit ≈ 67 ms).
pub fn render_morse_pcm(text: &str, sample_rate: u32) -> Vec<i16> {
    let dit_ms = 67u32;
    let dit_samples = ((sample_rate as u64) * dit_ms as u64 / 1000) as usize;
    let freq = 800.0_f64;
    let mut out = Vec::new();
    let mut push_tone = |units: u32, tone: bool| {
        let n = dit_samples.saturating_mul(units as usize);
        for i in 0..n {
            if tone {
                let t = i as f64 / sample_rate as f64;
                let s = (2.0 * std::f64::consts::PI * freq * t).sin();
                // Raised-cosine edges on first/last 8 samples of each tone burst.
                let env = if n > 16 {
                    if i < 8 {
                        i as f64 / 8.0
                    } else if i + 8 >= n {
                        (n - i) as f64 / 8.0
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                out.push((s * env * 0.35 * i16::MAX as f64) as i16);
            } else {
                out.push(0);
            }
        }
    };

    for ch in text.chars() {
        if ch == ' ' {
            push_tone(7, false); // word gap (extra beyond letter gap)
            continue;
        }
        let Some(pat) = pattern_for(ch) else {
            continue;
        };
        for (idx, sym) in pat.chars().enumerate() {
            match sym {
                '.' => push_tone(1, true),
                '-' => push_tone(3, true),
                ' ' => push_tone(3, false),
                _ => {}
            }
            if idx + 1 < pat.len() && pat.as_bytes()[idx + 1] != b' ' {
                push_tone(1, false); // intra-character gap
            }
        }
        push_tone(3, false); // inter-character gap
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vvv_produces_samples() {
        let pcm = render_morse_pcm("VVV DE FLOW", 8000);
        assert!(pcm.len() > 8000); // >1 s
        assert!(pcm.iter().any(|s| *s != 0));
    }
}
