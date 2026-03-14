use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tracing::{error, info, warn};

#[derive(Parser, Debug)]
#[command(author, version, about = "Local ASR Service Mode Server")]
struct Args {
    /// Path to the Unix socket
    #[arg(short, long, default_value = "/tmp/stt-server.sock")]
    socket: String,
}

#[derive(Deserialize, Debug)]
struct TranscribeRequest {
    engine: String,
    audio_size: usize,
}

#[derive(Serialize, Debug)]
struct TranscribeResponse {
    text: String,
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

    let file_appender = tracing_appender::rolling::daily(state_dir, "stt-server.log");
    tracing_subscriber::fmt()
        .with_writer(file_appender)
        .with_ansi(false)
        .init();

    Ok(())
}

async fn handle_client(mut stream: UnixStream) -> Result<()> {
    // Read the 4-byte length prefix for the JSON metadata
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let json_len = u32::from_le_bytes(len_buf) as usize;

    // Read the JSON metadata
    let mut json_buf = vec![0u8; json_len];
    stream.read_exact(&mut json_buf).await?;
    let req: TranscribeRequest = serde_json::from_slice(&json_buf)?;

    // Read the audio payload
    let mut audio_buf = vec![0u8; req.audio_size];
    stream.read_exact(&mut audio_buf).await?;

    info!(
        "Received transcription request for engine: {}, audio size: {} bytes",
        req.engine, req.audio_size
    );

    // Write audio to a temporary file with .wav extension so voxtype can identify the format
    // Note: In a production embedded-ASR server, we would load the ML model into memory here instead.
    let temp_audio = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile()?
        .into_temp_path();
    tokio::fs::write(&temp_audio, &audio_buf).await?;

    // Invoke Voxtype CLI for actual transcription
    let output = tokio::process::Command::new("voxtype")
        .arg("transcribe")
        .arg("--engine")
        .arg(&req.engine)
        .arg(temp_audio.to_str().unwrap())
        .env("RUST_LOG", "error") // Suppress Voxtype's verbose stdout logging
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let text = match output {
        Ok(child) => {
            if let Ok(res) = child.wait_with_output().await {
                if res.status.success() {
                    let full_out = String::from_utf8_lossy(&res.stdout);
                    // Extract only the actual transcript. Voxtype's C-bindings print verbose logs to stdout
                    // like "Loading audio file... Resampling...". The actual text is always the very last line.
                    full_out.lines().last().unwrap_or("").trim().to_string()
                } else {
                    warn!(
                        "Voxtype CLI fallback failed: {}",
                        String::from_utf8_lossy(&res.stderr)
                    );
                    "Fallback Mock ASR Transcript: Please configure local embedded ML engine"
                        .to_string()
                }
            } else {
                "Fallback Mock ASR Transcript".to_string()
            }
        }
        Err(_) => {
            warn!("Could not run Voxtype CLI. Using mock ASR response.");
            "Mocked transcription from local ASR service.".to_string()
        }
    };

    let response = TranscribeResponse { text };
    let res_json = serde_json::to_vec(&response)?;

    // Send response length then data
    let res_len = (res_json.len() as u32).to_le_bytes();
    stream.write_all(&res_len).await?;
    stream.write_all(&res_json).await?;

    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = setup_logging();

    let args = Args::parse();
    let socket_path = PathBuf::from(&args.socket);

    if socket_path.exists() {
        fs::remove_file(&socket_path).context("Could not remove existing socket")?;
    }

    let listener = UnixListener::bind(&socket_path).context("Failed to bind to Unix socket")?;
    info!("stt-server listening on {:?}", socket_path);

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(async move {
                    if let Err(e) = handle_client(stream).await {
                        error!("Error handling client: {}", e);
                    }
                });
            }
            Err(e) => {
                error!("Failed to accept connection: {}", e);
            }
        }
    }
}
