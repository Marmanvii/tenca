use anyhow::Result;

fn main() -> Result<()> {
    println!("recording 10 s of system audio…");
    let capture = tenca::system::record(10.0)?;
    println!(
        "captured {} samples at {} Hz ({:.1} s)",
        capture.samples.len(),
        capture.rate,
        capture.samples.len() as f32 / capture.rate as f32
    );
    let recording = tenca::audio::Recording {
        samples: capture.samples,
        rate: capture.rate,
    };
    let wav = tenca::audio::wav_16k(&recording)?;
    println!("wav: {} KB, posting to the bridge…", wav.len() / 1024);
    let text = tenca::bridge::transcribe(&wav, tenca::bridge::DEFAULT_BASE)?;
    println!("--- transcript ---\n{text}");
    Ok(())
}
