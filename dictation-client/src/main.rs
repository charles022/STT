use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tracing::{info, warn};

#[derive(Parser, Debug)]
#[command(author, version, about = "Advanced Dictation Client")]
struct Args {
    #[arg(short, long, value_enum, default_value_t = InjectionMode::Auto)]
    injection: InjectionMode,

    #[arg(long, default_value = "/tmp/stt-server.sock")]
    stt_socket: String,

    // Switched default to whisper, because voxtype-rpm lacks parakeet support out of the box
    #[arg(long, default_value = "whisper")]
    engine: String,

    #[arg(long, default_value = "default")]
    cleanup_profile: String,
    
    #[arg(long, default_value = "rule-based")]
    cleanup_backend: String,
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Debug)]
enum InjectionMode {
    Auto,
    Vim,
    Wayland,
    X11,
}

#[derive(Serialize, Debug)]
struct TranscribeRequest {
    engine: String,
    audio_size: usize,
}

#[derive(Deserialize, Debug)]
struct TranscribeResponse {
    text: String,
}

fn setup_logging() -> Result<()> {
    let state_dir = if let Ok(xdg_state) = env::var("XDG_STATE_HOME") {
        PathBuf::from(xdg_state).join("stt").join("logs")
    } else {
        let home = env::var("HOME").expect("HOME environment variable not set");
        PathBuf::from(home).join(".local").join("state").join("stt").join("logs")
    };
    fs::create_dir_all(&state_dir)?;
    let file_appender = tracing_appender::rolling::daily(state_dir, "dictation-client.log");
    tracing_subscriber::fmt()
        .with_writer(file_appender)
        .with_ansi(false)
        .init();
    Ok(())
}

use device_query::{DeviceQuery, DeviceState, Keycode};

async fn capture_audio_vad() -> Result<Vec<u8>> {
    info!("Starting audio capture...");

    let host = cpal::default_host();
    let device = host.default_input_device().context("No input device available")?;
    
    let config = device.default_input_config()?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels();

    info!("Using audio device with {} Hz, {} channels", sample_rate, channels);

    let recorded_samples = Arc::new(Mutex::new(Vec::new()));
    let recorded_samples_clone = recorded_samples.clone();

    let err_fn = move |err| {
        warn!("An error occurred on stream: {}", err);
    };

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config.into(),
            move |data: &[f32], _: &_| {
                let mut samples = recorded_samples_clone.lock().unwrap();
                for &sample in data {
                    samples.push(sample);
                }
            },
            err_fn,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config.into(),
            move |data: &[i16], _: &_| {
                let mut samples = recorded_samples_clone.lock().unwrap();
                for &sample in data {
                    let sample_f32 = sample as f32 / i16::MAX as f32;
                    samples.push(sample_f32);
                }
            },
            err_fn,
            None,
        )?,
        _ => return Err(anyhow::anyhow!("Unsupported sample format. Please ensure your microphone supports f32 or i16.")),
    };

    stream.play()?;

    println!("🎙️ Recording... Speak naturally. Stops automatically when you pause.");
    info!("Recording with Voice Activity Detection (VAD).");

    let start_time = Instant::now();
    let vad_threshold = 0.01; // Amplitude threshold for detecting speech
    let silence_duration = Duration::from_millis(800); // 0.8 second of silence stops recording
    let mut last_speech_time = Instant::now();
    let mut initial_silence_skipped = false;

    // Record until 0.8 seconds of silence detected, or max 30 seconds
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Safety timeout
        if start_time.elapsed() > Duration::from_secs(30) {
            info!("Max recording duration reached (30s). Stopping.");
            break;
        }

        // Check if we have audio samples
        let samples = recorded_samples.lock().unwrap();
        if samples.is_empty() {
            continue;
        }

        // Analyze recent audio for speech activity (last 2000 samples ≈ 100ms at 16kHz)
        let recent_start = if samples.len() > 2000 { samples.len() - 2000 } else { 0 };
        let recent_samples = &samples[recent_start..];

        // Calculate RMS (root mean square) energy - simple VAD without external dependencies
        let energy: f32 = recent_samples.iter().map(|&s| s * s).sum::<f32>() / recent_samples.len() as f32;
        let rms = energy.sqrt();

        if rms > vad_threshold {
            // Speech detected
            last_speech_time = Instant::now();
            if !initial_silence_skipped {
                initial_silence_skipped = true;
                info!("Speech detected at {}ms", start_time.elapsed().as_millis());
            }
        }

        // Drop lock to avoid holding it while checking silence duration
        drop(samples);

        // If we've detected speech followed by silence, stop recording
        if initial_silence_skipped && last_speech_time.elapsed() > silence_duration {
            info!("Silence detected for 800ms. Stopping recording at {}ms", start_time.elapsed().as_millis());
            break;
        }

        // Optional: Allow escape key to manually stop recording (doesn't require input group)
        // This is a fallback if VAD doesn't work well
        if start_time.elapsed() > Duration::from_millis(200) {
            let keys = DeviceState::new().get_keys();
            if keys.contains(&Keycode::Escape) {
                info!("Escape key pressed. Stopping recording.");
                break;
            }
        }
    }
    
    drop(stream);

    let samples = recorded_samples.lock().unwrap().clone();
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    
    // Convert to WAV in memory
    let mut cursor = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate: sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    
    let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
    for sample in samples {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    
    let wav_bytes = cursor.into_inner();
    info!("Captured {} bytes of audio.", wav_bytes.len());
    
    Ok(wav_bytes)
}

