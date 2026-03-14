use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{info, warn};
use tracing_subscriber::fmt::writer::BoxMakeWriter;
use wait_timeout::ChildExt;

#[derive(Parser, Debug)]
#[command(
    author,
    version,
    about = "Modular LLM cleanup layer for dictation",
    long_about = None
)]
struct Args {
    /// Cleanup backend to use for one-shot CLI mode.
    #[arg(short, long, value_enum, default_value_t = Backend::RuleBased)]
    backend: Backend,

    /// Profile determining the level and style of cleanup.
    #[arg(short, long, default_value = "default")]
    profile: String,

    /// Optional specific model to use (for ollama or llama.cpp).
    #[arg(short, long, default_value = "phi3")]
    model: String,

    /// Maximum time allowed for LLM cleanup (in milliseconds). Falls back to rule-based if exceeded.
    #[arg(short, long, default_value_t = 200)]
    timeout_ms: u64,

    /// Emit cleanup output and timing data as JSON for the dictation client.
    #[arg(long)]
    metrics_json: bool,

    /// Run as a persistent cleanup server.
    #[arg(long)]
    server: bool,

    /// Unix socket path for server mode.
    #[arg(long, default_value = "/tmp/stt-cleanup.sock")]
    socket: String,

    /// Optional TCP bind address for server mode.
    #[arg(long)]
    tcp_bind: Option<String>,
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Backend {
    RuleBased,
    Ollama,
    LlamaCpp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum CleanupMode {
    RuleBased,
    Llm,
    FallbackRuleBased,
}

#[derive(Debug, Serialize, Deserialize)]
struct CleanupMetrics {
    output_text: String,
    requested_backend: Backend,
    applied_mode: CleanupMode,
    profile: String,
    input_bytes: usize,
    output_bytes: usize,
    processing_ms: u128,
    llm_spawn_ms: Option<u128>,
    llm_wait_ms: Option<u128>,
}

#[derive(Debug)]
struct CleanupRun {
    output_text: String,
    applied_mode: CleanupMode,
    llm_spawn_ms: Option<u128>,
    llm_wait_ms: Option<u128>,
}

#[derive(Debug, Deserialize)]
struct CleanupRequest {
    backend: Backend,
    profile: String,
    model: String,
    timeout_ms: u64,
    text: String,
}

fn get_config_dir() -> PathBuf {
    if let Ok(xdg_config) = env::var("XDG_CONFIG_HOME") {
        PathBuf::from(xdg_config).join("stt")
    } else {
        let home = env::var("HOME").expect("HOME environment variable not set");
        PathBuf::from(home).join(".config").join("stt")
    }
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
            .open(state_dir.join("cleanup-layer.log"))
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

fn load_prompt(profile: &str) -> String {
    let prompts_dir = get_config_dir().join("prompts");
    let prompt_file = prompts_dir.join(format!("{}.txt", profile));

    if prompt_file.exists() {
        if let Ok(content) = fs::read_to_string(&prompt_file) {
            return content.trim().to_string();
        }
    }

    match profile {
        "default" => {
            "Rewrite the following speech transcription. Remove filler words. Fix punctuation and grammar. Preserve meaning."
        }
        "notes" => {
            "Rewrite the following speech transcription into clear, concise notes. Remove filler words and fix grammar."
        }
        "email" => {
            "Rewrite the following speech transcription into a clear, professional email. Fix all grammar and structural issues."
        }
        "code" => {
            "Rewrite the following speech transcription maintaining technical terms exactly. Minimal rewriting, keep punctuation appropriate for code context."
        }
        "vim-prose" => {
            "Rewrite the following speech transcription with perfect grammar and punctuation for a prose document. Remove all filler words."
        }
        _ => {
            "Rewrite the following speech transcription. Remove filler words. Fix punctuation and grammar. Preserve meaning."
        }
    }
    .to_string()
}

fn apply_rule_based_cleanup(text: &str, profile: &str) -> String {
    let mut cleaned = text.to_string();

    if profile == "code" {
        return cleaned.trim().to_string();
    }

    let fillers = Regex::new(r"(?i)\b(um|uh|like|you know|basically)\b\s*").unwrap();
    cleaned = fillers.replace_all(&cleaned, "").to_string();

    let whitespace = Regex::new(r"\s+").unwrap();
    cleaned = whitespace.replace_all(&cleaned, " ").to_string();

    cleaned = cleaned.trim().to_string();

    if !cleaned.is_empty() {
        let mut chars = cleaned.chars();
        if let Some(first) = chars.next() {
            cleaned = first.to_uppercase().collect::<String>() + chars.as_str();
        }

        if !cleaned.ends_with('.') && !cleaned.ends_with('!') && !cleaned.ends_with('?') {
            cleaned.push('.');
        }
    }

    cleaned
}

fn apply_llm_cleanup(
    text: &str,
    prompt: &str,
    backend: Backend,
    model: &str,
    timeout_ms: u64,
) -> Result<(String, Option<u128>, Option<u128>)> {
    let full_prompt = format!("{}\n\nText:\n{}", prompt, text);
    let timeout = Duration::from_millis(timeout_ms);
    let spawn_start = Instant::now();

    let mut child = match backend {
        Backend::Ollama => Command::new("ollama")
            .arg("run")
            .arg(model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to spawn ollama")?,
        Backend::LlamaCpp => Command::new("cleanup-llm")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to spawn cleanup-llm")?,
        Backend::RuleBased => unreachable!(),
    };
    let spawn_ms = spawn_start.elapsed().as_millis();

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(full_prompt.as_bytes())?;
    }

    let wait_start = Instant::now();
    match child.wait_timeout(timeout)? {
        Some(status) => {
            let wait_ms = wait_start.elapsed().as_millis();
            if status.success() {
                let mut stdout = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    out.read_to_end(&mut stdout)?;
                }
                Ok((
                    String::from_utf8_lossy(&stdout).trim().to_string(),
                    Some(spawn_ms),
                    Some(wait_ms),
                ))
            } else {
                let mut stderr = Vec::new();
                if let Some(mut err) = child.stderr.take() {
                    err.read_to_end(&mut stderr)?;
                }
                Err(anyhow::anyhow!(
                    "LLM command failed: {}",
                    String::from_utf8_lossy(&stderr)
                ))
            }
        }
        None => {
            child.kill()?;
            child.wait()?;
            Err(anyhow::anyhow!(
                "LLM process timed out after {}ms",
                timeout_ms
            ))
        }
    }
}

fn run_cleanup_request(request: CleanupRequest) -> CleanupMetrics {
    let input = request.text.trim();
    let start = Instant::now();

    let result = if request.backend == Backend::RuleBased {
        CleanupRun {
            output_text: apply_rule_based_cleanup(input, &request.profile),
            applied_mode: CleanupMode::RuleBased,
            llm_spawn_ms: None,
            llm_wait_ms: None,
        }
    } else {
        let prompt = load_prompt(&request.profile);
        match apply_llm_cleanup(
            input,
            &prompt,
            request.backend,
            &request.model,
            request.timeout_ms,
        ) {
            Ok((cleaned, llm_spawn_ms, llm_wait_ms)) => CleanupRun {
                output_text: cleaned,
                applied_mode: CleanupMode::Llm,
                llm_spawn_ms,
                llm_wait_ms,
            },
            Err(error) => {
                warn!(error = %error, "LLM cleanup failed or timed out. Falling back to rule-based.");
                CleanupRun {
                    output_text: apply_rule_based_cleanup(input, &request.profile),
                    applied_mode: CleanupMode::FallbackRuleBased,
                    llm_spawn_ms: None,
                    llm_wait_ms: None,
                }
            }
        }
    };

    let output_bytes = result.output_text.len();
    let metrics = CleanupMetrics {
        output_text: result.output_text,
        requested_backend: request.backend,
        applied_mode: result.applied_mode,
        profile: request.profile,
        input_bytes: input.len(),
        output_bytes,
        processing_ms: start.elapsed().as_millis(),
        llm_spawn_ms: result.llm_spawn_ms,
        llm_wait_ms: result.llm_wait_ms,
    };
    info!(
        output = %metrics.output_text,
        latency_ms = metrics.processing_ms,
        input_bytes = metrics.input_bytes,
        output_bytes = metrics.output_bytes,
        ?metrics.applied_mode,
        llm_spawn_ms = metrics.llm_spawn_ms,
        llm_wait_ms = metrics.llm_wait_ms,
        "Finished processing"
    );
    metrics
}

fn handle_cleanup_stream<RW>(stream: &mut RW) -> Result<()>
where
    RW: Read + Write,
{
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let json_len = u32::from_le_bytes(len_buf) as usize;

    let mut json_buf = vec![0u8; json_len];
    stream.read_exact(&mut json_buf)?;
    let request: CleanupRequest = serde_json::from_slice(&json_buf)?;

    let metrics = run_cleanup_request(request);
    let response = serde_json::to_vec(&metrics)?;
    let response_len = (response.len() as u32).to_le_bytes();
    stream.write_all(&response_len)?;
    stream.write_all(&response)?;
    stream.flush()?;
    Ok(())
}

fn serve_unix(socket_path: &str) -> Result<()> {
    let path = PathBuf::from(socket_path);
    if path.exists() {
        fs::remove_file(&path).context("Failed to remove existing cleanup socket")?;
    }
    let listener = UnixListener::bind(&path).context("Failed to bind cleanup Unix socket")?;
    info!(
        socket = socket_path,
        "cleanup-layer server listening on Unix socket"
    );

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                thread::spawn(move || {
                    if let Err(error) = handle_cleanup_stream(&mut stream) {
                        warn!(error = %error, "Cleanup Unix socket request failed");
                    }
                });
            }
            Err(error) => warn!(error = %error, "Cleanup Unix socket accept failed"),
        }
    }

    Ok(())
}

