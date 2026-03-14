use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::time::sleep;

#[tokio::test]
async fn test_stt_server_with_silence_wav() {
    // Use a unique socket path for this test
    let test_socket = format!("/tmp/stt-server-test-{}.sock", std::process::id());

    // Read the test silence WAV file
    let test_wav_path = "tests/test_silence.wav";
    if !PathBuf::from(test_wav_path).exists() {
        // Generate it if it doesn't exist
        println!("Generating test WAV file...");
        generate_test_wav(test_wav_path);
    }

    let audio_bytes = fs::read(test_wav_path).expect("Failed to read test WAV file");
    println!("Test WAV file size: {} bytes", audio_bytes.len());

    // Start stt-server in background
    let mut server = Command::new("cargo")
        .args(&["run", "--package", "stt-server", "--"])
        .arg("--socket")
        .arg(&test_socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("Failed to start stt-server");

    wait_for_socket(&test_socket, &mut server).await;

    // Test transcription request
    let result = test_transcription(&test_socket, &audio_bytes, "whisper").await;

    // Cleanup: kill the server
    let _ = server.kill();

    // Remove the socket file if it exists
    if PathBuf::from(&test_socket).exists() {
        let _ = fs::remove_file(&test_socket);
    }

    // Verify the result is not a mock response (mock would contain "Mocked" or "Fallback")
    assert!(!result.contains("Mocked"), "Got mock response: {}", result);
    assert!(
        !result.contains("Fallback"),
        "Got fallback response: {}",
        result
    );
    assert!(!result.is_empty(), "Got empty response");
    println!("✓ stt-server successfully transcribed test WAV: {}", result);
}

async fn wait_for_socket(socket_path: &str, server: &mut std::process::Child) {
    for _ in 0..50 {
        if PathBuf::from(socket_path).exists() {
            return;
        }

        if let Ok(Some(status)) = server.try_wait() {
            panic!("stt-server exited before creating socket: {}", status);
        }

        sleep(Duration::from_millis(100)).await;
    }

    panic!("Timed out waiting for stt-server socket: {}", socket_path);
}

async fn test_transcription(socket_path: &str, audio_bytes: &[u8], engine: &str) -> String {
    // Connect to stt-server
    let mut stream = UnixStream::connect(socket_path)
        .await
        .expect("Failed to connect to stt-server socket");

    // Create JSON request
    let request = format!(
        r#"{{"engine":"{}","audio_size":{}}}"#,
        engine,
        audio_bytes.len()
    );
    let json_bytes = request.as_bytes();

    // Send length prefix (4 bytes, little-endian u32)
    let len_bytes = (json_bytes.len() as u32).to_le_bytes();
    stream
        .write_all(&len_bytes)
        .await
        .expect("Failed to write length");
    stream
        .write_all(json_bytes)
        .await
        .expect("Failed to write JSON");
    stream
        .write_all(audio_bytes)
        .await
        .expect("Failed to write audio");

    // Read response
    let mut res_len_bytes = [0u8; 4];
    stream
        .read_exact(&mut res_len_bytes)
        .await
        .expect("Failed to read response length");
    let res_len = u32::from_le_bytes(res_len_bytes) as usize;

    let mut res_json_bytes = vec![0u8; res_len];
    stream
        .read_exact(&mut res_json_bytes)
        .await
        .expect("Failed to read response JSON");

    let response_str = String::from_utf8_lossy(&res_json_bytes);

    // Extract text from JSON response
    if let Some(start) = response_str.find(r#""text":""#) {
        let text_start = start + r#""text":""#.len();
        if let Some(end) = response_str[text_start..].find('"') {
            return response_str[text_start..text_start + end].to_string();
        }
    }

    String::new()
}

fn generate_test_wav(path: &str) {
    use std::io::Cursor;

    let sample_rate = 16000u32;
    let duration = 1; // seconds
    let num_samples = sample_rate * duration;

    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };

    let mut output = Vec::new();
    {
        let cursor = Cursor::new(&mut output);
        let mut writer = hound::WavWriter::new(cursor, spec).expect("Failed to create WAV writer");

        for _ in 0..num_samples {
            writer.write_sample(0.0f32).expect("Failed to write sample");
        }

        writer.finalize().expect("Failed to finalize WAV");
    }

    fs::write(path, output).expect("Failed to write WAV file");
    println!("Generated test WAV: {}", path);
}
