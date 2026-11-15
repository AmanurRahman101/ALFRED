//! Edge neural text-to-speech — the same premium voices Microsoft Edge uses
//! for Read Aloud, synthesized directly over the public Edge websocket.
//!
//! This module is self-contained and shared by the GUI server and the TUI:
//! both crates include it with `#[path = "../tts_edge.rs"]`. It implements the
//! `Sec-MS-GEC` request token (a Microsoft time-derived DRM digest) natively, so
//! ALFRED gets natural neural speech without Python, API keys, or extra
//! services. If the network or service is unavailable the callers fall back to
//! the local SAPI voice.

#![allow(dead_code)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const WSS_URL: &str = "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
const SEC_MS_GEC_VERSION: &str = "2-143.0.3650.75";
const OUTPUT_MP3: &str = "audio-24khz-48kbitrate-mono-mp3";
const OUTPUT_WAV: &str = "riff-24khz-16bit-mono-pcm";

/// Curated voices that sound at home in the command center. ALFRED defaults to
/// the calm British butler, with alternatives for pacing and warmth.
pub const DEFAULT_VOICE: &str = "en-GB-RyanNeural";

#[derive(Debug, Clone, Copy)]
pub struct VoiceChoice {
    pub id: &'static str,
    pub label: &'static str,
    pub accent: &'static str,
    pub gender: &'static str,
    pub description: &'static str,
}

pub const CURATED_VOICES: &[VoiceChoice] = &[
    VoiceChoice {
        id: "en-GB-RyanNeural",
        label: "Ryan",
        accent: "British",
        gender: "Male",
        description: "Calm, dry-witted butler. ALFRED's default.",
    },
    VoiceChoice {
        id: "en-GB-ThomasNeural",
        label: "Thomas",
        accent: "British",
        gender: "Male",
        description: "Deeper, deliberate delivery for briefings.",
    },
    VoiceChoice {
        id: "en-GB-SoniaNeural",
        label: "Sonia",
        accent: "British",
        gender: "Female",
        description: "Polished and precise, with a warm edge.",
    },
    VoiceChoice {
        id: "en-US-AndrewMultilingualNeural",
        label: "Andrew",
        accent: "American",
        gender: "Male",
        description: "Natural, conversational, quietly confident.",
    },
    VoiceChoice {
        id: "en-US-AriaNeural",
        label: "Aria",
        accent: "American",
        gender: "Female",
        description: "Bright and articulate; excellent for long reads.",
    },
    VoiceChoice {
        id: "en-US-EmmaMultilingualNeural",
        label: "Emma",
        accent: "American",
        gender: "Female",
        description: "Light, friendly, and quick.",
    },
    VoiceChoice {
        id: "en-AU-WilliamMultilingualNeural",
        label: "William",
        accent: "Australian",
        gender: "Male",
        description: "Relaxed and clear for hands-free work.",
    },
];

pub fn is_known_voice(id: &str) -> bool {
    CURATED_VOICES.iter().any(|v| v.id == id)
}

/// Strip markdown so ALFRED never reads asterisks, backticks, or code fences.
pub fn clean_for_speech(text: &str, cap: usize) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        let l = l
            .trim_start_matches('#')
            .trim()
            .replace("**", "")
            .replace("__", "")
            .replace('`', "")
            .replace("[ ]", "")
            .replace("[x]", "");
        if l.is_empty() {
            continue;
        }
        let bullet = l.starts_with("- ") || l.starts_with("* ") || l.starts_with("+ ");
        let l = if bullet { l[2..].trim_start().to_string() } else { l };
        out.push_str(&l);
        if !l.ends_with('.') && !l.ends_with('!') && !l.ends_with('?') && !l.ends_with(':') {
            out.push('.');
        }
        out.push(' ');
    }
    let cleaned = out.trim();
    if cleaned.chars().count() <= cap {
        cleaned.to_string()
    } else {
        let mut clipped = String::new();
        for ch in cleaned.chars().take(cap.saturating_sub(1)) {
            clipped.push(ch);
        }
        // Cut at the last sentence boundary so we never end mid-word.
        if let Some(idx) = clipped.rfind(['.', '!', '?']) {
            clipped.truncate(idx + 1);
        }
        clipped.push('…');
        clipped
    }
}

/// Synthesize speech to MP3 bytes using the Edge Read Aloud endpoint.
pub async fn synthesize_mp3(text: &str, voice: &str, rate_pct: i32) -> Result<Vec<u8>, String> {
    synthesize(text, voice, rate_pct, OUTPUT_MP3, true).await
}

