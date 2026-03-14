use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::signal::unix::{signal, SignalKind};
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

    #[arg(long)]
    cleanup_ssh_host: Option<String>,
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

#[derive(Debug, Default)]
struct AudioActivity {
    total_samples: usize,
    speech_started_at: Option<Instant>,
    last_speech_at: Option<Instant>,
    consecutive_active_chunks: usize,
    ambient_rms_sum: f32,
    ambient_rms_chunks: usize,
}

fn setup_logging() -> Result<()> {
    let state_dir = if let Ok(xdg_state) = env::var("XDG_STATE_HOME") {
        PathBuf::from(xdg_state).join("stt").join("logs")
    } else {
        let home = env::var("HOME").expect("HOME environment variable not set");
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("stt")
            .join("logs")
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
    let device = host
        .default_input_device()
        .context("No input device available")?;

    let config = device.default_input_config()?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels();

    info!(
        "Using audio device with {} Hz, {} channels",
        sample_rate, channels
    );

    let recorded_samples = Arc::new(Mutex::new(Vec::new()));
    let recorded_samples_clone = recorded_samples.clone();
    let activity = Arc::new(Mutex::new(AudioActivity::default()));
    let activity_clone = activity.clone();
    let capture_started_at = Instant::now();
    let capture_started_at_f32 = capture_started_at;
    let capture_started_at_i16 = capture_started_at;

    let err_fn = move |err| {
        warn!("An error occurred on stream: {}", err);
    };

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config.into(),
            move |data: &[f32], _: &_| {
                let mut samples = recorded_samples_clone.lock().unwrap();
                let mut peak = 0.0_f32;
                let mut sum_squares = 0.0_f32;
                for &sample in data {
                    samples.push(sample);
                    peak = peak.max(sample.abs());
                    sum_squares += sample * sample;
                }
                let rms = (sum_squares / data.len().max(1) as f32).sqrt();

                let mut activity = activity_clone.lock().unwrap();
                activity.total_samples += data.len();
                if activity.speech_started_at.is_none()
                    && capture_started_at_f32.elapsed() <= Duration::from_millis(750)
                {
                    activity.ambient_rms_sum += rms;
                    activity.ambient_rms_chunks += 1;
                }
                let noise_floor = if activity.ambient_rms_chunks > 0 {
                    activity.ambient_rms_sum / activity.ambient_rms_chunks as f32
                } else {
                    0.0
                };
                let active_chunk =
                    peak >= noise_floor.mul_add(6.0, 0.03).max(0.03)
                        || rms >= noise_floor.mul_add(3.0, 0.01).max(0.01);
                if active_chunk {
                    activity.consecutive_active_chunks += 1;
                } else {
                    activity.consecutive_active_chunks = 0;
                }
                if activity.consecutive_active_chunks >= 3 {
                    let now = Instant::now();
                    if activity.speech_started_at.is_none() {
                        activity.speech_started_at = Some(now);
                    }
                    activity.last_speech_at = Some(now);
                }
            },
            err_fn,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config.into(),
            move |data: &[i16], _: &_| {
                let mut samples = recorded_samples_clone.lock().unwrap();
                let mut peak = 0.0_f32;
                let mut sum_squares = 0.0_f32;
                for &sample in data {
                    let sample_f32 = sample as f32 / i16::MAX as f32;
                    samples.push(sample_f32);
                    peak = peak.max(sample_f32.abs());
                    sum_squares += sample_f32 * sample_f32;
                }
                let rms = (sum_squares / data.len().max(1) as f32).sqrt();

                let mut activity = activity_clone.lock().unwrap();
                activity.total_samples += data.len();
                if activity.speech_started_at.is_none()
                    && capture_started_at_i16.elapsed() <= Duration::from_millis(750)
                {
                    activity.ambient_rms_sum += rms;
                    activity.ambient_rms_chunks += 1;
                }
                let noise_floor = if activity.ambient_rms_chunks > 0 {
                    activity.ambient_rms_sum / activity.ambient_rms_chunks as f32
                } else {
                    0.0
                };
                let active_chunk =
                    peak >= noise_floor.mul_add(6.0, 0.03).max(0.03)
                        || rms >= noise_floor.mul_add(3.0, 0.01).max(0.01);
                if active_chunk {
                    activity.consecutive_active_chunks += 1;
                } else {
                    activity.consecutive_active_chunks = 0;
                }
                if activity.consecutive_active_chunks >= 3 {
                    let now = Instant::now();
                    if activity.speech_started_at.is_none() {
                        activity.speech_started_at = Some(now);
                    }
                    activity.last_speech_at = Some(now);
                }
            },
            err_fn,
            None,
        )?,
        _ => {
            return Err(anyhow::anyhow!(
                "Unsupported sample format. Please ensure your microphone supports f32 or i16."
            ))
        }
    };

    stream.play()?;

    println!(
        "Listening... hold Ctrl+S and speak. Release to stop, or pause briefly for auto-stop."
    );
    info!("Listening... using release detection with silence fallback.");

    let start_time = capture_started_at;
    let mut sigint = signal(SignalKind::interrupt()).context("failed to listen for SIGINT")?;
    let mut sigterm = signal(SignalKind::terminate()).context("failed to listen for SIGTERM")?;
    let device_state = DeviceState::new();
    let minimum_duration = Duration::from_millis(250);
    let key_detection_grace = Duration::from_millis(600);
    let silence_stop_after = Duration::from_millis(900);
    let no_speech_timeout = Duration::from_secs(10);
    let mut hotkey_seen = false;
    let mut logged_silence_fallback = false;
    let mut logged_waiting_for_speech = false;

    loop {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            _ = sigint.recv() => {
                info!("Received SIGINT. Stopping recording.");
                break;
            }
            _ = sigterm.recv() => {
                info!("Received SIGTERM. Stopping recording.");
                break;
            }
        }

        if start_time.elapsed() > Duration::from_secs(30) {
            info!("Max recording duration reached (30s). Stopping recording.");
            break;
        }

        let keys = device_state.get_keys();
        let hotkey_down = keys.contains(&Keycode::S);
        if hotkey_down {
            hotkey_seen = true;
        }

        if hotkey_seen && start_time.elapsed() >= minimum_duration && !hotkey_down {
            info!(
                "Hotkey release detected after {}ms. Stopping recording.",
                start_time.elapsed().as_millis()
            );
            break;
        }

        let should_stop_for_silence = {
            let activity = activity.lock().unwrap();

            if let Some(last_speech_at) = activity.last_speech_at {
                last_speech_at.elapsed() >= silence_stop_after
                    && start_time.elapsed() >= minimum_duration
            } else {
                false
            }
        };

        if should_stop_for_silence {
            info!(
                "Detected {:.0}ms of trailing silence after speech. Stopping recording.",
                silence_stop_after.as_millis()
            );
            break;
        }

        let speech_started = activity.lock().unwrap().speech_started_at.is_some();
        if !hotkey_seen
            && !logged_silence_fallback
            && start_time.elapsed() >= key_detection_grace
            && speech_started
        {
            info!(
                "Hotkey state is not observable in this session. Falling back to silence-based stop."
            );
            logged_silence_fallback = true;
        }

        if !speech_started && start_time.elapsed() >= no_speech_timeout {
            info!(
                "No speech detected after {}s. Stopping recording.",
                no_speech_timeout.as_secs()
            );
            break;
        }

        if !hotkey_seen
            && !logged_waiting_for_speech
            && start_time.elapsed() >= key_detection_grace
            && !speech_started
        {
            let activity = activity.lock().unwrap();
            if activity.total_samples > 0 && start_time.elapsed() >= Duration::from_secs(2) {
                info!("Hotkey state is not observable. Waiting for speech and silence instead.");
                logged_waiting_for_speech = true;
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
    let mut stream = UnixStream::connect(socket_path)
        .await
        .context("Failed to connect to stt-server")?;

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

fn apply_cleanup(text: &str, backend: &str, profile: &str, ssh_host: Option<&str>) -> Result<String> {
    let mut cmd = if let Some(host) = ssh_host {
        let mut c = Command::new("ssh");
        c.arg(host)
            .arg(format!("cleanup-layer --backend {} --profile {}", backend, profile));
        c
    } else {
        let mut c = Command::new("cleanup-layer");
        c.arg("--backend")
            .arg(backend)
            .arg("--profile")
            .arg(profile);
        c
    };

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("Failed to run cleanup-layer (local or remote)")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }

    let output = child.wait_with_output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let error_msg = String::from_utf8_lossy(&output.stderr);
        Err(anyhow::anyhow!("cleanup-layer failed: {}", error_msg))
    }
}

