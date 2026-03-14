use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use device_query::{DeviceQuery, DeviceState, Keycode};
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpStream as StdTcpStream;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixStream};
use tokio::signal::unix::{signal, SignalKind};
use tracing::{info, warn};
use tracing_subscriber::fmt::writer::BoxMakeWriter;
use wait_timeout::ChildExt;

#[derive(Parser, Debug)]
#[command(author, version, about = "Advanced Dictation Client")]
struct Args {
    #[arg(short, long, value_enum, default_value_t = InjectionMode::Auto)]
    injection: InjectionMode,

    #[arg(long, default_value = "/tmp/stt-server.sock")]
    stt_socket: String,

    #[arg(long)]
    stt_tcp_addr: Option<String>,

    // Switched default to whisper, because voxtype-rpm lacks parakeet support out of the box
    #[arg(long, default_value = "whisper")]
    engine: String,

    #[arg(long, default_value = "default")]
    cleanup_profile: String,

    #[arg(long, default_value = "rule-based")]
    cleanup_backend: String,

    #[arg(long)]
    cleanup_socket: Option<String>,

    #[arg(long)]
    cleanup_tcp_addr: Option<String>,

    #[arg(long)]
    cleanup_ssh_host: Option<String>,

    #[arg(long, default_value_t = 1500)]
    cleanup_timeout_ms: u64,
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
    server_processing_ms: u128,
    audio_bytes: usize,
    transcript_bytes: usize,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "kebab-case")]
enum CleanupMode {
    RuleBased,
    Llm,
    FallbackRuleBased,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "kebab-case")]
enum CleanupBackend {
    RuleBased,
    Ollama,
    LlamaCpp,
}

#[derive(Serialize, Deserialize, Debug)]
struct CleanupMetrics {
    output_text: String,
    requested_backend: CleanupBackend,
    applied_mode: CleanupMode,
    profile: String,
    input_bytes: usize,
    output_bytes: usize,
    processing_ms: u128,
    llm_spawn_ms: Option<u128>,
    llm_wait_ms: Option<u128>,
}

#[derive(Serialize, Debug)]
struct CleanupRequest {
    backend: CleanupBackend,
    profile: String,
    model: String,
    timeout_ms: u64,
    text: String,
}

#[derive(Debug)]
struct CaptureResult {
    audio_bytes: Vec<u8>,
    capture_ms: u128,
}

#[derive(Serialize, Debug)]
struct AsrMetrics {
    text: String,
    connect_ms: u128,
    send_ms: u128,
    receive_ms: u128,
    total_ms: u128,
    server_processing_ms: u128,
    audio_bytes: usize,
    transcript_bytes: usize,
    transport: String,
    target: String,
}

#[derive(Serialize, Debug)]
struct CleanupRunMetrics {
    metrics: CleanupMetrics,
    transport_setup_ms: u128,
    send_ms: u128,
    receive_ms: u128,
    total_ms: u128,
    transport: String,
    target: String,
}

#[derive(Serialize)]
struct DictationMetricsRecord {
    capture_ms: u128,
    capture_audio_bytes: usize,
    capture_path: Option<String>,
    asr: AsrMetrics,
    cleanup: CleanupRunMetrics,
    injection_ms: u128,
    total_ms: u128,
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

fn get_state_dir() -> PathBuf {
    if let Ok(xdg_state) = env::var("XDG_STATE_HOME") {
        PathBuf::from(xdg_state).join("stt")
    } else {
        let home = env::var("HOME").expect("HOME environment variable not set");
        PathBuf::from(home).join(".local").join("state").join("stt")
    }
}

fn setup_logging() -> Result<()> {
    let state_dir = get_state_dir().join("logs");
    let writer = match fs::create_dir_all(&state_dir).and_then(|_| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join("dictation-client.log"))
    }) {
        Ok(file) => BoxMakeWriter::new(file),
        Err(_) => BoxMakeWriter::new(std::io::stderr),
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .try_init();
    Ok(())
}

fn append_metrics_record(record: &DictationMetricsRecord) -> Result<()> {
    let metrics_dir = get_state_dir().join("metrics");
    fs::create_dir_all(&metrics_dir)?;
    let metrics_path = metrics_dir.join("dictation-client.jsonl");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(metrics_path)?;
    serde_json::to_writer(&mut file, record)?;
    writeln!(file)?;
    Ok(())
}

fn save_capture_audio(audio_bytes: &[u8]) -> Result<PathBuf> {
    let captures_dir = get_state_dir().join("captures");
    fs::create_dir_all(&captures_dir)?;
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = captures_dir.join(format!(
        "capture-{}-{}.wav",
        timestamp_ms,
        std::process::id()
    ));
    fs::write(&path, audio_bytes)?;
    Ok(path)
}