/// Synthesize speech to a 24 kHz 16-bit mono WAV for local players.
pub async fn synthesize_wav(text: &str, voice: &str, rate_pct: i32) -> Result<Vec<u8>, String> {
    synthesize(text, voice, rate_pct, OUTPUT_WAV, false).await
}

async fn synthesize(
    text: &str,
    voice: &str,
    rate_pct: i32,
    output_format: &str,
    _mp3: bool,
) -> Result<Vec<u8>, String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;

    let voice = if voice.trim().is_empty() { DEFAULT_VOICE } else { voice.trim() };
    let spoken = clean_for_speech(text, 1800);
    if spoken.trim().is_empty() {
        return Err("Nothing to speak".into());
    }

    let now = unix_seconds();
    let connection_id = random_hex(16);
    let token = sec_ms_gec_v2(now as f64);
    let url = format!(
        "{WSS_URL}?TrustedClientToken={TRUSTED_CLIENT_TOKEN}&ConnectionId={connection_id}&Sec-MS-GEC={token}&Sec-MS-GEC-Version={SEC_MS_GEC_VERSION}"
    );

    let request = url.into_client_request().map_err(|e| e.to_string())?;
    let (mut socket, _response) = tokio::time::timeout(
        Duration::from_secs(8),
        tokio_tungstenite::connect_async(request_with_headers(request)),
    )
    .await
    .map_err(|_| "Edge TTS connection timed out".to_string())?
    .map_err(|e| format!("Edge TTS connect failed: {e}"))?;

    // 1. synthesis config
    let config = format!(
        "X-Timestamp:{}Z\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"{output_format}\"}}}}}}}}",
        http_timestamp()
    );
    socket
        .send(Message::Text(config.into()))
        .await
        .map_err(|e| format!("Edge TTS config failed: {e}"))?;

    // 2. SSML request
    let request_id = random_hex(16);
    let rate_str = if rate_pct == 0 {
        "+0%".to_string()
    } else if rate_pct > 0 {
        format!("+{}%", rate_pct.clamp(-100, 100))
    } else {
        format!("{}%", rate_pct.clamp(-100, 100))
    };
    let ssml = format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'><voice name='{voice}'><prosody pitch='+0Hz' rate='{rate_str}' volume='+0%'>{}</prosody></voice></speak>",
        xml_escape(&spoken)
    );
    let payload = format!(
        "X-RequestId:{request_id}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{}Z\r\nPath:ssml\r\n\r\n{ssml}",
        http_timestamp()
    );
    socket
        .send(Message::Text(payload.into()))
        .await
        .map_err(|e| format!("Edge TTS request failed: {e}"))?;

    let mut audio: Vec<u8> = Vec::with_capacity(64 * 1024);
    let deadline = tokio::time::sleep(Duration::from_secs(25));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => return Err("Edge TTS timed out while reading audio".into()),
            message = socket.next() => {
                let Some(message) = message else {
                    return Err("Edge TTS closed the stream unexpectedly".into());
                };
                let message = message.map_err(|e| format!("Edge TTS stream error: {e}"))?;
                match message {
                    Message::Binary(data) => {
                        if data.len() < 2 {
                            continue;
                        }
                        let header_len = u16::from_be_bytes([data[0], data[1]]) as usize;
                        if header_len + 2 > data.len() {
                            continue;
                        }
                        let header = String::from_utf8_lossy(&data[2..2 + header_len]);
                        let is_audio = header
                            .lines()
                            .any(|line| line.trim().eq_ignore_ascii_case("Path:audio"));
                        if is_audio {
                            audio.extend_from_slice(&data[2 + header_len..]);
                        }
                    }
                    Message::Text(text) => {
                        if text.contains("Path:turn.end") {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }

    if audio.is_empty() {
        return Err("Edge TTS returned no audio".into());
    }
    Ok(audio)
}

fn request_with_headers(
    mut request: tokio_tungstenite::tungstenite::handshake::client::Request,
) -> tokio_tungstenite::tungstenite::handshake::client::Request {
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    let headers = request.headers_mut();
    let ua = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36 Edg/143.0.0.0"
    );
    let pairs: [(&str, String); 8] = [
        ("Pragma", "no-cache".into()),
        ("Cache-Control", "no-cache".into()),
        ("Origin", "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold".into()),
        ("User-Agent", ua),
        ("Accept-Encoding", "gzip, deflate, br".into()),
        ("Accept-Language", "en-US,en;q=0.9".into()),
        ("Cookie", format!("muid={};", random_hex(16).to_uppercase())),
        ("Sec-WebSocket-Version", "13".into()),
    ];
    for (name, value) in pairs {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    }
    request
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn http_timestamp() -> String {
    // Edge expects an RFC 1123-ish timestamp; the service only checks shape.
    let secs = unix_seconds();
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (hour, min, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (year, month, day) = civil_from_days(days as i64);
    let weekdays = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let weekday = weekdays[(days % 7) as usize];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{weekday}, {day:02} {} {year} {hour:02}:{min:02}:{sec:02} GMT",
        months[(month - 1) as usize]
    )
}

/// Howard Hinnant's days-to-civil conversion.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\'' => out.push_str("&apos;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 9 || (c as u32) > 13 && (c as u32) < 32 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn random_hex(bytes: usize) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(bytes * 2);
    while out.len() < bytes * 2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        hasher.write_usize(std::process::id() as usize);
        let value = hasher.finish();
        out.push_str(&format!("{value:016x}"));
    }
    out.truncate(bytes * 2);
    out
}