fn inject_text(text: &str, mode: InjectionMode) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    match mode {
        InjectionMode::Vim => {
            let socket =
                env::var("NVIM_LISTEN_ADDRESS").unwrap_or_else(|_| "/tmp/nvim.sock".to_string());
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
        }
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
        }
        InjectionMode::X11 => {
            Command::new("xdotool").arg("type").arg(text).status().ok();
        }
    }
    Ok(())
}

fn acquire_lock(lock_path: &PathBuf) -> Result<Option<std::fs::File>> {
    match OpenOptions::new().write(true).create_new(true).open(lock_path) {
        Ok(mut file) => {
            writeln!(file, "{}", std::process::id())?;
            Ok(Some(file))
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let stale = fs::read_to_string(lock_path)
                .ok()
                .and_then(|contents| contents.trim().parse::<u32>().ok())
                .map(|pid| !PathBuf::from(format!("/proc/{pid}")).exists())
                .unwrap_or(true);

            if stale {
                let _ = fs::remove_file(lock_path);
                let mut file = OpenOptions::new().write(true).create_new(true).open(lock_path)?;
                writeln!(file, "{}", std::process::id())?;
                Ok(Some(file))
            } else {
                Ok(None)
            }
        }
        Err(err) => Err(err.into()),
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Concurrency Lock: Prevent multiple instances if user holds down the hotkey
    let lock_path = env::temp_dir().join("dictation_client.lock");
    let lock_file = acquire_lock(&lock_path)?;
    if lock_file.is_none() {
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
    let cleaned_text = apply_cleanup(
        &asr_text,
        &args.cleanup_backend,
        &args.cleanup_profile,
        args.cleanup_ssh_host.as_deref(),
    )
    .unwrap_or(asr_text);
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
