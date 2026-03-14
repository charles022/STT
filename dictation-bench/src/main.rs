use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tabled::{Table, Tabled};
use wait_timeout::ChildExt;

#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about = "Benchmark tool for the Linux dictation system",
    long_about = None
)]
struct Args {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Benchmark the cleanup layer specifically.
    Cleanup {
        #[arg(short, long, default_value = "rule-based")]
        backend: String,

        #[arg(short, long, default_value = "default")]
        profile: String,

        #[arg(long, value_enum, default_value_t = CleanupMode::Process)]
        mode: CleanupMode,

        #[arg(long)]
        socket: Option<String>,

        #[arg(long)]
        tcp_addr: Option<String>,

        #[arg(long)]
        ssh_host: Option<String>,
    },
    /// Benchmark an ASR engine directly.
    Asr {
        #[arg(short, long)]
        engine: String,

        #[arg(short, long)]
        audio_file: String,
    },
    /// Replay one saved WAV through multiple paths to compare identical input.
    Replay {
        #[arg(short, long)]
        audio_file: String,

        #[arg(short, long, default_value = "whisper")]
        engine: String,

        #[arg(long, default_value = "/tmp/stt-server.sock")]
        stt_socket: String,

        #[arg(long)]
        stt_tcp_addr: Option<String>,

        #[arg(long, default_value = "rule-based")]
        cleanup_backend: String,

        #[arg(long, default_value = "default")]
        cleanup_profile: String,

        #[arg(long)]
        cleanup_socket: Option<String>,

        #[arg(long)]
        cleanup_tcp_addr: Option<String>,

        #[arg(long)]
        cleanup_ssh_host: Option<String>,
    },
    /// Summarize JSONL dictation metrics produced by dictation-client.
    Summary {
        #[arg(
            long,
            default_value = "/home/chuck/.local/state/stt/metrics/dictation-client.jsonl"
        )]
        metrics_file: String,
    },
    /// Interactive pipeline benchmark.
    Interactive,
}

#[derive(Copy, Clone, PartialEq, Eq, ValueEnum, Debug)]
enum CleanupMode {
    Process,
    Socket,
    Tcp,
    Ssh,
}

#[derive(Serialize, Deserialize)]
struct TranscribeRequest {
    engine: String,
    audio_size: usize,
}