// ---------------------------------------------------------------------------
// Sec-MS-GEC token
// ---------------------------------------------------------------------------
// Edge refuses synthesis without a token derived from the current Windows file
// time (rounded to five minutes) and the trusted client id. Microsoft's digest
// is a variant of SHA-256 plus a 64-bit "CS64" mixer; both are reproduced here
// exactly so the token matches the service's expectation.

const WIN_EPOCH: u64 = 11_644_473_600;
const SHA256_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB,
    0x5BE0CD19,
];
const SHA256_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4,
    0x03EFFBD2,
];
const SHA256_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0,
    0xF9E70AB6, 0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];
const SHA256_ROUND_CONSTANTS: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4,
    0xAB1C5ED5, 0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE,
    0x9BDC06A7, 0xC19BF174, 0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F,
    0x4A7484AA, 0x5CB0A9DC, 0x76F988DA, 0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7,
    0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967, 0x27B70A85, 0x2E1B2138, 0x4D2C6DFC,
    0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85, 0xA2BFE8A1, 0xA81A664B,
    0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070, 0x19A4C116,
    0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7,
    0xC67178F2,
];
const SHA256_ADJUSTMENT: u32 = 0xC9DC06A7;
const SHA256_SIGMA0_ADJUSTMENT: u32 = 0x059C0B80;
const SHA256_SIGMA1_ADJUSTMENT: u32 = 0x000B92C0;
const CS64_COEFFICIENTS: [(u32, u32); 14] = [
    (0xE82E91B1, 0xB32700D0),
    (0x44DE24C6, 0x88DFF51D),
    (0x3BEB65BC, 0x29514038),
    (0xC89C5933, 0xB328CBDF),
    (0x8D1EC211, 0xD405B4D5),
    (0x314EF5D5, 0x26E55F3C),
    (0xE92491B1, 0x607801C6),
    (0xF0A5B9D5, 0x82B2C1FB),
    (0x06064CF3, 0xFA51A3DA),
    (0xDA79FA60, 0x207CC464),
    (0xBED20560, 0x3C3C74F3),
    (0x89F9C9F8, 0xD2D14B61),
    (0x35FA38C6, 0xBB04A2C1),
    (0xCB49E3C6, 0xC5626167),
];
const CS64_FACTOR: u32 = 0x82893933;
const CS64_ADJUSTMENT0: u32 = 0xF2F90B1A;
const CS64_ADJUSTMENT1: u32 = 0x0B1A0000;

fn rol16(value: u32) -> u32 {
    value.rotate_left(16)
}

fn small_sigma0(value: u32) -> u32 {
    (value >> 7) ^ (value << 25) ^ (value >> 18) ^ (value << 14) ^ (value >> 3)
}

fn small_sigma1(value: u32) -> u32 {
    (value >> 17) ^ (value << 15) ^ (value >> 19) ^ (value << 13) ^ (value >> 10)
}

fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let mut padded = data.to_vec();
    while padded.len() % 4 != 0 {
        padded.push(0);
    }
    let mut words: Vec<u32> = padded
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    if words.len() % 2 != 0 {
        words.push(0);
    }
    words
}

