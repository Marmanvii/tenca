use super::*;
use super::batch::*;
use super::capture::*;
use super::echo::*;
use super::gate::*;
use super::recorder::*;


fn tone(frames: usize, rate: u32) -> Vec<f32> {
    let per_frame = rate as usize * FRAME_MS as usize / 1000;
    (0..frames * per_frame)
        .map(|index| {
            let t = index as f32 / rate as f32;
            (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.4
        })
        .collect()
}

#[test]
fn a_phrase_becomes_one_segment() {
    let mut gate = Gate::new(0, 48_000);
    let mut segments = gate.push(&tone(20, 48_000));
    segments.extend(gate.push(&vec![0.0; 48_000 * 20 * 30 / 1000]));
    assert_eq!(segments.len(), 1);
    assert!(segments[0].samples.len() > 48_000 / 2);
}

#[test]
fn flush_emits_speech_without_trailing_silence() {
    let mut gate = Gate::new(0, 48_000);
    let mut segments = gate.push(&tone(15, 48_000));
    assert!(segments.is_empty());
    let segment = gate.flush().expect("partial speech should flush");
    assert!(segment.samples.len() > 48_000 / 3);
    assert!(gate.flush().is_none());
    segments.clear();
}

#[test]
fn handle_tracks_pending_and_inflight_work() {
    let handle = Handle {
        stop: Arc::new(AtomicBool::new(false)),
        cancel: Arc::new(AtomicBool::new(false)),
        level: Arc::new(AtomicU32::new(0)),
        system_level: Arc::new(AtomicU32::new(0)),
        heard_signal: Arc::new(AtomicBool::new(false)),
        done: Arc::new(AtomicBool::new(false)),
        pending: Arc::new(AtomicUsize::new(0)),
        inflight: Arc::new(AtomicUsize::new(0)),
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
        error: Arc::new(Mutex::new(None)),
    };
    assert!(!handle.has_work());
    handle.pending.fetch_add(1, Ordering::SeqCst);
    assert!(handle.has_work());
    handle.pending.fetch_sub(1, Ordering::SeqCst);
    handle.inflight.fetch_add(1, Ordering::SeqCst);
    assert!(handle.has_work());
    handle.line_consumed();
    assert!(!handle.has_work());
    handle.cancel();
    assert!(handle.cancel.load(Ordering::SeqCst));
}

#[test]
fn handle_reports_microphone_and_system_levels() {
    let handle = Handle {
        stop: Arc::new(AtomicBool::new(false)),
        cancel: Arc::new(AtomicBool::new(false)),
        level: Arc::new(AtomicU32::new(0)),
        system_level: Arc::new(AtomicU32::new(0)),
        heard_signal: Arc::new(AtomicBool::new(false)),
        done: Arc::new(AtomicBool::new(false)),
        pending: Arc::new(AtomicUsize::new(0)),
        inflight: Arc::new(AtomicUsize::new(0)),
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
        error: Arc::new(Mutex::new(None)),
    };
    assert_eq!(handle.level(), 0.0);
    assert_eq!(handle.system_level(), 0.0);
    handle.level.store(0.25f32.to_bits(), Ordering::Relaxed);
    handle
        .system_level
        .store(0.5f32.to_bits(), Ordering::Relaxed);
    assert_eq!(handle.level(), 0.25);
    assert_eq!(handle.system_level(), 0.5);
    handle
        .heard_signal
        .store(true, Ordering::Relaxed);
    assert!(handle.heard_signal());
}

#[test]
fn peak_reads_the_loudest_sample() {
    assert_eq!(peak(&[0.1, -0.4, 0.2]), 0.4);
    assert_eq!(peak(&[]), 0.0);
}

#[test]
fn silence_is_not_speech() {
    let mut gate = Gate::new(0, 48_000);
    let silence = vec![0.0; 48_000 * 20 * 30 / 1000];
    assert!(gate.push(&silence).is_empty());
}

#[test]
fn odd_rates_still_detect_speech() {
    let mut gate = Gate::new(0, 44_100);
    let mut segments = gate.push(&tone(20, 44_100));
    segments.extend(gate.push(&vec![0.0; 44_100 * 20 * 30 / 1000]));
    assert_eq!(segments.len(), 1);
}

#[test]
fn the_same_words_match_across_channels() {
    assert!(same_speech(
        "Punto 1. El presupuesto del trimestre.",
        "punto 1 el presupuesto del trimestre"
    ));
    assert!(!same_speech(
        "Punto 1. El presupuesto del trimestre.",
        "Contratar a dos ingenieros"
    ));
}

#[test]
fn capture_loop_keeps_recording_across_system_restart() {
    let path = std::env::temp_dir().join(format!("tenca-loop-{}.wav", std::process::id()));
    let recorder = Recorder::create(&path).unwrap();
    let mic_sink = Arc::new(Mutex::new(vec![0.0f32; 4800]));
    let mic_rate = Arc::new(Mutex::new(Some(48_000)));
    let (events_tx, events_rx) = mpsc::channel();
    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let system_level = Arc::new(AtomicU32::new(0));
    let pending = Arc::new(AtomicUsize::new(0));
    let first = crate::system::SampleSink::new();
    first.extend(&vec![0.0f32; 4800]);
    events_tx
        .send(SystemEvent::Ready {
            sink: first,
            rate: 48_000,
        })
        .unwrap();
    let ctx = CaptureLoop {
        stop: stop.clone(),
        level,
        system_level: system_level.clone(),
        heard_signal: Arc::new(AtomicBool::new(false)),
        done: done.clone(),
        pending,
        mic_sink: mic_sink.clone(),
        mic_rate: mic_rate.clone(),
        sys_events: events_rx,
        work_tx,
        recorder: Some(recorder),
        started: Instant::now(),
        streaming: true,
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
    };
    let handle = thread::spawn(move || run_capture_loop(ctx));
    thread::sleep(Duration::from_millis(70));
    events_tx.send(SystemEvent::Stopped).unwrap();
    thread::sleep(Duration::from_millis(70));
    let second = crate::system::SampleSink::new();
    second.extend(&vec![0.0f32; 441]);
    mic_sink.lock().unwrap().extend(vec![0.0f32; 480]);
    events_tx
        .send(SystemEvent::Ready {
            sink: second,
            rate: 44_100,
        })
        .unwrap();
    thread::sleep(Duration::from_millis(70));
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    assert!(done.load(Ordering::SeqCst));
    drop(work_rx);
    let reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().sample_rate, 16_000);
    assert_eq!(reader.spec().channels, 2);
    let frames = reader.into_samples::<i16>().count() / 2;
    assert!((frames as isize - 1760).abs() <= 4, "frames={frames}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn capture_loop_reports_system_peak() {
    let mic_sink = Arc::new(Mutex::new(vec![0.0f32; 4800]));
    let mic_rate = Arc::new(Mutex::new(Some(48_000)));
    let (events_tx, events_rx) = mpsc::channel();
    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let system_level = Arc::new(AtomicU32::new(0));
    let sink = crate::system::SampleSink::new();
    let feed = sink.clone();
    feed.extend(&vec![0.5f32; 4800]);
    events_tx
        .send(SystemEvent::Ready {
            sink,
            rate: 48_000,
        })
        .unwrap();
    let ctx = CaptureLoop {
        stop: stop.clone(),
        level,
        system_level: system_level.clone(),
        heard_signal: Arc::new(AtomicBool::new(false)),
        done: done.clone(),
        pending: Arc::new(AtomicUsize::new(0)),
        mic_sink,
        mic_rate,
        sys_events: events_rx,
        work_tx,
        recorder: None,
        started: Instant::now(),
        streaming: false,
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
    };
    let handle = thread::spawn(move || run_capture_loop(ctx));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut observed = 0.0f32;
    while Instant::now() < deadline {
        observed = f32::from_bits(system_level.load(Ordering::Relaxed));
        if observed > 0.4 {
            break;
        }
        feed.extend(&vec![0.5f32; 480]);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(observed > 0.4, "system peak={observed}");
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    assert!(done.load(Ordering::SeqCst));
    drop(work_rx);
}

#[test]
fn capture_loop_latches_microphone_signal() {
    let mic_sink = Arc::new(Mutex::new(vec![0.1f32; 4800]));
    let mic_rate = Arc::new(Mutex::new(Some(48_000)));
    let (events_tx, events_rx) = mpsc::channel();
    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let system_level = Arc::new(AtomicU32::new(0));
    let heard_signal = Arc::new(AtomicBool::new(false));
    let sink = crate::system::SampleSink::new();
    sink.extend(&vec![0.0f32; 4800]);
    events_tx
        .send(SystemEvent::Ready {
            sink,
            rate: 48_000,
        })
        .unwrap();
    let ctx = CaptureLoop {
        stop: stop.clone(),
        level,
        system_level,
        heard_signal: heard_signal.clone(),
        done: done.clone(),
        pending: Arc::new(AtomicUsize::new(0)),
        mic_sink,
        mic_rate,
        sys_events: events_rx,
        work_tx,
        recorder: None,
        started: Instant::now(),
        streaming: false,
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
    };
    let handle = thread::spawn(move || run_capture_loop(ctx));
    let deadline = Instant::now() + Duration::from_secs(2);
    while !heard_signal.load(Ordering::Relaxed) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(heard_signal.load(Ordering::Relaxed));
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    assert!(done.load(Ordering::SeqCst));
    drop(work_rx);
}

#[test]
fn gate_timestamps_follow_their_base() {
    let samples = tone(15, 48_000);
    let mut first = Gate::new_at(1, 48_000, 5.0);
    let _ = first.push(&samples);
    let first_segment = first.flush().expect("first segment");
    assert!((first_segment.at - 5.0).abs() < 0.05, "at={}", first_segment.at);
    let mut second = Gate::new_at(1, 48_000, 12.0);
    let _ = second.push(&samples);
    let second_segment = second.flush().expect("second segment");
    assert!(
        (second_segment.at - first_segment.at - 7.0).abs() < 0.01,
        "first={} second={}",
        first_segment.at,
        second_segment.at
    );
}

#[test]
fn gap_silence_matches_microphone_duration() {
    assert_eq!(gap_silence_count(480, 48_000, 48_000), 480);
    assert_eq!(gap_silence_count(480, 48_000, 44_100), 441);
    assert_eq!(gap_silence_count(0, 48_000, 48_000), 0);
}

#[test]
fn recorder_stays_aligned_across_gap_and_rate_change() {
    let path =
        std::env::temp_dir().join(format!("tenca-record-gap-{}.wav", std::process::id()));
    let mut recorder = Recorder::create(&path).unwrap();
    recorder.set_rates(48_000, 48_000);
    let mic = vec![0.5f32; 480];
    let sys = vec![0.25f32; 480];
    for _ in 0..10 {
        recorder.push(&mic, &sys).unwrap();
    }
    let zeros = vec![0.0f32; gap_silence_count(mic.len(), 48_000, 48_000)];
    for _ in 0..10 {
        recorder.push(&mic, &zeros).unwrap();
    }
    recorder.set_sys_rate(44_100);
    let sys_44 = vec![0.25f32; 441];
    for _ in 0..10 {
        recorder.push(&mic, &sys_44).unwrap();
    }
    recorder.finish().unwrap();

    let reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().sample_rate, 16_000);
    assert_eq!(reader.spec().channels, 2);
    let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
    let frames = samples.len() / 2;
    assert!(
        (frames as isize - 4800).abs() <= 2,
        "unexpected frames {frames}"
    );
    assert!((samples[0] - 16383).abs() <= 1);
    assert!((samples[1] - 8191).abs() <= 1);
    assert!((samples[3200] - 16383).abs() <= 1);
    assert!((samples[3201] - 0).abs() <= 1);
    assert!((samples[6400] - 16383).abs() <= 1);
    assert!((samples[6401] - 8191).abs() <= 1);
    let _ = std::fs::remove_file(&path);
}

fn speech_like(seconds: f64, rate: u32, offset: f32) -> Vec<f32> {
    let count = (seconds * rate as f64) as usize;
    (0..count)
        .map(|index| {
            let t = (index as f32 / rate as f32) + offset;
            let carrier = (2.0 * std::f32::consts::PI * 173.0 * t).sin()
                + 0.55 * (2.0 * std::f32::consts::PI * 311.0 * t + 0.7).sin()
                + 0.3 * (2.0 * std::f32::consts::PI * 523.0 * t + 1.1).sin();
            let envelope = 0.35 + 0.65 * (2.0 * std::f32::consts::PI * 2.3 * t).sin().abs();
            (carrier * envelope * 0.22) as f32
        })
        .collect()
}

#[test]
fn speaker_echo_is_recognized_in_the_microphone_channel() {
    let rate = 48_000;
    let system = speech_like(9.0, rate, 0.0);
    let mut history = EchoHistory::new();
    history.append(0.0, &system, rate);

    let at = 5.0f64;
    let delay = 0.18f64;
    let seconds = 2.5;
    let start = ((at - delay).max(0.0) * rate as f64) as usize;
    let count = (seconds * rate as f64) as usize;
    let mic: Vec<f32> = system[start..start + count]
        .iter()
        .map(|sample| sample * 0.35 + 0.002)
        .collect();
    let echo = Segment {
        channel: 0,
        at,
        samples: mic,
        rate,
    };
    assert!(looks_like_echo(&echo, &history));

    let user: Vec<f32> = {
        let mut state = 0x1234_5678u32;
        let mut smooth = 0.0f32;
        (0..segment_samples(seconds, rate))
            .map(|index| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let noise = (state as f32 / u32::MAX as f32) - 0.5;
                smooth = 0.9 * smooth + 0.1 * noise;
                let envelope = 0.35
                    + 0.65
                        * (2.0 * std::f32::consts::PI * 1.7 * index as f32 / rate as f32)
                            .sin()
                            .abs();
                smooth * envelope * 0.6
            })
            .collect()
    };
    let spoken = Segment {
        channel: 0,
        at,
        samples: user,
        rate,
    };
    assert!(!looks_like_echo(&spoken, &history));
}

