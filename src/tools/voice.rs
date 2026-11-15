//! Voice stack — Alfred speaks (SAPI / WinRT / Piper TTS with barge-in stop)
//! and listens (microphone dictation + WAV/Telegram voice-note transcription via ffmpeg).

use crate::config::{truncate, VoiceConfig};
use crate::core::Event;
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::system::run_ps;
use super::Ctx;

const SPEAK_CAP: usize = 900;

static ACTIVE_TTS_PID: AtomicU32 = AtomicU32::new(0);
static ACTIVE_STT_PID: AtomicU32 = AtomicU32::new(0);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
static MIC_RECORDING: AtomicBool = AtomicBool::new(false);

fn ps_quote(s: &str) -> String {
    s.replace('\r', " ").replace('\n', " ").replace('\'', "''")
}

/// Strip markdown decoration so Alfred doesn't read asterisks aloud.
pub fn clean_for_speech(text: &str) -> String {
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
            .replace('`', "");
        if !l.is_empty() {
            out.push_str(&l);
            if !l.ends_with('.') && !l.ends_with('!') && !l.ends_with('?') {
                out.push('.');
            }
            out.push(' ');
        }
    }
    truncate(out.trim(), SPEAK_CAP)
}

/// Barge-in: immediately halt any active speech synthesis or microphone capture.
pub fn stop_speaking() {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
    for atom in [&ACTIVE_TTS_PID, &ACTIVE_STT_PID] {
        let pid = atom.swap(0, Ordering::SeqCst);
        if pid != 0 {
            if cfg!(windows) {
                let _ = Command::new("taskkill")
                    .args(["/PID", &pid.to_string(), "/T", "/F"])
                    .output();
            } else {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
            }
        }
    }
}

#[allow(dead_code)]
pub fn is_listening() -> bool {
    MIC_RECORDING.load(Ordering::SeqCst) || ACTIVE_STT_PID.load(Ordering::SeqCst) != 0
}

/// Locate the installed Handy (`handy.exe`) speech-to-text binary.
pub fn find_handy_exe() -> Option< std::path::PathBuf > {
    if let Ok(p) = which::which("handy") {
        return Some(p);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = Path::new(&local).join("Handy").join("handy.exe");
        if p.exists() {
            return Some(p);
        }
    }
    let fallback = Path::new("C:\\Program Files\\Handy\\handy.exe");
    if fallback.exists() {
        return Some(fallback.to_path_buf());
    }
    None
}