fn serve_tcp(bind_addr: &str) -> Result<()> {
    let listener = TcpListener::bind(bind_addr).context("Failed to bind cleanup TCP socket")?;
    info!(bind_addr, "cleanup-layer server listening on TCP");

    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => {
                thread::spawn(move || {
                    if let Err(error) = handle_cleanup_stream(&mut stream) {
                        warn!(error = %error, "Cleanup TCP request failed");
                    }
                });
            }
            Err(error) => warn!(error = %error, "Cleanup TCP accept failed"),
        }
    }

    Ok(())
}

fn run_server(args: &Args) -> Result<()> {
    if let Some(bind_addr) = args.tcp_bind.as_deref() {
        serve_tcp(bind_addr)?;
    } else {
        serve_unix(&args.socket)?;
    }
    Ok(())
}

fn run_cli(args: Args) -> Result<()> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let input = input.trim();

    if input.is_empty() {
        return Ok(());
    }

    let metrics = run_cleanup_request(CleanupRequest {
        backend: args.backend,
        profile: args.profile,
        model: args.model,
        timeout_ms: args.timeout_ms,
        text: input.to_string(),
    });

    if args.metrics_json {
        print!("{}", serde_json::to_string(&metrics)?);
    } else {
        print!("{}", metrics.output_text);
    }
    io::stdout().flush()?;
    Ok(())
}

