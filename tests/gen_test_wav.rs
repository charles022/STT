use std::fs::File;
use std::io::Cursor;

fn main() {
    // Generate a 1-second silence WAV file at 16kHz mono
    let sample_rate = 16000;
    let num_samples = sample_rate; // 1 second

    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };

    let output_path = "tests/test_silence.wav";
    let mut writer = hound::WavWriter::create(output_path, spec)
        .expect("Failed to create WAV file");

    // Write silence (zeros)
    for _ in 0..num_samples {
        writer.write_sample(0.0f32).expect("Failed to write sample");
    }

    writer.finalize().expect("Failed to finalize WAV file");
    println!("Generated {} with {} samples", output_path, num_samples);
}