/// Transcribe a 16kHz mono WAV file using Handy (`handy.exe --transcribe-file <wav> --json`)
/// with its already-loaded GPU Whisper / Parakeet model.
pub fn transcribe_with_handy(wav_path: &Path) -> Option<String> {
    let handy = find_handy_exe()?;
    let mut cmd = Command::new(&handy);
    if let Some(dir) = handy.parent() {
        cmd.current_dir(dir);
    }
    let out = cmd
        .args([
            "--transcribe-file",
            &wav_path.display().to_string(),
            "--json",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;

    let stdout_str = String::from_utf8_lossy(&out.stdout);
    for line in stdout_str.lines().rev() {
        let l = line.trim();
        if l.starts_with('{') && l.ends_with('}') {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(l) {
                if let Some(t) = v["text"].as_str() {
                    return Some(t.trim().to_string());
                }
            }
        }
    }
    None
}

#[cfg(windows)]
mod winmm_mic {
    use super::*;
    use std::io::Write;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveInOpen(
            phwi: *mut usize,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveInPrepareHeader(hwi: usize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInUnprepareHeader(hwi: usize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInAddBuffer(hwi: usize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInStart(hwi: usize) -> u32;
        fn waveInStop(hwi: usize) -> u32;
        fn waveInReset(hwi: usize) -> u32;
        fn waveInClose(hwi: usize) -> u32;
    }

    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const WHDR_DONE: u32 = 0x0000_0001;

    /// Record 16kHz 16-bit mono PCM audio from the default Windows microphone
    /// while streaming live volume & voice-activity events to `ctx.sink`.
    /// Automatically stops ~1.3s after the user finishes speaking (or on Esc).
    pub fn record_16k_mono_wav(ctx: &Ctx, wav_path: &Path, max_secs: u64) -> Result<bool, String> {
        STOP_REQUESTED.store(false, Ordering::SeqCst);
        MIC_RECORDING.store(true, Ordering::SeqCst);

        let sample_rate = 16_000u32;
        let wfx = WaveFormatEx {
            w_format_tag: 1, // WAVE_FORMAT_PCM
            n_channels: 1,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: sample_rate * 2,
            n_block_align: 2,
            w_bits_per_sample: 16,
            cb_size: 0,
        };

        let mut hwi: usize = 0;
        let rc = unsafe { waveInOpen(&mut hwi, WAVE_MAPPER, &wfx, 0, 0, 0) };
        if rc != 0 {
            MIC_RECORDING.store(false, Ordering::SeqCst);
            return Err(format!("Microphone open failed (waveInOpen code {})", rc));
        }

        let chunk_samples = 1600usize; // 100ms per chunk at 16kHz
        let chunk_bytes = chunk_samples * 2;
        let max_chunks = (max_secs.clamp(3, 25) as usize) * 10;
        let mut all_pcm: Vec<u8> = Vec::with_capacity(chunk_bytes * max_chunks);

        let mut speech_started = false;
        let mut silent_chunks_after_speech = 0usize;
        let mut voiced_chunks = 0usize;

        unsafe {
            waveInStart(hwi);
        }

        for chunk_idx in 0..max_chunks {
            if STOP_REQUESTED.load(Ordering::SeqCst) {
                break;
            }
            let mut buf = vec![0u8; chunk_bytes];
            let mut hdr = WaveHdr {
                lp_data: buf.as_mut_ptr(),
                dw_buffer_length: chunk_bytes as u32,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: std::ptr::null_mut(),
                reserved: 0,
            };
            let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
            unsafe {
                if waveInPrepareHeader(hwi, &mut hdr, hdr_size) != 0 {
                    break;
                }
                if waveInAddBuffer(hwi, &mut hdr, hdr_size) != 0 {
                    let _ = waveInUnprepareHeader(hwi, &mut hdr, hdr_size);
                    break;
                }
            }

            let wait_start = std::time::Instant::now();
            while (hdr.dw_flags & WHDR_DONE) == 0 {
                if STOP_REQUESTED.load(Ordering::SeqCst)
                    || wait_start.elapsed() > std::time::Duration::from_millis(500)
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }

            let recorded = (hdr.dw_bytes_recorded as usize).min(chunk_bytes);
            unsafe {
                let _ = waveInUnprepareHeader(hwi, &mut hdr, hdr_size);
            }
            if recorded == 0 {
                continue;
            }
            all_pcm.extend_from_slice(&buf[..recorded]);

            // Calculate RMS & peak level (0..100) from 16-bit PCM samples
            let mut sum_sq: f64 = 0.0;
            let mut max_abs: i32 = 0;
            let n_samples = recorded / 2;
            for s in buf[..recorded].chunks_exact(2) {
                let val = i16::from_le_bytes([s[0], s[1]]) as i32;
                let abs = val.abs();
                if abs > max_abs {
                    max_abs = abs;
                }
                sum_sq += (val as f64) * (val as f64);
            }
            let rms = if n_samples > 0 {
                (sum_sq / (n_samples as f64)).sqrt()
            } else {
                0.0
            };
            // Normalize RMS & peak into a responsive 0..100 meter
            let level = (((rms / 2200.0) * 100.0).max((max_abs as f64 / 12000.0) * 100.0) as u32).min(100);

            if level >= 8 {
                voiced_chunks += 1;
                if voiced_chunks >= 2 {
                    speech_started = true;
                }
                silent_chunks_after_speech = 0;
                ctx.sink.emit(Event::Thinking(format!(
                    "VOICE_RX:Speech:{}:Receiving voice ({:.1}s)…",
                    level,
                    (chunk_idx as f32) * 0.1
                )));
            } else if speech_started {
                silent_chunks_after_speech += 1;
                ctx.sink.emit(Event::Thinking(format!(
                    "VOICE_RX:Speech:{}:Listening…",
                    level.max(12)
                )));
                // Auto-stop after ~1.3s of silence once speech has been captured
                if silent_chunks_after_speech >= 13 {
                    break;
                }
            } else {
                ctx.sink.emit(Event::Thinking("VOICE_RX:Silence:0:".into()));
            }
        }

        unsafe {
            let _ = waveInStop(hwi);
            let _ = waveInReset(hwi);
            let _ = waveInClose(hwi);
        }
        MIC_RECORDING.store(false, Ordering::SeqCst);

        if !speech_started || all_pcm.len() < 3200 {
            return Ok(false);
        }

        // Write 44-byte WAV header + 16kHz 16-bit mono PCM payload
        let data_len = all_pcm.len() as u32;
        let riff_len = 36 + data_len;
        let mut f = std::fs::File::create(wav_path).map_err(|e| e.to_string())?;
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&riff_len.to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes()); // PCM
        header.extend_from_slice(&1u16.to_le_bytes()); // 1 channel
        header.extend_from_slice(&sample_rate.to_le_bytes());
        header.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data_len.to_le_bytes());
        f.write_all(&header).map_err(|e| e.to_string())?;
        f.write_all(&all_pcm).map_err(|e| e.to_string())?;
        Ok(true)
    }
}

#[allow(dead_code)]
pub fn is_speaking() -> bool {
    ACTIVE_TTS_PID.load(Ordering::SeqCst) != 0
}

/// Speak text aloud with barge-in support. Prefers the natural Edge neural
/// voice and falls back to the local SAPI synthesizer when the service is
/// unreachable.
pub fn speak_text(text: &str, voice: &VoiceConfig) -> Result<(), String> {
    let spoken = clean_for_speech(text);
    if spoken.trim().is_empty() {
        return Ok(());
    }
    // Interrupt any previous speech before starting new speech
    stop_speaking();
    STOP_REQUESTED.store(false, Ordering::SeqCst);

    if edge_tts_enabled(voice) {
        if let Ok(wav) = synthesize_edge_wav(&spoken, voice) {
            let path = std::env::temp_dir().join(format!(
                "alfred-tts-{}-{}.wav",
                std::process::id(),
                chrono::Utc::now().timestamp_millis()
            ));
            if std::fs::write(&path, &wav).is_ok() {
                let script = format!(
                    "$ProgressPreference='SilentlyContinue'\n\
                     $p = New-Object System.Media.SoundPlayer('{}')\n\
                     $p.PlaySync()\n$p.Dispose()",
                    ps_quote(&path.display().to_string())
                );
                let played = run_tracked_powershell(&script, 180);
                let _ = std::fs::remove_file(&path);
                if played.is_ok() {
                    return Ok(());
                }
            }
        }
    }

    let rate = voice.voice_rate.clamp(-10, 10);
    let mut script = format!(
        "$ProgressPreference='SilentlyContinue'\n\
         Add-Type -AssemblyName System.Speech\n\
         $s=New-Object System.Speech.Synthesis.SpeechSynthesizer\n\
         $s.Rate={rate}\n$s.Volume=100\n"
    );
    let name = voice.voice_name.trim().to_string();
    if !name.is_empty() && !crate::tts_edge::is_known_voice(&name) {
        script.push_str(&format!(
            "try {{ $s.SelectVoice('{}') }} catch {{ }}\n",
            ps_quote(&name)
        ));
    }
    script.push_str(&format!(
        "$s.Speak('{}')\n$s.Dispose()",
        ps_quote(&spoken)
    ));
    run_tracked_powershell(&script, 180)
}

/// Run a PowerShell command while tracking its PID so barge-in can kill it.
fn run_tracked_powershell(script: &str, timeout_secs: u64) -> Result<(), String> {
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("TTS spawn failed: {}", e))?;

    ACTIVE_TTS_PID.store(child.id(), Ordering::SeqCst);
    use wait_timeout::ChildExt;
    let res = child.wait_timeout(std::time::Duration::from_secs(timeout_secs));
    ACTIVE_TTS_PID.store(0, Ordering::SeqCst);

    match res {
        Ok(Some(status)) if status.success() => Ok(()),
        Ok(Some(status)) => Err(format!("TTS exited with {status}")),
        Ok(None) => {
            let _ = child.kill();
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
}

fn edge_tts_enabled(voice: &VoiceConfig) -> bool {
    match voice.tts.trim().to_ascii_lowercase().as_str() {
        // Piper is not wired yet; keep the local path available.
        "piper" => false,
        // Older configs defaulted to SAPI with no voice selected. Treat that
        // as "best available" so the neural voice wins, but honor a deliberate
        // local voice choice.
        "sapi" => {
            let name = voice.voice_name.trim();
            name.is_empty() || name.starts_with("en-") || crate::tts_edge::is_known_voice(name)
        }
        _ => true,
    }
}

fn edge_voice_id(voice: &VoiceConfig) -> &str {
    let name = voice.voice_name.trim();
    if name.starts_with("en-") {
        name
    } else {
        crate::tts_edge::DEFAULT_VOICE
    }
}

/// Synthesize a WAV with Edge neural TTS from synchronous code.
fn synthesize_edge_wav(text: &str, voice: &VoiceConfig) -> Result<Vec<u8>, String> {
    let text = text.to_string();
    let voice_id = edge_voice_id(voice).to_string();
    let rate = (voice.voice_rate.clamp(-10, 10)) * 6;
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(crate::tts_edge::synthesize_wav(&text, &voice_id, rate))
    })
    .join()
    .map_err(|_| "Edge TTS worker panicked".to_string())?
}

/// Synthesize speech into a `.wav` file (for Telegram voice-note replies).
#[allow(dead_code)]
pub fn synthesize_to_wav(text: &str, wav_path: &Path, voice: &VoiceConfig) -> Result<(), String> {
    let spoken = clean_for_speech(text);
    if spoken.trim().is_empty() {
        return Err("Empty speech text".into());
    }
    if edge_tts_enabled(voice) {
        if let Ok(wav) = synthesize_edge_wav(&spoken, voice) {
            if std::fs::write(wav_path, &wav).is_ok() {
                return Ok(());
            }
        }
    }
    let rate = voice.voice_rate.clamp(-10, 10);
    let mut script = format!(
        "Add-Type -AssemblyName System.Speech\n\
         $s=New-Object System.Speech.Synthesis.SpeechSynthesizer\n\
         $s.Rate={rate}\n$s.Volume=100\n"
    );
    if !voice.voice_name.trim().is_empty() && !crate::tts_edge::is_known_voice(voice.voice_name.trim()) {
        script.push_str(&format!(
            "try {{ $s.SelectVoice('{}') }} catch {{ }}\n",
            ps_quote(voice.voice_name.trim())
        ));
    }
    script.push_str(&format!(
        "$s.SetOutputToWaveFile('{}')\n$s.Speak('{}')\n$s.Dispose()",
        ps_quote(&wav_path.display().to_string()),
        ps_quote(&spoken)
    ));
    run_ps(&script, 60)?;
    Ok(())
}

/// Transcribe an audio file (`.ogg`, `.oga`, `.mp3`, `.wav`) using `ffmpeg` +
/// offline `whisper-cli` (if installed) or Windows SAPI `SetInputToWaveFile`.
#[allow(dead_code)]
pub fn transcribe_audio_file(audio_path: &Path) -> Result<String, String> {
    let tmp_wav = std::env::temp_dir().join(format!(
        "alfred-stt-{}.wav",
        chrono::Utc::now().timestamp_millis()
    ));

    // Convert to 16kHz mono PCM WAV via ffmpeg if not already WAV
    let use_wav = if which::which("ffmpeg").is_ok() {
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-i",
                &audio_path.display().to_string(),
                "-ar",
                "16000",
                "-ac",
                "1",
                &tmp_wav.display().to_string(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.map(|s| s.success()).unwrap_or(false) && tmp_wav.exists() {
            tmp_wav.clone()
        } else {
            audio_path.to_path_buf()
        }
    } else {
        audio_path.to_path_buf()
    };

    // 0. Prefer Handy GPU transcription (Whisper Medium / Parakeet on Vulkan GPU) if installed
    if let Some(text) = transcribe_with_handy(&use_wav) {
        let _ = std::fs::remove_file(&tmp_wav);
        if !text.is_empty() {
            return Ok(text);
        }
    }

    // 1. Prefer whisper-cli if installed on PATH
    if which::which("whisper-cli").is_ok() {
        if let Ok(out) = Command::new("whisper-cli")
            .args(["-nt", "-f", &use_wav.display().to_string()])
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let _ = std::fs::remove_file(&tmp_wav);
                if !text.is_empty() {
                    return Ok(text);
                }
            }
        }
    }

    // 2. Fallback to offline Windows SAPI SetInputToWaveFile
    let script = format!(
        "Add-Type -AssemblyName System.Speech\n\
         $rec=New-Object System.Speech.Recognition.SpeechRecognitionEngine\n\
         $rec.SetInputToWaveFile('{}')\n\
         $rec.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))\n\
         $sb=New-Object System.Text.StringBuilder\n\
         while ($true) {{\n\
           $r=$rec.Recognize()\n\
           if (-not $r) {{ break }}\n\
           [void]$sb.Append($r.Text + ' ')\n\
         }}\n\
         Write-Output $sb.ToString().Trim()\n\
         $rec.Dispose()",
        ps_quote(&use_wav.display().to_string())
    );
    let res = run_ps(&script, 45);
    let _ = std::fs::remove_file(&tmp_wav);
    res.map(|s| s.trim().to_string())
}

pub fn speak(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    if !ctx.cfg.voice.speak_replies {
        return Ok(json!({
            "spoken": false,
            "note": "Skipped audio: Voice Mode is off. Reply in text only unless the user enables /voice."
        }));
    }
    let text = args["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        return Err("text is required".into());
    }
    let mut vc = ctx.cfg.voice.clone();
    if let Some(r) = args["rate"].as_i64() {
        vc.voice_rate = r.clamp(-10, 10) as i32;
    }
    speak_text(&text, &vc)?;
    Ok(json!({"spoken": true, "chars": text.len()}))
}

/// List installed SAPI voices so the user/model can pick one.
pub fn installed_voices() -> Result<Vec<String>, String> {
    let script = "Add-Type -AssemblyName System.Speech\n\
                  $s=New-Object System.Speech.Synthesis.SpeechSynthesizer\n\
                  $s.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name }\n\
                  $s.Dispose()";
    let out = run_ps(script, 30)?;
    Ok(out
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Listen to the default microphone and return recognized speech.
/// Uses native Windows `winmm.dll` 16kHz capture with real-time audio level feedback
/// followed by Handy (`handy.exe --transcribe-file <wav> --json`) GPU transcription.
pub fn listen(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    stop_speaking();
    let secs = args["max_seconds"].as_u64().unwrap_or(10).clamp(3, 25);

    #[cfg(windows)]
    if find_handy_exe().is_some() {
        let tmp_wav = std::env::temp_dir().join(format!(
            "alfred-handy-mic-{}.wav",
            chrono::Utc::now().timestamp_millis()
        ));
        ctx.sink.emit(Event::Thinking("VOICE_RX:Silence:0:".into()));
        let has_speech = winmm_mic::record_16k_mono_wav(ctx, &tmp_wav, secs)?;
        if !has_speech {
            let _ = std::fs::remove_file(&tmp_wav);
            return Ok(json!({"heard": "", "note": "No voice detected on microphone."}));
        }
        ctx.sink.emit(Event::Thinking(
            "VOICE_RX:Speech:95:Transcribing with Handy GPU model…".into(),
        ));
        let transcribed = transcribe_with_handy(&tmp_wav).unwrap_or_default();
        let _ = std::fs::remove_file(&tmp_wav);
        let cleaned = transcribed.trim().to_string();
        if cleaned.is_empty() {
            return Ok(json!({"heard": "", "note": "Handy returned empty transcription."}));
        }
        return Ok(json!({"heard": cleaned, "engine": "handy"}));
    }

    // Fallback to Windows SAPI if Handy is not installed
    let max_loops = secs * 9;
    let script = format!(
        "$ProgressPreference='SilentlyContinue'\n\
         Add-Type -AssemblyName System.Speech\n\
         $rec = New-Object System.Speech.Recognition.SpeechRecognitionEngine\n\
         $rec.SetInputToDefaultAudioDevice()\n\
         $rec.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))\n\
         $rec.InitialSilenceTimeout = [TimeSpan]::FromSeconds({s})\n\
         $rec.BabbleTimeout = [TimeSpan]::FromSeconds({s})\n\
         $rec.EndSilenceTimeout = [TimeSpan]::FromSeconds(1.2)\n\
         $null = Register-ObjectEvent -InputObject $rec -EventName SpeechHypothesized -SourceIdentifier 'AlfredHyp'\n\
         $null = Register-ObjectEvent -InputObject $rec -EventName RecognizeCompleted -SourceIdentifier 'AlfredDone'\n\
         $rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Single)\n\
         $final = ''\n\
         $part = ''\n\
         for ($i = 0; $i -lt {loops}; $i++) {{\n\
           $evHyp = Get-Event -SourceIdentifier 'AlfredHyp' -ErrorAction SilentlyContinue | Select-Object -Last 1\n\
           if ($evHyp -and $evHyp.SourceEventArgs.Result) {{ $part = $evHyp.SourceEventArgs.Result.Text }}\n\
           Write-Output ('STATE:' + $rec.AudioState + ':' + $rec.AudioLevel + ':' + $part)\n\
           $evDone = Get-Event -SourceIdentifier 'AlfredDone' -ErrorAction SilentlyContinue | Select-Object -Last 1\n\
           if ($evDone) {{\n\
             if ($evDone.SourceEventArgs.Result) {{ $final = $evDone.SourceEventArgs.Result.Text }}\n\
             break\n\
           }}\n\
           Start-Sleep -Milliseconds 120\n\
         }}\n\
         if (-not $final) {{ $final = $part }}\n\
         Write-Output ('FINAL:' + $final)\n\
         try {{ $rec.RecognizeAsyncCancel() }} catch {{}}\n\
         $rec.Dispose()",
        s = secs,
        loops = max_loops
    );

    ctx.sink.emit(Event::Thinking("VOICE_RX:Silence:0:".into()));

    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start microphone listener: {}", e))?;

    ACTIVE_STT_PID.store(child.id(), Ordering::SeqCst);

    let mut final_heard = String::new();
    let mut last_partial = String::new();
    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("STATE:") {
                let mut parts = rest.splitn(3, ':');
                let state = parts.next().unwrap_or("Silence");
                let level = parts.next().unwrap_or("0");
                let partial = parts.next().unwrap_or("");
                if !partial.is_empty() {
                    last_partial = partial.to_string();
                }
                ctx.sink.emit(Event::Thinking(format!("VOICE_RX:{}:{}:{}", state, level, last_partial)));
            } else if let Some(fin) = trimmed.strip_prefix("FINAL:") {
                final_heard = fin.trim().to_string();
            }
        }
    }

    let _ = child.wait();
    ACTIVE_STT_PID.store(0, Ordering::SeqCst);

    if final_heard.is_empty() && !last_partial.is_empty() {
        final_heard = last_partial;
    }

    if final_heard.is_empty() {
        Ok(json!({"heard": "", "note": "Nothing recognized — silence, noise, or no microphone input."}))
    } else {
        Ok(json!({"heard": final_heard}))
    }
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "speak",
                "description": "Speak text aloud through the speakers using text-to-speech. Supports instant barge-in interruption.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": {"type": "string"},
                        "rate": {"type": "integer", "description": "Speech rate -10..10 (optional)."}
                    },
                    "required": ["text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "listen",
                "description": "Listen to the microphone and return recognized speech as text (automatically stops active speech playback for barge-in).",
                "parameters": {
                    "type": "object",
                    "properties": {"max_seconds": {"type": "integer", "description": "How long to wait for speech, 2-15 (default 6)."}}
                }
            }
        }),
    ]
}