fn parse_cleanup_backend(value: &str) -> CleanupBackend {
    match value {
        "ollama" => CleanupBackend::Ollama,
        "llama-cpp" => CleanupBackend::LlamaCpp,
        _ => CleanupBackend::RuleBased,
    }
}

async fn capture_audio_vad() -> Result<CaptureResult> {
    info!("Starting audio capture...");
    let capture_started_at = Instant::now();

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
                let active_chunk = peak >= noise_floor.mul_add(6.0, 0.03).max(0.03)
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
                let active_chunk = peak >= noise_floor.mul_add(6.0, 0.03).max(0.03)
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
            ));
        }
    };

    stream.play()?;

    println!("Listening... hold Ctrl+S while speaking. Release to stop.");
    info!("Listening... using hold-to-talk recording.");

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
            info!("Hotkey state is not observable in this session. Falling back to silence-based stop.");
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
        return Ok(CaptureResult {
            audio_bytes: Vec::new(),
            capture_ms: capture_started_at.elapsed().as_millis(),
        });
    }

    let mut cursor = std::io::Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: channels as u16,
        sample_rate,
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

    Ok(CaptureResult {
        audio_bytes: wav_bytes,
        capture_ms: capture_started_at.elapsed().as_millis(),
    })
}

async fn transact_asr_stream<S>(mut stream: S, engine: &str, audio: &[u8]) -> Result<AsrMetrics>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let total_start = Instant::now();
    let req = TranscribeRequest {
        engine: engine.to_string(),
        audio_size: audio.len(),
    };
    let json_bytes = serde_json::to_vec(&req)?;
    let len_bytes = (json_bytes.len() as u32).to_le_bytes();

    let send_start = Instant::now();
    stream.write_all(&len_bytes).await?;
    stream.write_all(&json_bytes).await?;
    stream.write_all(audio).await?;
    let send_ms = send_start.elapsed().as_millis();

    let receive_start = Instant::now();
    let mut res_len_bytes = [0u8; 4];
    stream.read_exact(&mut res_len_bytes).await?;
    let res_len = u32::from_le_bytes(res_len_bytes) as usize;

    let mut res_json_bytes = vec![0u8; res_len];
    stream.read_exact(&mut res_json_bytes).await?;
    let receive_ms = receive_start.elapsed().as_millis();

    let res: TranscribeResponse = serde_json::from_slice(&res_json_bytes)?;
    Ok(AsrMetrics {
        text: res.text,
        connect_ms: 0,
        send_ms,
        receive_ms,
        total_ms: total_start.elapsed().as_millis(),
        server_processing_ms: res.server_processing_ms,
        audio_bytes: res.audio_bytes,
        transcript_bytes: res.transcript_bytes,
        transport: String::new(),
        target: String::new(),
    })
}

async fn run_asr(args: &Args, audio: &[u8]) -> Result<AsrMetrics> {
    if let Some(addr) = args.stt_tcp_addr.as_deref() {
        let connect_start = Instant::now();
        let stream = TcpStream::connect(addr)
            .await
            .context("Failed to connect to remote stt-server TCP socket")?;
        let connect_ms = connect_start.elapsed().as_millis();
        let mut metrics = transact_asr_stream(stream, &args.engine, audio).await?;
        metrics.connect_ms = connect_ms;
        metrics.transport = "tcp".to_string();
        metrics.target = addr.to_string();
        return Ok(metrics);
    }

    let connect_start = Instant::now();
    let stream = UnixStream::connect(&args.stt_socket)
        .await
        .context("Failed to connect to stt-server")?;
    let connect_ms = connect_start.elapsed().as_millis();
    let mut metrics = transact_asr_stream(stream, &args.engine, audio).await?;
    metrics.connect_ms = connect_ms;
    metrics.transport = "unix-socket".to_string();
    metrics.target = args.stt_socket.clone();
    Ok(metrics)
}

