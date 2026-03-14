use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::time::Instant;
use tabled::{Table, Tabled};

#[derive(Parser, Debug)]
#[command(author, version, about = "Benchmark tool for Linux Dictation System", long_about = None)]
struct Args {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Benchmark the cleanup layer specifically
    Cleanup {
        /// Backend to test
        #[arg(short, long, default_value = "rule-based")]
        backend: String,

        /// Profile to test
        #[arg(short, long, default_value = "default")]
        profile: String,
    },
    /// Benchmark an ASR engine directly
    Asr {
        /// Engine to test (e.g. parakeet, moonshine, whisper)
        #[arg(short, long)]
        engine: String,

        /// Absolute path to an audio file for testing
        #[arg(short, long)]
        audio_file: String,
    },
    /// Interactive pipeline benchmark (for measuring E2E latency with your dictation tool)
    Interactive,
}

#[derive(Tabled)]
struct CleanupResult {
    phrase_id: usize,
    raw_input: String,
    cleaned_output: String,
    expected_output: String,
    latency_ms: u128,
    accuracy_percent: f64,
}

#[derive(Tabled)]
struct AsrResult {
    engine: String,
    audio_file: String,
    latency_ms: u128,
    transcribed: String,
}

fn calculate_accuracy(expected: &str, actual: &str) -> f64 {
    let dist = strsim::levenshtein(&expected.to_lowercase(), &actual.to_lowercase());
    let max_len = std::cmp::max(expected.len(), actual.len()) as f64;
    if max_len == 0.0 {
        return 100.0;
    }
    ((max_len - dist as f64) / max_len) * 100.0
}

fn run_cleanup_benchmark(backend: &str, profile: &str) -> Result<()> {
    // Assuming cleanup-layer is installed in PATH
    let bin_path = "cleanup-layer";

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
    println!("Backend: {}, Profile: {}", backend, profile);
    println!("--------------------------------------------------");

    let mut results = Vec::new();
    let mut latencies = Vec::new();

    for (i, (raw, expected)) in test_cases.iter().enumerate() {
        let start = Instant::now();

        let mut child = Command::new(bin_path)
            .arg("--backend")
            .arg(backend)
            .arg("--profile")
            .arg(profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context(
                "Failed to spawn cleanup process. Ensure `cleanup-layer` is installed in PATH.",
            )?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(raw.as_bytes())?;
        }

        let output = child.wait_with_output()?;
        let duration = start.elapsed();

        if !output.status.success() {
            eprintln!(
                "Error processing phrase {}: {}",
                i,
                String::from_utf8_lossy(&output.stderr)
            );
            continue;
        }

        let cleaned = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let accuracy = calculate_accuracy(expected, &cleaned);

        latencies.push(duration.as_millis());
        results.push(CleanupResult {
            phrase_id: i + 1,
            raw_input: raw.to_string(),
            cleaned_output: cleaned,
            expected_output: expected.to_string(),
            latency_ms: duration.as_millis(),
            accuracy_percent: accuracy,
        });
    }

    let table = Table::new(&results);
    println!("{}", table);

    latencies.sort();
    let median = latencies[latencies.len() / 2];
    let p95 = latencies[(latencies.len() as f64 * 0.95) as usize];

    let avg_accuracy: f64 =
        results.iter().map(|r| r.accuracy_percent).sum::<f64>() / results.len() as f64;

    println!("\nSummary:");
    println!("Median Cleanup Overhead: {} ms", median);
    println!("p95 Cleanup Overhead: {} ms", p95);
    println!("Average Accuracy: {:.2}%", avg_accuracy);

    Ok(())
}

fn run_asr_benchmark(engine: &str, audio_file: &str) -> Result<()> {
    // Note: Assuming `voxtype` provides an offline CLI testing capability for engines
    // e.g., `voxtype transcribe --engine parakeet audio.wav`
    // If not, we will mock the command for the user to replace with actual ASR calling logic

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
        .context("Failed to run voxtype. Ensure it's installed and supports the `transcribe` subcommand.")?;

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

    let table = Table::new(result);
    println!("{}", table);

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
    println!("1. Start your dictation tool (e.g., Voxtype).");
    println!("2. For each phrase, press Enter when you RELEASE the hotkey to start the timer.");
    println!("3. Dictate the phrase exactly as shown.");
    println!("4. The tool will type it into the console. Press Enter when it finishes.");
    println!("--------------------------------------------------");

    for (i, expected) in test_phrases.iter().enumerate() {
        println!("\nPhrase {}: {}", i + 1, expected);
        println!("Press Enter when you RELEASE the dictation hotkey...");
        let mut _discard = String::new();
        io::stdin().read_line(&mut _discard)?;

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
        Commands::Cleanup { backend, profile } => {
            run_cleanup_benchmark(&backend, &profile)?;
        }
        Commands::Asr { engine, audio_file } => {
            run_asr_benchmark(&engine, &audio_file)?;
        }
        Commands::Interactive => {
            run_interactive_benchmark()?;
        }
    }

    Ok(())
}
