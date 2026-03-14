use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use regex::Regex;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tracing::{info, warn};
use wait_timeout::ChildExt;

#[derive(Parser, Debug)]
#[command(author, version, about = "Modular LLM Cleanup layer for dictation", long_about = None)]
struct Args {
    /// Cleanup backend to use
    #[arg(short, long, value_enum, default_value_t = Backend::RuleBased)]
    backend: Backend,

    /// Profile determining the level and style of cleanup
    #[arg(short, long, default_value = "default")]
    profile: String,

    /// Optional specific model to use (for ollama or llama.cpp)
    #[arg(short, long, default_value = "phi3")]
    model: String,

    /// Maximum time allowed for LLM cleanup (in milliseconds). Falls back to rule-based if exceeded.
    #[arg(short, long, default_value_t = 200)]
    timeout_ms: u64,
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum, Debug)]
enum Backend {
    RuleBased,
    Ollama,
    LlamaCpp,
}

fn get_config_dir() -> PathBuf {
    if let Ok(xdg_config) = env::var("XDG_CONFIG_HOME") {
        PathBuf::from(xdg_config).join("stt")
    } else {
        let home = env::var("HOME").expect("HOME environment variable not set");
        PathBuf::from(home).join(".config").join("stt")
    }
}

fn load_prompt(profile: &str) -> String {
    let prompts_dir = get_config_dir().join("prompts");
    let prompt_file = prompts_dir.join(format!("{}.txt", profile));

    if prompt_file.exists() {
        if let Ok(content) = fs::read_to_string(&prompt_file) {
            return content.trim().to_string();
        }
    }

    // Default fallback prompts if file doesn't exist
    match profile {
        "default" => "Rewrite the following speech transcription. Remove filler words. Fix punctuation and grammar. Preserve meaning.",
        "notes" => "Rewrite the following speech transcription into clear, concise notes. Remove filler words and fix grammar.",
        "email" => "Rewrite the following speech transcription into a clear, professional email. Fix all grammar and structural issues.",
        "code" => "Rewrite the following speech transcription maintaining technical terms exactly. Minimal rewriting, keep punctuation appropriate for code context.",
        "vim-prose" => "Rewrite the following speech transcription with perfect grammar and punctuation for a prose document. Remove all filler words.",
        _ => "Rewrite the following speech transcription. Remove filler words. Fix punctuation and grammar. Preserve meaning.",
    }.to_string()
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

    let file_appender = tracing_appender::rolling::daily(state_dir, "cleanup-layer.log");
    tracing_subscriber::fmt()
        .with_writer(file_appender)
        .with_ansi(false)
        .init();

    Ok(())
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

    if !cleaned.is_empty() && profile != "code" {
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
) -> Result<String> {
    let full_prompt = format!("{}\n\nText:\n{}", prompt, text);
    let timeout = Duration::from_millis(timeout_ms);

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
        _ => unreachable!(),
    };

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(full_prompt.as_bytes())?;
    }

    match child.wait_timeout(timeout)? {
        Some(status) => {
            if status.success() {
                let mut stdout = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    out.read_to_end(&mut stdout)?;
                }
                Ok(String::from_utf8_lossy(&stdout).trim().to_string())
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

fn main() -> Result<()> {
    // Suppress logging errors if setup fails so we don't break stdout pipelines
    let _ = setup_logging();

    let args = Args::parse();

    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let input = input.trim();

    if input.is_empty() {
        return Ok(());
    }

    let start = Instant::now();
    info!(input = %input, backend = ?args.backend, profile = %args.profile, "Received ASR input");

    let result = if args.backend == Backend::RuleBased {
        apply_rule_based_cleanup(input, &args.profile)
    } else {
        let prompt = load_prompt(&args.profile);
        match apply_llm_cleanup(input, &prompt, args.backend, &args.model, args.timeout_ms) {
            Ok(cleaned) => cleaned,
            Err(e) => {
                warn!(error = %e, "LLM cleanup failed or timed out. Falling back to rule-based.");
                apply_rule_based_cleanup(input, &args.profile)
            }
        }
    };

    let duration = start.elapsed();
    info!(output = %result, latency_ms = duration.as_millis(), "Finished processing");

    print!("{}", result);
    io::stdout().flush()?;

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
        // Code profile should NOT add period or capitalize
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