fn shell_escape(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn transact_cleanup_stream<RW>(
    mut stream: RW,
    request: &CleanupRequest,
    transport: &str,
    target: &str,
) -> Result<CleanupRunMetrics>
where
    RW: Read + Write,
{
    let total_start = Instant::now();
    let request_json = serde_json::to_vec(request)?;
    let request_len = (request_json.len() as u32).to_le_bytes();

    let send_start = Instant::now();
    stream.write_all(&request_len)?;
    stream.write_all(&request_json)?;
    stream.flush()?;
    let send_ms = send_start.elapsed().as_millis();

    let receive_start = Instant::now();
    let mut response_len_buf = [0u8; 4];
    stream.read_exact(&mut response_len_buf)?;
    let response_len = u32::from_le_bytes(response_len_buf) as usize;
    let mut response_buf = vec![0u8; response_len];
    stream.read_exact(&mut response_buf)?;
    let receive_ms = receive_start.elapsed().as_millis();

    let metrics: CleanupMetrics =
        serde_json::from_slice(&response_buf).context("Failed to parse cleanup service metrics")?;
    Ok(CleanupRunMetrics {
        metrics,
        transport_setup_ms: 0,
        send_ms,
        receive_ms,
        total_ms: total_start.elapsed().as_millis(),
        transport: transport.to_string(),
        target: target.to_string(),
    })
}

fn run_cleanup_via_process(
    request: &CleanupRequest,
    ssh_host: Option<&str>,
    timeout_ms: u64,
) -> Result<CleanupRunMetrics> {
    let total_start = Instant::now();
    let mut cmd = if let Some(host) = ssh_host {
        let mut c = Command::new("ssh");
        let remote_cmd = format!(
            "PATH=\"$HOME/.local/bin:$PATH\" cleanup-layer --metrics-json --backend {} --profile {} --model {} --timeout-ms {}",
            shell_escape(match request.backend {
                CleanupBackend::RuleBased => "rule-based",
                CleanupBackend::Ollama => "ollama",
                CleanupBackend::LlamaCpp => "llama-cpp",
            }),
            shell_escape(&request.profile),
            shell_escape(&request.model),
            request.timeout_ms,
        );
        c.arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=2")
            .arg(host)
            .arg(remote_cmd);
        c
    } else {
        let mut c = Command::new("cleanup-layer");
        c.arg("--backend")
            .arg(match request.backend {
                CleanupBackend::RuleBased => "rule-based",
                CleanupBackend::Ollama => "ollama",
                CleanupBackend::LlamaCpp => "llama-cpp",
            })
            .arg("--profile")
            .arg(&request.profile)
            .arg("--model")
            .arg(&request.model)
            .arg("--timeout-ms")
            .arg(request.timeout_ms.to_string())
            .arg("--metrics-json");
        c
    };

    let transport_setup_start = Instant::now();
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to run cleanup-layer (local or remote)")?;
    let transport_setup_ms = transport_setup_start.elapsed().as_millis();

    if let Some(mut stdin) = child.stdin.take() {
        let send_start = Instant::now();
        stdin.write_all(request.text.as_bytes())?;
        drop(stdin);
        let send_ms = send_start.elapsed().as_millis();

        let receive_start = Instant::now();
        let output = match child.wait_timeout(Duration::from_millis(timeout_ms + 2500))? {
            Some(_) => child.wait_with_output()?,
            None => {
                child.kill()?;
                child.wait_with_output()?
            }
        };
        let receive_ms = receive_start.elapsed().as_millis();

        if output.status.success() {
            let metrics: CleanupMetrics = serde_json::from_slice(&output.stdout)
                .context("Failed to parse cleanup metrics JSON")?;
            return Ok(CleanupRunMetrics {
                metrics,
                transport_setup_ms,
                send_ms,
                receive_ms,
                total_ms: total_start.elapsed().as_millis(),
                transport: if ssh_host.is_some() {
                    "ssh-process".to_string()
                } else {
                    "local-process".to_string()
                },
                target: ssh_host.unwrap_or("local-process").to_string(),
            });
        }

        let error_msg = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow::anyhow!(
            "cleanup-layer failed: {}",
            error_msg.trim()
        ));
    }

    Err(anyhow::anyhow!("cleanup-layer stdin was not available"))
}