fn sha256_rounds(state: [u32; 8], words: &[u32], first_round: usize) -> [u32; 8] {
    let mut a = state[0];
    let mut b = state[1];
    let mut c = state[2];
    let mut d = state[3];
    let mut e = state[4];
    let mut f = state[5];
    let mut g = state[6];
    let mut h = state[7];
    for i in first_round..64 {
        let constant = if first_round == 14 && i == 14 {
            SHA256_ADJUSTMENT
        } else {
            SHA256_ROUND_CONSTANTS[i]
        };
        let rot_e = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let t1 = h
            .wrapping_add(rot_e)
            .wrapping_add(g ^ (e & (f ^ g)))
            .wrapping_add(constant)
            .wrapping_add(words[i]);
        let rot_a = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let t2 = rot_a.wrapping_add((a & b) | (c & (a | b)));
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    [a, b, c, d, e, f, g, h]
}

fn expand_schedule(words: &mut [u32; 64], first_word: usize) {
    for i in first_word..64 {
        let x = words[i - 2];
        let y = words[i - 15];
        let sigma1 = x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10);
        let sigma0 = y.rotate_right(7) ^ y.rotate_right(18) ^ (y >> 3);
        words[i] = sigma1
            .wrapping_add(words[i - 7])
            .wrapping_add(sigma0)
            .wrapping_add(words[i - 16]);
    }
}

fn sha256_init(data: &[u8]) -> [u32; 8] {
    let mut words = [0u32; 64];
    words[..14].copy_from_slice(&SHA256_SCHEDULE);
    words[14] = ((data[0] as u32) << 16) | ((data[1] as u32) << 8) | data[2] as u32;
    words[15] = u32::from_be_bytes([data[3], data[4], data[5], data[6]]);

    for index in 16..30 {
        let mut value = SHA256_SCHEDULE[index - 16];
        if index >= 16 {
            let mut sigma = small_sigma1(words[index - 2]);
            if index == 16 {
                sigma ^= SHA256_SIGMA1_ADJUSTMENT;
            }
            value = value.wrapping_add(sigma);
        }
        if index >= 21 {
            value = value.wrapping_add(words[index - 7]);
        }
        if index >= 29 {
            let mut sigma = small_sigma0(words[index - 15]);
            if index == 29 {
                sigma ^= SHA256_SIGMA0_ADJUSTMENT;
            }
            value = value.wrapping_add(sigma);
        }
        words[index] = value;
    }
    words[30] = small_sigma1(words[28])
        .wrapping_add(words[23])
        .wrapping_add(small_sigma0(words[15]))
        .wrapping_add(words[14])
        .wrapping_add(SHA256_ADJUSTMENT)
        .wrapping_sub(SHA256_ROUND_CONSTANTS[14]);

    expand_schedule(&mut words, 31);
    let working = sha256_rounds(SHA256_STATE, &words, 14);
    let mut result = [0u32; 8];
    for i in 0..8 {
        result[i] = SHA256_INITIAL[i].wrapping_add(working[i]);
    }
    result
}

fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let length = 57 + data.len();
    let mut padded = data[7..].to_vec();
    padded.push(0x80);
    let pad_len = (55usize.wrapping_sub(length)) % 64;
    padded.extend(std::iter::repeat(0).take(pad_len));
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());

    let mut state = sha256_init(data);
    for chunk in padded.chunks_exact(64) {
        let mut words = [0u32; 64];
        for i in 0..16 {
            words[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        expand_schedule(&mut words, 16);
        let working = sha256_rounds(state, &words, 0);
        for i in 0..8 {
            state[i] = state[i].wrapping_add(working[i]);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&state[i].to_be_bytes());
    }
    out
}

fn cs64_digest(data: &[u8], digest: [u8; 32]) -> (u32, u32) {
    let key_a = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 1;
    let key_b = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) | 1;
    let factors = [
        key_a.wrapping_mul(CS64_FACTOR),
        key_b.wrapping_mul(CS64_FACTOR),
    ];

    let mut terms: Vec<u32> = Vec::with_capacity(CS64_COEFFICIENTS.len() + data.len() / 4 + 8);
    let mut offsets: Vec<u32> = Vec::with_capacity(CS64_COEFFICIENTS.len() + data.len() / 4 + 8);
    for (index, (coefficient, offset)) in CS64_COEFFICIENTS.iter().enumerate() {
        terms.push(coefficient.wrapping_mul(factors[index % 2]));
        offsets.push(*offset);
    }

    let mut prefixed = Vec::with_capacity(data.len() + 1);
    prefixed.push(0u8);
    prefixed.extend_from_slice(data);
    for (index, word) in words_le4_even(&prefixed).into_iter().enumerate() {
        let key = if index % 2 == 0 { key_a } else { key_b };
        let mut term = word.wrapping_mul(key);
        let mut offset = rol16(word).wrapping_mul(if index % 2 == 0 {
            0xEF0569FB
        } else {
            0xC31713DB
        });
        if index == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }

    let mut swap_acc: u32 = 0;
    let mut swap_last: u32 = 0;
    let mut state: u32 = 0;
    let mut acc: u32 = 0;

    for index in (0..terms.len()).step_by(2) {
        let x = terms[index];
        let y = terms[index + 1];

        let mut t = rol16(offsets[index].wrapping_add(x));
        let q = t.wrapping_mul(0x76F50F34);
        swap_acc = swap_acc.wrapping_add(rol16(q).wrapping_mul(0xC3EFEA97).wrapping_add(q));

        t = rol16(offsets[index + 1].wrapping_add(y));
        let q = t.wrapping_mul(0x1881CE3C);
        swap_last = rol16(q).wrapping_mul(0x35BD1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = rol16(state).wrapping_mul(0xCF98B111);
        state = rol16(state).wrapping_mul(0x87085B9F);
        state = rol16(state).wrapping_mul(0x12CEB96D);
        state = rol16(state).wrapping_mul(0x257E1D83);
        acc = acc.wrapping_add(state);

        let mut t = state.wrapping_mul(key_b).wrapping_add(y);
        t = rol16(t).wrapping_mul(0xA27416F5);
        t = rol16(t).wrapping_mul(0xD38396FF);
        state = rol16(rol16(t).wrapping_mul(0x7C932B89)).wrapping_mul(0xBFA49F69);
        acc = acc.wrapping_add(state);
    }

    (swap_last ^ state, swap_acc ^ acc)
}

/// Generate the `Sec-MS-GEC` token for a Unix timestamp (seconds).
pub fn sec_ms_gec_v2(unix_timestamp: f64) -> String {
    let mut ticks = unix_timestamp + WIN_EPOCH as f64;
    ticks -= ticks % 300.0;
    ticks *= 10_000_000.0;
    let data = format!("{ticks:.0}{TRUSTED_CLIENT_TOKEN}");
    let digest = sha256_digest(data.as_bytes());
    let (cs64_lo, cs64_hi) = cs64_digest(data.as_bytes(), digest);
    let sha_hex: String = digest.iter().map(|b| format!("{b:02X}")).collect();
    // The reference token packs the two CS64 words little-endian, then hexes
    // the eight bytes in order.
    let mut cs64_hex = String::with_capacity(16);
    for byte in cs64_lo
        .to_le_bytes()
        .iter()
        .chain(cs64_hi.to_le_bytes().iter())
    {
        cs64_hex.push_str(&format!("{byte:02X}"));
    }
    format!("{cs64_hex}-{sha_hex}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_matches_reference_vectors() {
        assert_eq!(
            sec_ms_gec_v2(1_700_000_000.0),
            "2CD23A2CA0B2595A-F3C846C370E05F9CC83ACC5F995C5F5D87A4D0F14CE8936A0F902E64099E38A2"
        );
        assert_eq!(
            sec_ms_gec_v2(1_763_000_000.0),
            "3689BC1F78238B9A-DD2A2B71647FAA9B316154E46E5EEA92B85708C5C753EC77984ED8A78A848763"
        );
        assert_eq!(
            sec_ms_gec_v2(1_700_000_123.0),
            "0919602B5750900A-EC9DD394F23CB5635CF62A0E8E24136DCD32B26D10C543B10082E482D7516397"
        );
    }

    #[tokio::test]
    #[ignore = "hits the live Edge TTS service"]
    async fn live_edge_tts_returns_mp3() {
        let audio = synthesize_mp3("Good evening, Sir. All systems are ready.", DEFAULT_VOICE, 0)
            .await
            .expect("live Edge synthesis");
        assert!(audio.len() > 2_000, "expected audible MP3, got {} bytes", audio.len());
        assert_eq!(audio[0], 0xFF, "MP3 frame sync byte");
        assert_eq!(audio[1] & 0xE0, 0xE0, "MP3 frame sync bits");
    }

    #[test]
    fn speech_cleaner_strips_markdown() {
        let text = "# Status\n**All good.** `cargo test` passed.\n```\nsecret\n```\n- next item";
        let cleaned = clean_for_speech(text, 500);
        assert!(!cleaned.contains('#'));
        assert!(!cleaned.contains('*'));
        assert!(!cleaned.contains('`'));
        assert!(!cleaned.contains("secret"));
        assert!(cleaned.contains("All good."));
        assert!(cleaned.contains("next item."));
    }
}
