use anyhow::Result;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let (handle, lines) = tenca::stream::start(tenca::bridge::DEFAULT_BASE.to_string())?;
    println!("listening for 25 s; speak, or play something");
    let started = Instant::now();
    let mut tick = Instant::now();
    while started.elapsed() < Duration::from_secs(25) {
        if tick.elapsed() >= Duration::from_secs(1) {
            println!("level {:.3}", handle.level());
            tick = Instant::now();
        }
        if let Ok(line) = lines.recv_timeout(Duration::from_millis(250)) {
            let who = if line.channel == 0 { "You" } else { "Them" };
            println!("[{who} {:>5.1}s] {}", line.at, line.text);
        }
    }
    handle.stop();
    Ok(())
}