async fn run_asr_streaming(socket_path: &str, engine: &str, audio: &[u8]) -> Result<String> {
    let mut stream = UnixStream::connect(socket_path).await.context("Failed to connect to stt-server")?;
    
    let req = TranscribeRequest {
        engine: engine.to_string(),
        audio_size: audio.len(),
    };
    
    let json_bytes = serde_json::to_vec(&req)?;
    let len_bytes = (json_bytes.len() as u32).to_le_bytes();
    
    stream.write_all(&len_bytes).await?;
    stream.write_all(&json_bytes).await?;
    stream.write_all(audio).await?;
    
    let mut res_len_bytes = [0u8; 4];
    stream.read_exact(&mut res_len_bytes).await?;
    let res_len = u32::from_le_bytes(res_len_bytes) as usize;
    
    let mut res_json_bytes = vec![0u8; res_len];
    stream.read_exact(&mut res_json_bytes).await?;
    
    let res: TranscribeResponse = serde_json::from_slice(&res_json_bytes)?;
    Ok(res.text)
}

fn apply_cleanup(text: &str, backend: &str, profile: &str) -> Result<String> {
    let mut child = Command::new("cleanup-layer")
        .arg("--backend")
        .arg(backend)
        .arg("--profile")
        .arg(profile)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Failed to run cleanup-layer")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }

    let output = child.wait_with_output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(anyhow::anyhow!("cleanup-layer failed"))
    }
}

fn inject_text(text: &str, mode: InjectionMode) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    match mode {
        InjectionMode::Vim => {
            let socket = env::var("NVIM_LISTEN_ADDRESS").unwrap_or_else(|_| "/tmp/nvim.sock".to_string());
            let send_cmd = format!("a{}", text);
            let status = Command::new("nvim")
                .arg("--server")
                .arg(socket)
                .arg("--remote-send")
                .arg(send_cmd)
                .status()?;
            
            if !status.success() {
                warn!("Vim RPC injection failed. Ensure nvim is listening.");
            }
        },
        InjectionMode::Wayland | InjectionMode::Auto => {
            // First try eitype (works on GNOME Wayland)
            let res = Command::new("eitype").arg(text).status();
            if res.is_err() || !res.unwrap().success() {
                // Fallback to wtype (works on Sway/Hyprland)
                let res2 = Command::new("wtype").arg(text).status();
                if res2.is_err() || !res2.unwrap().success() {
                    // Ultimate fallback: copy to clipboard
                    warn!("Virtual keyboard injection failed. Falling back to clipboard.");
                    Command::new("wl-copy").arg(text).status().ok();
                }
            }
        },
        InjectionMode::X11 => {
            Command::new("xdotool").arg("type").arg(text).status().ok();
        },
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    // Concurrency Lock: Prevent multiple instances if user holds down the hotkey
    let lock_path = env::temp_dir().join("dictation_client.lock");
    let lock_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path);

    if lock_file.is_err() {
        // Another instance is already running
        return Ok(());
    }

    // Ensure we clean up the lockfile when we exit
    struct LockGuard(PathBuf);
    impl Drop for LockGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _guard = LockGuard(lock_path.clone());

    let _ = setup_logging();
    let args = Args::parse();
    
    let total_start = Instant::now();
    
    let audio = capture_audio_vad().await?;
    if audio.is_empty() || audio.len() < 100 {
        return Ok(());
    }
    
    let asr_start = Instant::now();
    let asr_text = run_asr_streaming(&args.stt_socket, &args.engine, &audio).await?;
    let asr_latency = asr_start.elapsed().as_millis();
    
    let cleanup_start = Instant::now();
    let cleaned_text = apply_cleanup(&asr_text, &args.cleanup_backend, &args.cleanup_profile).unwrap_or(asr_text);
    let cleanup_latency = cleanup_start.elapsed().as_millis();
    
    let inject_start = Instant::now();
    inject_text(&cleaned_text, args.injection)?;
    let inject_latency = inject_start.elapsed().as_millis();
    
    let total_latency = total_start.elapsed().as_millis();
    
    info!(
        asr = asr_latency,
        cleanup = cleanup_latency,
        injection = inject_latency,
        total = total_latency,
        "Dictation pipeline finished"
    );
    
    println!("Injected: {}", cleaned_text);

    Ok(())
}