fn run_cleanup(args: &Args, text: &str) -> Result<CleanupRunMetrics> {
    let request = CleanupRequest {
        backend: parse_cleanup_backend(&args.cleanup_backend),
        profile: args.cleanup_profile.clone(),
        model: "phi3".to_string(),
        timeout_ms: args.cleanup_timeout_ms,
        text: text.to_string(),
    };

    if let Some(addr) = args.cleanup_tcp_addr.as_deref() {
        let connect_start = Instant::now();
        let stream =
            StdTcpStream::connect(addr).context("Failed to connect to cleanup TCP service")?;
        stream.set_read_timeout(Some(Duration::from_millis(args.cleanup_timeout_ms + 2500)))?;
        stream.set_write_timeout(Some(Duration::from_millis(args.cleanup_timeout_ms + 2500)))?;
        let mut metrics = transact_cleanup_stream(stream, &request, "tcp", addr)?;
        metrics.transport_setup_ms = connect_start.elapsed().as_millis();
        return Ok(metrics);
    }

    if let Some(socket_path) = args.cleanup_socket.as_deref() {
        let connect_start = Instant::now();
        let stream =
            StdUnixStream::connect(socket_path).context("Failed to connect to cleanup socket")?;
        let mut metrics = transact_cleanup_stream(stream, &request, "unix-socket", socket_path)?;
        metrics.transport_setup_ms = connect_start.elapsed().as_millis();
        return Ok(metrics);
    }

    run_cleanup_via_process(
        &request,
        args.cleanup_ssh_host.as_deref(),
        args.cleanup_timeout_ms,
    )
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
            let res = Command::new("eitype").arg(text).status();
            if res.is_err() || !res.unwrap().success() {
                let res2 = Command::new("wtype").arg(text).status();
                if res2.is_err() || !res2.unwrap().success() {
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
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock_path)
    {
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
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(lock_path)?;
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
    let lock_path = env::temp_dir().join("dictation_client.lock");
    let lock_file = acquire_lock(&lock_path)?;
    if lock_file.is_none() {
        return Ok(());
    }

    struct LockGuard(PathBuf);
    impl Drop for LockGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _guard = LockGuard(lock_path);

    let _ = setup_logging();
    let args = Args::parse();
    let total_start = Instant::now();

    let capture = capture_audio_vad().await?;
    if capture.audio_bytes.is_empty() || capture.audio_bytes.len() < 100 {
        return Ok(());
    }
    let capture_path = save_capture_audio(&capture.audio_bytes).ok();

    let asr = run_asr(&args, &capture.audio_bytes).await?;

    let cleanup = run_cleanup(&args, &asr.text).unwrap_or_else(|error| {
        warn!(error = %error, "Cleanup failed. Falling back to raw ASR text.");
        CleanupRunMetrics {
            metrics: CleanupMetrics {
                output_text: asr.text.clone(),
                requested_backend: CleanupBackend::RuleBased,
                applied_mode: CleanupMode::FallbackRuleBased,
                profile: args.cleanup_profile.clone(),
                input_bytes: asr.text.len(),
                output_bytes: asr.text.len(),
                processing_ms: 0,
                llm_spawn_ms: None,
                llm_wait_ms: None,
            },
            transport_setup_ms: 0,
            send_ms: 0,
            receive_ms: 0,
            total_ms: 0,
            transport: if args.cleanup_ssh_host.is_some() {
                "ssh-process".to_string()
            } else {
                "fallback".to_string()
            },
            target: args
                .cleanup_tcp_addr
                .clone()
                .or(args.cleanup_socket.clone())
                .or(args.cleanup_ssh_host.clone())
                .unwrap_or_else(|| "raw-asr".to_string()),
        }
    });

    let inject_start = Instant::now();
    inject_text(&cleanup.metrics.output_text, args.injection)?;
    let inject_ms = inject_start.elapsed().as_millis();
    let total_ms = total_start.elapsed().as_millis();

    let record = DictationMetricsRecord {
        capture_ms: capture.capture_ms,
        capture_audio_bytes: capture.audio_bytes.len(),
        capture_path: capture_path.as_ref().map(|path| path.display().to_string()),
        asr,
        cleanup,
        injection_ms: inject_ms,
        total_ms,
    };

    let _ = append_metrics_record(&record);

    info!(
        capture_ms = record.capture_ms,
        capture_audio_bytes = record.capture_audio_bytes,
        capture_path = record.capture_path.as_deref().unwrap_or("unsaved"),
        asr_transport = %record.asr.transport,
        asr_target = %record.asr.target,
        asr_connect_ms = record.asr.connect_ms,
        asr_send_ms = record.asr.send_ms,
        asr_receive_ms = record.asr.receive_ms,
        asr_server_processing_ms = record.asr.server_processing_ms,
        asr_total_ms = record.asr.total_ms,
        asr_audio_bytes = record.asr.audio_bytes,
        asr_transcript_bytes = record.asr.transcript_bytes,
        cleanup_transport = %record.cleanup.transport,
        cleanup_target = %record.cleanup.target,
        cleanup_transport_setup_ms = record.cleanup.transport_setup_ms,
        cleanup_send_ms = record.cleanup.send_ms,
        cleanup_receive_ms = record.cleanup.receive_ms,
        cleanup_processing_ms = record.cleanup.metrics.processing_ms,
        cleanup_total_ms = record.cleanup.total_ms,
        cleanup_input_bytes = record.cleanup.metrics.input_bytes,
        cleanup_output_bytes = record.cleanup.metrics.output_bytes,
        cleanup_requested_backend = ?record.cleanup.metrics.requested_backend,
        cleanup_applied_mode = ?record.cleanup.metrics.applied_mode,
        cleanup_profile = %record.cleanup.metrics.profile,
        cleanup_llm_spawn_ms = record.cleanup.metrics.llm_spawn_ms,
        cleanup_llm_wait_ms = record.cleanup.metrics.llm_wait_ms,
        injection_ms = record.injection_ms,
        total_ms = record.total_ms,
        "Dictation pipeline finished"
    );

    println!("Injected: {}", record.cleanup.metrics.output_text);
    Ok(())
}