#[derive(Deserialize)]
struct TranscribeResponse {
    text: String,
    server_processing_ms: u128,
    audio_bytes: usize,
    transcript_bytes: usize,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum CleanupBackend {
    RuleBased,
    Ollama,
    LlamaCpp,
}

#[derive(Serialize, Deserialize)]
struct CleanupRequest {
    backend: CleanupBackend,
    profile: String,
    model: String,
    timeout_ms: u64,
    text: String,
}

#[derive(Deserialize)]
struct CleanupMetrics {
    output_text: String,
    processing_ms: u128,
}

#[derive(Tabled)]
struct CleanupResult {
    phrase_id: usize,
    mode: String,
    raw_input: String,
    cleaned_output: String,
    expected_output: String,
    total_ms: u128,
    processing_ms: u128,
    accuracy_percent: f64,
}

#[derive(Tabled)]
struct AsrResult {
    engine: String,
    audio_file: String,
    latency_ms: u128,
    transcribed: String,
}

#[derive(Tabled)]
struct ReplayResult {
    label: String,
    asr_transport: String,
    cleanup_transport: String,
    asr_total_ms: u128,
    cleanup_total_ms: u128,
    end_to_end_ms: u128,
    asr_server_ms: u128,
    cleanup_processing_ms: u128,
    final_text: String,
}

#[derive(Deserialize)]
struct AsrMetricsRecord {
    connect_ms: u128,
    send_ms: u128,
    receive_ms: u128,
    total_ms: u128,
    server_processing_ms: u128,
    audio_bytes: usize,
    transcript_bytes: usize,
    transport: String,
}

#[derive(Deserialize)]
struct CleanupMetricsRecord {
    transport_setup_ms: u128,
    send_ms: u128,
    receive_ms: u128,
    total_ms: u128,
    transport: String,
    target: String,
    metrics: CleanupMetricsPayload,
}

#[derive(Deserialize)]
struct CleanupMetricsPayload {
    processing_ms: u128,
    input_bytes: usize,
    output_bytes: usize,
    llm_spawn_ms: Option<u128>,
    llm_wait_ms: Option<u128>,
}

#[derive(Deserialize)]
struct DictationMetricsRecord {
    capture_ms: u128,
    capture_audio_bytes: usize,
    capture_path: Option<String>,
    asr: AsrMetricsRecord,
    cleanup: CleanupMetricsRecord,
    injection_ms: u128,
    total_ms: u128,
}

struct AsrReplayMetrics {
    text: String,
    total_ms: u128,
    server_processing_ms: u128,
    transport: String,
}

struct CleanupReplayMetrics {
    output_text: String,
    total_ms: u128,
    processing_ms: u128,
    transport: String,
}

fn calculate_accuracy(expected: &str, actual: &str) -> f64 {
    let dist = strsim::levenshtein(&expected.to_lowercase(), &actual.to_lowercase());
    let max_len = std::cmp::max(expected.len(), actual.len()) as f64;
    if max_len == 0.0 {
        return 100.0;
    }
    ((max_len - dist as f64) / max_len) * 100.0
}

fn median(values: &mut [u128]) -> u128 {
    values.sort_unstable();
    values[values.len() / 2]
}

fn percentile_95(values: &mut [u128]) -> u128 {
    values.sort_unstable();
    let index = ((values.len() as f64) * 0.95).floor() as usize;
    values[index.min(values.len().saturating_sub(1))]
}

fn parse_cleanup_backend(value: &str) -> CleanupBackend {
    match value {
        "ollama" => CleanupBackend::Ollama,
        "llama-cpp" => CleanupBackend::LlamaCpp,
        _ => CleanupBackend::RuleBased,
    }
}

fn shell_escape(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

fn request_cleanup_over_stream<RW>(
    mut stream: RW,
    request: &CleanupRequest,
) -> Result<CleanupReplayMetrics>
where
    RW: Read + Write,
{
    let total_start = Instant::now();
    let request_json = serde_json::to_vec(request)?;
    let request_len = (request_json.len() as u32).to_le_bytes();
    stream.write_all(&request_len)?;
    stream.write_all(&request_json)?;
    stream.flush()?;

    let mut response_len_buf = [0u8; 4];
    stream.read_exact(&mut response_len_buf)?;
    let response_len = u32::from_le_bytes(response_len_buf) as usize;
    let mut response_buf = vec![0u8; response_len];
    stream.read_exact(&mut response_buf)?;

    let metrics: CleanupMetrics = serde_json::from_slice(&response_buf)?;
    Ok(CleanupReplayMetrics {
        output_text: metrics.output_text,
        total_ms: total_start.elapsed().as_millis(),
        processing_ms: metrics.processing_ms,
        transport: String::new(),
    })
}

fn request_cleanup_process(
    backend: &str,
    profile: &str,
    text: &str,
    ssh_host: Option<&str>,
) -> Result<CleanupReplayMetrics> {
    let total_start = Instant::now();
    let mut cmd = if let Some(host) = ssh_host {
        let mut c = Command::new("ssh");
        c.arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("ConnectTimeout=2")
            .arg(host)
            .arg(format!(
                "PATH=\"$HOME/.local/bin:$PATH\" cleanup-layer --metrics-json --backend {} --profile {}",
                shell_escape(backend),
                shell_escape(profile)
            ));
        c
    } else {
        let mut c = Command::new("cleanup-layer");
        c.arg("--backend")
            .arg(backend)
            .arg("--profile")
            .arg(profile)
            .arg("--metrics-json");
        c
    };

    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn cleanup-layer")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    let output = match child.wait_timeout(Duration::from_millis(4000))? {
        Some(_) => child.wait_with_output()?,
        None => {
            child.kill()?;
            child.wait_with_output()?
        }
    };
    if !output.status.success() {
        return Err(anyhow::anyhow!(
            "cleanup-layer failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let metrics: CleanupMetrics = serde_json::from_slice(&output.stdout)?;
    Ok(CleanupReplayMetrics {
        output_text: metrics.output_text,
        total_ms: total_start.elapsed().as_millis(),
        processing_ms: metrics.processing_ms,
        transport: if ssh_host.is_some() {
            "ssh-process".to_string()
        } else {
            "local-process".to_string()
        },
    })
}

fn request_cleanup_socket(
    backend: &str,
    profile: &str,
    text: &str,
    socket: &str,
) -> Result<CleanupReplayMetrics> {
    let stream = UnixStream::connect(socket).context("Failed to connect to cleanup socket")?;
    let mut metrics = request_cleanup_over_stream(
        stream,
        &CleanupRequest {
            backend: parse_cleanup_backend(backend),
            profile: profile.to_string(),
            model: "phi3".to_string(),
            timeout_ms: 1500,
            text: text.to_string(),
        },
    )?;
    metrics.transport = "unix-socket".to_string();
    Ok(metrics)
}

fn request_cleanup_tcp(
    backend: &str,
    profile: &str,
    text: &str,
    addr: &str,
) -> Result<CleanupReplayMetrics> {
    let stream = TcpStream::connect(addr).context("Failed to connect to cleanup TCP service")?;
    let mut metrics = request_cleanup_over_stream(
        stream,
        &CleanupRequest {
            backend: parse_cleanup_backend(backend),
            profile: profile.to_string(),
            model: "phi3".to_string(),
            timeout_ms: 1500,
            text: text.to_string(),
        },
    )?;
    metrics.transport = "tcp".to_string();
    Ok(metrics)
}

fn request_asr_unix(engine: &str, audio: &[u8], socket_path: &str) -> Result<AsrReplayMetrics> {
    let total_start = Instant::now();
    let mut stream = UnixStream::connect(socket_path).context("Failed to connect to stt-server")?;
    let request = TranscribeRequest {
        engine: engine.to_string(),
        audio_size: audio.len(),
    };
    let json_bytes = serde_json::to_vec(&request)?;
    let len_bytes = (json_bytes.len() as u32).to_le_bytes();
    stream.write_all(&len_bytes)?;
    stream.write_all(&json_bytes)?;
    stream.write_all(audio)?;

    let mut res_len_bytes = [0u8; 4];
    stream.read_exact(&mut res_len_bytes)?;
    let res_len = u32::from_le_bytes(res_len_bytes) as usize;
    let mut res_json_bytes = vec![0u8; res_len];
    stream.read_exact(&mut res_json_bytes)?;
    let res: TranscribeResponse = serde_json::from_slice(&res_json_bytes)?;
    Ok(AsrReplayMetrics {
        text: res.text,
        total_ms: total_start.elapsed().as_millis(),
        server_processing_ms: res.server_processing_ms,
        transport: format!(
            "unix-socket:{} ({}->{})",
            socket_path, res.audio_bytes, res.transcript_bytes
        ),
    })
}

fn request_asr_tcp(engine: &str, audio: &[u8], addr: &str) -> Result<AsrReplayMetrics> {
    let total_start = Instant::now();
    let mut stream = TcpStream::connect(addr).context("Failed to connect to stt-server TCP")?;
    let request = TranscribeRequest {
        engine: engine.to_string(),
        audio_size: audio.len(),
    };
    let json_bytes = serde_json::to_vec(&request)?;
    let len_bytes = (json_bytes.len() as u32).to_le_bytes();
    stream.write_all(&len_bytes)?;
    stream.write_all(&json_bytes)?;
    stream.write_all(audio)?;

    let mut res_len_bytes = [0u8; 4];
    stream.read_exact(&mut res_len_bytes)?;
    let res_len = u32::from_le_bytes(res_len_bytes) as usize;
    let mut res_json_bytes = vec![0u8; res_len];
    stream.read_exact(&mut res_json_bytes)?;
    let res: TranscribeResponse = serde_json::from_slice(&res_json_bytes)?;
    Ok(AsrReplayMetrics {
        text: res.text,
        total_ms: total_start.elapsed().as_millis(),
        server_processing_ms: res.server_processing_ms,
        transport: format!(
            "tcp:{} ({}->{})",
            addr, res.audio_bytes, res.transcript_bytes
        ),
    })
}

fn run_cleanup_benchmark(
    backend: &str,
    profile: &str,
    mode: CleanupMode,
    socket: Option<&str>,
    tcp_addr: Option<&str>,
    ssh_host: Option<&str>,
) -> Result<()> {
    let test_cases = vec![
        (
            "uh create a new cargo workspace for the project",
            "Create a new cargo workspace for the project.",
        ),
        (
            "like add a btree map from string to vec of usize",
            "Add a btree map from string to vec of usize.",
        ),
        (
            "basically run sudo systemctl restart podman",
            "Run sudo systemctl restart podman.",
        ),
        (
            "this function should return result angle bracket t comma e angle bracket",
            "This function should return result angle bracket t comma e angle bracket.",
        ),
        (
            "open parenthesis ampersand self close parenthesis arrow impl iterator",
            "Open parenthesis ampersand self close parenthesis arrow impl iterator.",
        ),
    ];

    println!("Benchmarking Cleanup Layer");
    println!(
        "Backend: {}, Profile: {}, Mode: {:?}",
        backend, profile, mode
    );
    println!("--------------------------------------------------");

    let mut results = Vec::new();
    let mut totals = Vec::new();
    let mut processing = Vec::new();

    for (index, (raw, expected)) in test_cases.iter().enumerate() {
        let metrics = match mode {
            CleanupMode::Process => request_cleanup_process(backend, profile, raw, None)?,
            CleanupMode::Socket => request_cleanup_socket(
                backend,
                profile,
                raw,
                socket.context("Cleanup socket mode requires --socket")?,
            )?,
            CleanupMode::Tcp => request_cleanup_tcp(
                backend,
                profile,
                raw,
                tcp_addr.context("Cleanup TCP mode requires --tcp-addr")?,
            )?,
            CleanupMode::Ssh => request_cleanup_process(
                backend,
                profile,
                raw,
                Some(ssh_host.context("Cleanup SSH mode requires --ssh-host")?),
            )?,
        };

        let accuracy = calculate_accuracy(expected, &metrics.output_text);
        totals.push(metrics.total_ms);
        processing.push(metrics.processing_ms);
        results.push(CleanupResult {
            phrase_id: index + 1,
            mode: format!("{:?}", mode).to_lowercase(),
            raw_input: raw.to_string(),
            cleaned_output: metrics.output_text,
            expected_output: expected.to_string(),
            total_ms: metrics.total_ms,
            processing_ms: metrics.processing_ms,
            accuracy_percent: accuracy,
        });
    }

    println!("{}", Table::new(&results));
    let avg_accuracy: f64 =
        results.iter().map(|row| row.accuracy_percent).sum::<f64>() / results.len() as f64;
    println!("\nSummary:");
    println!("Median Total Cleanup Time: {} ms", median(&mut totals));
    println!("p95 Total Cleanup Time: {} ms", percentile_95(&mut totals));
    println!("Median Processing Time: {} ms", median(&mut processing));
    println!("p95 Processing Time: {} ms", percentile_95(&mut processing));
    println!("Average Accuracy: {:.2}%", avg_accuracy);
    Ok(())
}

fn run_asr_benchmark(engine: &str, audio_file: &str) -> Result<()> {
    println!("Benchmarking ASR Engine");
    println!("Engine: {}, Audio: {}", engine, audio_file);
    println!("--------------------------------------------------");

    let start = Instant::now();
    let output = Command::new("voxtype")
        .arg("transcribe")
        .arg("--engine")
        .arg(engine)
        .arg(audio_file)
        .output()
        .context("Failed to run voxtype. Ensure it supports the `transcribe` subcommand.")?;

    let duration = start.elapsed();
    if !output.status.success() {
        eprintln!("ASR failed: {}", String::from_utf8_lossy(&output.stderr));
        return Err(anyhow::anyhow!("ASR execution failed"));
    }

    let transcribed = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let result = vec![AsrResult {
        engine: engine.to_string(),
        audio_file: audio_file.to_string(),
        latency_ms: duration.as_millis(),
        transcribed,
    }];
    println!("{}", Table::new(result));
    Ok(())
}

fn run_replay(
    audio_file: &str,
    engine: &str,
    stt_socket: &str,
    stt_tcp_addr: Option<&str>,
    cleanup_backend: &str,
    cleanup_profile: &str,
    cleanup_socket: Option<&str>,
    cleanup_tcp_addr: Option<&str>,
    cleanup_ssh_host: Option<&str>,
) -> Result<()> {
    let audio = std::fs::read(audio_file).context("Failed to read saved WAV")?;
    let mut rows = Vec::new();

    let local_asr = request_asr_unix(engine, &audio, stt_socket)?;
    let local_cleanup =
        request_cleanup_process(cleanup_backend, cleanup_profile, &local_asr.text, None)?;
    rows.push(ReplayResult {
        label: "local-process".to_string(),
        asr_transport: local_asr.transport.clone(),
        cleanup_transport: local_cleanup.transport,
        asr_total_ms: local_asr.total_ms,
        cleanup_total_ms: local_cleanup.total_ms,
        end_to_end_ms: local_asr.total_ms + local_cleanup.total_ms,
        asr_server_ms: local_asr.server_processing_ms,
        cleanup_processing_ms: local_cleanup.processing_ms,
        final_text: local_cleanup.output_text,
    });

    if let Some(socket) = cleanup_socket {
        let cleanup =
            request_cleanup_socket(cleanup_backend, cleanup_profile, &local_asr.text, socket)?;
        rows.push(ReplayResult {
            label: "local-warm-cleanup".to_string(),
            asr_transport: local_asr.transport.clone(),
            cleanup_transport: cleanup.transport,
            asr_total_ms: local_asr.total_ms,
            cleanup_total_ms: cleanup.total_ms,
            end_to_end_ms: local_asr.total_ms + cleanup.total_ms,
            asr_server_ms: local_asr.server_processing_ms,
            cleanup_processing_ms: cleanup.processing_ms,
            final_text: cleanup.output_text,
        });
    }

    if let Some(host) = cleanup_ssh_host {
        let cleanup = request_cleanup_process(
            cleanup_backend,
            cleanup_profile,
            &local_asr.text,
            Some(host),
        )?;
        rows.push(ReplayResult {
            label: "local-asr-remote-cleanup-ssh".to_string(),
            asr_transport: local_asr.transport.clone(),
            cleanup_transport: cleanup.transport,
            asr_total_ms: local_asr.total_ms,
            cleanup_total_ms: cleanup.total_ms,
            end_to_end_ms: local_asr.total_ms + cleanup.total_ms,
            asr_server_ms: local_asr.server_processing_ms,
            cleanup_processing_ms: cleanup.processing_ms,
            final_text: cleanup.output_text,
        });
    }

    if let Some(addr) = cleanup_tcp_addr {
        let cleanup = request_cleanup_tcp(cleanup_backend, cleanup_profile, &local_asr.text, addr)?;
        rows.push(ReplayResult {
            label: "local-asr-remote-cleanup-tcp".to_string(),
            asr_transport: local_asr.transport.clone(),
            cleanup_transport: cleanup.transport,
            asr_total_ms: local_asr.total_ms,
            cleanup_total_ms: cleanup.total_ms,
            end_to_end_ms: local_asr.total_ms + cleanup.total_ms,
            asr_server_ms: local_asr.server_processing_ms,
            cleanup_processing_ms: cleanup.processing_ms,
            final_text: cleanup.output_text,
        });
    }

    if let Some(addr) = stt_tcp_addr {
        let remote_asr = request_asr_tcp(engine, &audio, addr)?;
        let remote_cleanup = if let Some(cleanup_addr) = cleanup_tcp_addr {
            request_cleanup_tcp(
                cleanup_backend,
                cleanup_profile,
                &remote_asr.text,
                cleanup_addr,
            )?
        } else {
            request_cleanup_process(cleanup_backend, cleanup_profile, &remote_asr.text, None)?
        };
        rows.push(ReplayResult {
            label: "remote-asr".to_string(),
            asr_transport: remote_asr.transport,
            cleanup_transport: remote_cleanup.transport,
            asr_total_ms: remote_asr.total_ms,
            cleanup_total_ms: remote_cleanup.total_ms,
            end_to_end_ms: remote_asr.total_ms + remote_cleanup.total_ms,
            asr_server_ms: remote_asr.server_processing_ms,
            cleanup_processing_ms: remote_cleanup.processing_ms,
            final_text: remote_cleanup.output_text,
        });
    }

    println!("Replay Source: {}", audio_file);
    println!("{}", Table::new(rows));
    Ok(())
}

fn run_summary(metrics_file: &str) -> Result<()> {
    let file = File::open(metrics_file).context("Failed to open metrics file")?;
    let reader = BufReader::new(file);
    let mut records = Vec::new();

    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        records.push(serde_json::from_str::<DictationMetricsRecord>(&line)?);
    }

    if records.is_empty() {
        return Err(anyhow::anyhow!("No metrics records found"));
    }

    let avg = |values: Vec<u128>| values.iter().sum::<u128>() as f64 / values.len() as f64;
    println!("Runs: {}", records.len());
    println!(
        "Average capture time: {:.1} ms",
        avg(records.iter().map(|r| r.capture_ms).collect())
    );
    println!(
        "Average ASR total: {:.1} ms",
        avg(records.iter().map(|r| r.asr.total_ms).collect())
    );
    println!(
        "Average ASR connect/send/receive: {:.1}/{:.1}/{:.1} ms",
        avg(records.iter().map(|r| r.asr.connect_ms).collect()),
        avg(records.iter().map(|r| r.asr.send_ms).collect()),
        avg(records.iter().map(|r| r.asr.receive_ms).collect())
    );
    println!(
        "Average ASR server processing: {:.1} ms",
        avg(records.iter().map(|r| r.asr.server_processing_ms).collect())
    );
    println!(
        "Average cleanup total: {:.1} ms",
        avg(records.iter().map(|r| r.cleanup.total_ms).collect())
    );
    println!(
        "Average cleanup setup/send/receive: {:.1}/{:.1}/{:.1} ms",
        avg(records
            .iter()
            .map(|r| r.cleanup.transport_setup_ms)
            .collect()),
        avg(records.iter().map(|r| r.cleanup.send_ms).collect()),
        avg(records.iter().map(|r| r.cleanup.receive_ms).collect())
    );
    println!(
        "Average cleanup processing: {:.1} ms",
        avg(records
            .iter()
            .map(|r| r.cleanup.metrics.processing_ms)
            .collect())
    );
    println!(
        "Average injection time: {:.1} ms",
        avg(records.iter().map(|r| r.injection_ms).collect())
    );
    println!(
        "Average end-to-end time: {:.1} ms",
        avg(records.iter().map(|r| r.total_ms).collect())
    );
    println!(
        "Average recorded audio bytes: {:.1}",
        records
            .iter()
            .map(|r| r.capture_audio_bytes as f64)
            .sum::<f64>()
            / records.len() as f64
    );

    let latest = records.last().unwrap();
    println!("\nLatest run:");
    println!(
        "Capture path: {}",
        latest.capture_path.as_deref().unwrap_or("unsaved")
    );
    println!(
        "ASR transport: {} | audio bytes: {} | transcript bytes: {}",
        latest.asr.transport, latest.asr.audio_bytes, latest.asr.transcript_bytes
    );
    println!(
        "Cleanup transport: {} -> {} | input bytes: {} | output bytes: {} | llm spawn: {:?} | llm wait: {:?}",
        latest.cleanup.transport,
        latest.cleanup.target,
        latest.cleanup.metrics.input_bytes,
        latest.cleanup.metrics.output_bytes,
        latest.cleanup.metrics.llm_spawn_ms,
        latest.cleanup.metrics.llm_wait_ms
    );
    Ok(())
}

fn run_interactive_benchmark() -> Result<()> {
    let test_phrases = vec![
        "create a new cargo workspace for the project",
        "add a btree map from string to vec of usize",
        "run sudo systemctl restart podman",
        "this function should return result angle bracket t comma e angle bracket",
        "open parenthesis ampersand self close parenthesis arrow impl iterator",
    ];

    println!("Interactive End-to-End Pipeline Benchmark");
    println!("Instructions:");
    println!("1. Start your dictation tool.");
    println!("2. For each phrase, press Enter when you release the hotkey.");
    println!("3. Dictate the phrase exactly as shown.");
    println!("4. Press Enter when transcription appears.");
    println!("--------------------------------------------------");

    for (index, expected) in test_phrases.iter().enumerate() {
        println!("\nPhrase {}: {}", index + 1, expected);
        println!("Press Enter when you release the dictation hotkey...");
        let mut discard = String::new();
        io::stdin().read_line(&mut discard)?;

        let start = Instant::now();
        println!("Dictate now. Press Enter when transcription appears:");
        let mut actual = String::new();
        io::stdin().read_line(&mut actual)?;

        let duration = start.elapsed();
        let actual_trim = actual.trim();
        let accuracy = calculate_accuracy(expected, actual_trim);
        println!("Latency: {} ms", duration.as_millis());
        println!("Accuracy: {:.2}%", accuracy);
        println!("Transcribed: {}", actual_trim);
    }

    println!("\nBenchmark complete.");
    Ok(())
}

fn main() -> Result<()> {
    let args = Args::parse();

    match args.command {
        Commands::Cleanup {
            backend,
            profile,
            mode,
            socket,
            tcp_addr,
            ssh_host,
        } => run_cleanup_benchmark(
            &backend,
            &profile,
            mode,
            socket.as_deref(),
            tcp_addr.as_deref(),
            ssh_host.as_deref(),
        )?,
        Commands::Asr { engine, audio_file } => run_asr_benchmark(&engine, &audio_file)?,
        Commands::Replay {
            audio_file,
            engine,
            stt_socket,
            stt_tcp_addr,
            cleanup_backend,
            cleanup_profile,
            cleanup_socket,
            cleanup_tcp_addr,
            cleanup_ssh_host,
        } => run_replay(
            &audio_file,
            &engine,
            &stt_socket,
            stt_tcp_addr.as_deref(),
            &cleanup_backend,
            &cleanup_profile,
            cleanup_socket.as_deref(),
            cleanup_tcp_addr.as_deref(),
            cleanup_ssh_host.as_deref(),
        )?,
        Commands::Summary { metrics_file } => run_summary(&metrics_file)?,
        Commands::Interactive => run_interactive_benchmark()?,
    }

    Ok(())
}
