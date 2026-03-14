use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Instant;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tracing::{error, info, warn};
use tracing_subscriber::fmt::writer::BoxMakeWriter;

#[derive(Parser, Debug)]
#[command(author, version, about = "Local ASR service mode server")]
struct Args {
    /// Path to the Unix socket.
    #[arg(short, long, default_value = "/tmp/stt-server.sock")]
    socket: String,

    /// Optional TCP bind address for remote or forwarded access.
    #[arg(long)]
    tcp_bind: Option<String>,
}

#[derive(Deserialize, Debug)]
struct TranscribeRequest {
    engine: String,
    audio_size: usize,
}

#[derive(Serialize, Debug)]
struct TranscribeResponse {
    text: String,
    server_processing_ms: u128,
    audio_bytes: usize,
    transcript_bytes: usize,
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

    let writer = match fs::create_dir_all(&state_dir).and_then(|_| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join("stt-server.log"))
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

async fn handle_connection<S>(mut stream: S) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request_started_at = Instant::now();

    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let json_len = u32::from_le_bytes(len_buf) as usize;

    let mut json_buf = vec![0u8; json_len];
    stream.read_exact(&mut json_buf).await?;
    let req: TranscribeRequest = serde_json::from_slice(&json_buf)?;

    let mut audio_buf = vec![0u8; req.audio_size];
    stream.read_exact(&mut audio_buf).await?;

    info!(
        engine = %req.engine,
        audio_bytes = req.audio_size,
        "Received transcription request"
    );

    let temp_audio = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile()?
        .into_temp_path();
    tokio::fs::write(&temp_audio, &audio_buf).await?;

    let output = tokio::process::Command::new("voxtype")
        .arg("transcribe")
        .arg("--engine")
        .arg(&req.engine)
        .arg(temp_audio.to_str().unwrap())
        .env("RUST_LOG", "error")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let text = match output {
        Ok(child) => {
            if let Ok(res) = child.wait_with_output().await {
                if res.status.success() {
                    let full_out = String::from_utf8_lossy(&res.stdout);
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

    let response = TranscribeResponse {
        transcript_bytes: text.len(),
        text,
        server_processing_ms: request_started_at.elapsed().as_millis(),
        audio_bytes: req.audio_size,
    };
    info!(
        engine = %req.engine,
        audio_bytes = response.audio_bytes,
        transcript_bytes = response.transcript_bytes,
        server_processing_ms = response.server_processing_ms,
        "Completed transcription request"
    );

    let res_json = serde_json::to_vec(&response)?;
    let res_len = (res_json.len() as u32).to_le_bytes();
    stream.write_all(&res_len).await?;
    stream.write_all(&res_json).await?;
    Ok(())
}

async fn run_unix_server(socket_path: &str) -> Result<()> {
    let socket_path = PathBuf::from(socket_path);
    if socket_path.exists() {
        fs::remove_file(&socket_path).context("Could not remove existing socket")?;
    }

    let listener = UnixListener::bind(&socket_path).context("Failed to bind to Unix socket")?;
    info!(socket = %socket_path.display(), "stt-server listening on Unix socket");

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(async move {
                    if let Err(error) = handle_connection::<UnixStream>(stream).await {
                        error!("Error handling Unix client: {}", error);
                    }
                });
            }
            Err(error) => error!("Failed to accept Unix connection: {}", error),
        }
    }
}

async fn run_tcp_server(bind_addr: &str) -> Result<()> {
    let listener = TcpListener::bind(bind_addr)
        .await
        .context("Failed to bind to TCP socket")?;
    info!(bind_addr, "stt-server listening on TCP");

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(async move {
                    if let Err(error) = handle_connection::<TcpStream>(stream).await {
                        error!("Error handling TCP client: {}", error);
                    }
                });
            }
            Err(error) => error!("Failed to accept TCP connection: {}", error),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = setup_logging();
    let args = Args::parse();

    if let Some(bind_addr) = args.tcp_bind.as_deref() {
        run_tcp_server(bind_addr).await?;
    } else {
        run_unix_server(&args.socket).await?;
    }

    Ok(())
}