fn segment_samples(seconds: f64, rate: u32) -> usize {
    (seconds * rate as f64) as usize
}

#[test]
fn batch_lines_split_channels_filter_echo_and_map_speakers() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let path = std::env::temp_dir().join(format!("tenca-batch-{}.wav", std::process::id()));
    let mut writer = hound::WavWriter::create(
        &path,
        hound::WavSpec {
            channels: 2,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..16_000 {
        writer.write_sample(0i16).unwrap();
        writer.write_sample(0i16).unwrap();
    }
    writer.finalize().unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mic = r#"{"text":"user speaks remote echo We should ship","segments":[
        {"start":0.2,"end":1.0,"text":"user speaks"},
        {"start":2.0,"end":3.0,"text":"remote echo"},
        {"start":4.0,"end":5.0,"text":"We should ship"}
    ]}"#;
    let system = r#"{"text":"remote echo We should ship","segments":[
        {"start":1.0,"end":3.0,"text":"remote echo","speaker":2},
        {"start":4.0,"end":5.0,"text":"We should ship","speaker":0}
    ]}"#;
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for response in [mic, system] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..n]);
                if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                    let length: usize = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse().ok())
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            bodies.push(request.clone());
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response.len(),
                response
            )
            .unwrap();
        }
        bodies
    });
    let base = format!("http://{addr}/v1");
    let lines = batch_lines(&path, &base, None, "meeting-1", &[(1.8, 3.1)]).unwrap();
    let bodies = server.join().unwrap();
    assert!(String::from_utf8_lossy(&bodies[0]).contains("name=\"diarize\"\r\n\r\n0"));
    assert!(String::from_utf8_lossy(&bodies[1]).contains("name=\"diarize\"\r\n\r\n1"));
    assert!(String::from_utf8_lossy(&bodies[1]).contains("name=\"session\"\r\n\r\nmeeting-1"));
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0].channel, 0);
    assert_eq!(lines[0].text, "user speaks");
    assert_eq!(lines[1].channel, 1);
    assert_eq!(lines[1].text, "remote echo");
    assert_eq!(lines[1].speaker, Some(1));
    assert_eq!(lines[2].speaker, Some(2));
    assert_eq!(lines[2].text, "We should ship");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recorder_writes_stereo_16k_wav() {
    let path = std::env::temp_dir().join(format!("tenca-record-{}.wav", std::process::id()));
    let mut recorder = Recorder::create(&path).unwrap();
    recorder.set_rates(48_000, 48_000);
    let mic = vec![0.5f32; 960];
    let sys = vec![0.25f32; 960];
    for _ in 0..10 {
        recorder.push(&mic, &sys).unwrap();
    }
    recorder.finish().unwrap();
    let reader = hound::WavReader::open(&path).unwrap();
    let spec = reader.spec();
    assert_eq!(spec.channels, 2);
    assert_eq!(spec.sample_rate, 16_000);
    assert_eq!(spec.bits_per_sample, 16);
    assert_eq!(reader.duration(), 3200);
    let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
    assert_eq!(samples.len(), 6400);
    for frame in samples.chunks(2) {
        assert!((frame[0] - 16383).abs() <= 1);
        assert!((frame[1] - 8191).abs() <= 1);
    }
    let _ = std::fs::remove_file(&path);
}