fn main() -> Result<()> {
    let _ = setup_logging();
    let args = Args::parse();

    if args.server {
        run_server(&args)?;
    } else {
        run_cli(args)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filler_word_removal() {
        let input = "um like we need to restart the service";
        let output = apply_rule_based_cleanup(input, "default");
        assert!(!output.contains("um"));
        assert!(!output.contains("like"));
        assert!(output.contains("restart"));
    }

    #[test]
    fn test_capitalization() {
        let input = "hello world";
        let output = apply_rule_based_cleanup(input, "default");
        assert!(output.starts_with("H"));
    }

    #[test]
    fn test_terminal_punctuation() {
        let input = "we need to fix this";
        let output = apply_rule_based_cleanup(input, "default");
        assert!(output.ends_with(".") || output.ends_with("!") || output.ends_with("?"));
    }

    #[test]
    fn test_code_profile_skips_punctuation() {
        let input = "open parenthesis ampersand self close parenthesis";
        let output = apply_rule_based_cleanup(input, "code");
        assert!(!output.ends_with("."));
    }

    #[test]
    fn test_whitespace_normalization() {
        let input = "hello    world    test";
        let output = apply_rule_based_cleanup(input, "default");
        assert!(!output.contains("    "));
    }

    #[test]
    fn test_empty_input() {
        let output = apply_rule_based_cleanup("", "default");
        assert!(output.is_empty());
    }
}