pub fn brief_speak(args: &serde_json::Value) -> String {
    truncate(args["text"].as_str().unwrap_or(""), 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::{Arc, Mutex};

    struct DummySink;
    impl Sink for DummySink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            true
        }
    }

    fn test_ctx(speak_replies: bool) -> Ctx {
        let mut cfg = Config::default();
        cfg.voice.speak_replies = speak_replies;
        Ctx {
            cfg,
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(DummySink),
        }
    }

    #[test]
    fn test_clean_for_speech() {
        let md = "# Title\nThis is **bold** and `code`.\n```rust\nlet x = 42;\n```\nAnother line.";
        let cleaned = clean_for_speech(md);
        assert!(!cleaned.contains('#'));
        assert!(!cleaned.contains("**"));
        assert!(!cleaned.contains('`'));
        assert!(!cleaned.contains("let x = 42;")); // code block stripped
        assert!(cleaned.contains("This is bold and code."));
        assert!(cleaned.contains("Another line."));
    }

    #[test]
    fn test_ps_quote() {
        let raw = "It's a\r\ntest\nstring.";
        let quoted = ps_quote(raw);
        assert!(!quoted.contains('\r'));
        assert!(!quoted.contains('\n'));
        assert!(quoted.contains("It''s a  test string."));
    }

    #[test]
    fn test_voice_schemas_and_brief() {
        let s = schemas();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0]["function"]["name"], "speak");
        assert_eq!(s[1]["function"]["name"], "listen");

        let b = brief_speak(&json!({"text": "Hello user, how may I assist you today?"}));
        assert!(b.contains("Hello user"));
    }

    #[test]
    fn test_speak_validation_and_disabled_mode() {
        // Disabled voice mode skips TTS execution cleanly
        let ctx_off = test_ctx(false);
        let res = speak(&ctx_off, &json!({"text": "Hello"})).expect("speak when off");
        assert_eq!(res["spoken"], false);
        assert!(res["note"].as_str().unwrap().contains("Voice Mode is off"));

        // When enabled, empty text returns Err
        let ctx_on = test_ctx(true);
        let res_err = speak(&ctx_on, &json!({"text": ""}));
        assert!(res_err.is_err());
        assert!(res_err.unwrap_err().contains("text is required"));
    }
}

