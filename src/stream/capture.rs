use super::*;
use super::echo::*;
use super::gate::Gate;
use super::recorder::Recorder;

pub(super) enum SystemEvent {
    Ready { sink: system::SampleSink, rate: u32 },
    Stopped,
}

pub(super) fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |peak, sample| peak.max(sample.abs()))
}

pub(super) fn gap_silence_count(mic_samples: usize, mic_rate: u32, sys_rate: u32) -> usize {
    if mic_samples == 0 || mic_rate == 0 {
        return 0;
    }
    (mic_samples as f64 * sys_rate as f64 / mic_rate as f64).round() as usize
}

pub(super) struct CaptureLoop {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) level: Arc<AtomicU32>,
    pub(super) system_level: Arc<AtomicU32>,
    pub(super) heard_signal: Arc<AtomicBool>,
    pub(super) done: Arc<AtomicBool>,
    pub(super) pending: Arc<AtomicUsize>,
    pub(super) mic_sink: Arc<Mutex<Vec<f32>>>,
    pub(super) mic_rate: Arc<Mutex<Option<u32>>>,
    pub(super) sys_events: Receiver<SystemEvent>,
    pub(super) work_tx: mpsc::SyncSender<Segment>,
    pub(super) recorder: Option<Recorder>,
    pub(super) started: Instant,
    pub(super) streaming: bool,
    pub(super) echo_ranges: Arc<Mutex<Vec<(f64, f64)>>>,
}

pub(super) fn run_capture_loop(ctx: CaptureLoop) {
    let CaptureLoop {
        stop,
        level,
        system_level,
        heard_signal,
        done,
        pending,
        mic_sink,
        mic_rate,
        sys_events,
        work_tx,
        recorder,
        started,
        streaming,
        echo_ranges,
    } = ctx;

    let mut initialized = false;
    let mut mic_gate: Option<Gate> = None;
    let mut sys_gate: Option<Gate> = None;
    let mut sys_sink: Option<system::SampleSink> = None;
    let mut sys_rate: Option<u32> = None;
    let mut mic_rate_value: Option<u32> = None;
    let mut recorder = recorder;
    let mut echo_history = EchoHistory::new();
    loop {
        let stopping = stop.load(Ordering::SeqCst);
        if mic_rate_value.is_none() {
            mic_rate_value = *mic_rate.lock().unwrap();
        }

        while let Ok(event) = sys_events.try_recv() {
            match event {
                SystemEvent::Stopped => {
                    let mut tail_segments = Vec::new();
                    let mut tail_for_recorder = Vec::new();
                    if let (Some(gate), Some(sink)) =
                        (sys_gate.as_mut(), sys_sink.as_ref())
                    {
                        let tail = sink.take();
                        if !tail.is_empty() {
                            tail_segments = gate.push(&tail);
                            tail_for_recorder = tail;
                        }
                    }
                    if let Some(gate) = sys_gate.as_mut() {
                        if let Some(segment) = gate.flush() {
                            tail_segments.push(segment);
                        }
                    }
                    if streaming {
                        for segment in tail_segments {
                            enqueue(&work_tx, &pending, segment);
                        }
                    }
                    if initialized {
                        if let Some(recorder) = recorder.as_mut() {
                            if !tail_for_recorder.is_empty() {
                                if let Err(err) =
                                    recorder.push(&[], &tail_for_recorder)
                                {
                                    eprintln!("audio: {err:#}");
                                }
                            }
                            if let Err(err) = recorder.flush_pending() {
                                eprintln!("audio: {err:#}");
                            }
                        }
                    }
                    system_level.store(0.0f32.to_bits(), Ordering::Relaxed);
                    sys_gate = None;
                    sys_sink = None;
                }
                SystemEvent::Ready { sink, rate } => {
                    if let Some(gate) = sys_gate.as_mut() {
                        if let Some(segment) = gate.flush() {
                            if streaming {
                                enqueue(&work_tx, &pending, segment);
                            }
                        }
                    }
                    sys_sink = Some(sink);
                    sys_rate = Some(rate);
                    if initialized {
                        let base = started.elapsed().as_secs_f64();
                        sys_gate = Some(Gate::new_at(1, rate, base));
                        if let Some(recorder) = recorder.as_mut() {
                            if let Err(err) = recorder.flush_pending() {
                                eprintln!("audio: {err:#}");
                            }
                            recorder.set_sys_rate(rate);
                        }
                    } else {
                        sys_gate = None;
                    }
                }
            }
        }

        if !initialized {
            if let (Some(mic), Some(sys)) = (mic_rate_value, sys_rate) {
                if sys_sink.is_some() {
                    let base = started.elapsed().as_secs_f64();
                    mic_gate = Some(Gate::new_at(0, mic, base));
                    sys_gate = Some(Gate::new_at(1, sys, base));
                    if let Some(recorder) = recorder.as_mut() {
                        recorder.set_rates(mic, sys);
                    }
                    initialized = true;
                }
            }
        }

        if initialized {
            let mic_chunk = std::mem::take(&mut *mic_sink.lock().unwrap());
            let mic_peak = peak(&mic_chunk);
            level.store(mic_peak.to_bits(), Ordering::Relaxed);
            if mic_peak >= MIC_SIGNAL_THRESHOLD {
                heard_signal.store(true, Ordering::Relaxed);
            }
            let mine = mic_gate.as_mut().expect("mic gate");
            let mut mic_segments = mine.push(&mic_chunk);
            let mut sys_segments = Vec::new();
            let mut sys_chunk = Vec::new();
            let mut system_peak = 0.0f32;
            if let (Some(gate), Some(sink)) = (sys_gate.as_mut(), sys_sink.as_ref()) {
                sys_chunk = sink.take();
                system_peak = peak(&sys_chunk);
                let chunk_start = gate.base + gate.seen as f64 / gate.rate as f64;
                sys_segments = gate.push(&sys_chunk);
                if let Some(rate) = sys_rate {
                    echo_history.append(chunk_start, &sys_chunk, rate);
                }
            } else if let (Some(mic), Some(sys)) = (mic_rate_value, sys_rate) {
                // Keep the recorder on the microphone clock while the
                // system stream restarts.
                let count = gap_silence_count(mic_chunk.len(), mic, sys);
                sys_chunk = vec![0.0; count];
            }
            system_level.store(system_peak.to_bits(), Ordering::Relaxed);
            if stopping {
                if let Some(segment) = mine.flush() {
                    mic_segments.push(segment);
                }
                if let Some(segment) = sys_gate.as_mut().and_then(|gate| gate.flush())
                {
                    sys_segments.push(segment);
                }
            }
            for segment in mic_segments {
                if looks_like_echo(&segment, &echo_history) {
                    let end = segment.at
                        + segment.samples.len() as f64 / segment.rate as f64;
                    if let Ok(mut ranges) = echo_ranges.lock() {
                        ranges.push((segment.at, end));
                    }
                    continue;
                }
                if streaming {
                    enqueue(&work_tx, &pending, segment);
                }
            }
            if streaming {
                for segment in sys_segments {
                    enqueue(&work_tx, &pending, segment);
                }
            }
            if let Some(recorder) = recorder.as_mut() {
                if let Err(err) = recorder.push(&mic_chunk, &sys_chunk) {
                    eprintln!("audio: {err:#}");
                }
            }
        }
        if stopping {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    if let Some(recorder) = recorder {
        if let Err(err) = recorder.finish() {
            eprintln!("audio: {err:#}");
        }
    }
    done.store(true, Ordering::SeqCst);}

pub(super) fn run_system_capture(stop: Arc<AtomicBool>, events: Sender<SystemEvent>) {
    let mut stream: Option<system::Stream> = None;
    let mut retry_at = Instant::now();
    let mut next_poll = Instant::now();
    let mut last_error = String::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            if let Some(stream) = stream.take() {
                stream.stop();
            }
            break;
        }
        if stream.is_none() {
            if Instant::now() >= retry_at {
                let sink = system::SampleSink::new();
                match system::start(sink.clone()) {
                    Ok(opened) => {
                        if stop.load(Ordering::SeqCst) {
                            opened.stop();
                            break;
                        }
                        last_error.clear();
                        let rate = opened.rate;
                        stream = Some(opened);
                        next_poll = Instant::now() + Duration::from_millis(250);
                        if events.send(SystemEvent::Ready { sink, rate }).is_err() {
                            if let Some(stream) = stream.take() {
                                stream.stop();
                            }
                            break;
                        }
                    }
                    Err(err) => {
                        let message = format!("{err:#}");
                        if message != last_error {
                            eprintln!("system audio: {message}");
                            last_error = message;
                        }
                        retry_at = Instant::now() + Duration::from_secs(1);
                    }
                }
            }
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        thread::sleep(Duration::from_millis(50));
        if stop.load(Ordering::SeqCst) {
            if let Some(stream) = stream.take() {
                stream.stop();
            }
            break;
        }
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + Duration::from_millis(250);
            let stale = stream.as_mut().is_some_and(|active| active.is_stale());
            if stale {
                if let Some(stream) = stream.take() {
                    stream.stop();
                }
                retry_at = Instant::now();
                if events.send(SystemEvent::Stopped).is_err() {
                    break;
                }
            }
        }
    }
}

pub(super) fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    words.sort();
    words.dedup();
    words
}

pub(super) fn same_speech(a: &str, b: &str) -> bool {
    let left = words(a);
    let right = words(b);
    if left.is_empty() || right.is_empty() {
        return false;
    }
    let shared = left.iter().filter(|word| right.contains(word)).count();
    let union = left.len() + right.len() - shared;
    shared as f32 / union as f32 > 0.6
}

pub(super) fn enqueue(work_tx: &mpsc::SyncSender<Segment>, pending: &AtomicUsize, segment: Segment) {
    pending.fetch_add(1, Ordering::SeqCst);
    if work_tx.send(segment).is_err() {
        pending.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn send_line(
    line: Line,
    emitted: &mut Vec<(usize, f64, String)>,
    tx: &Sender<Line>,
    inflight: &AtomicUsize,
) {
    let echo = emitted.iter().any(|(channel, at, text)| {
        *channel != line.channel && (at - line.at).abs() < 4.0 && same_speech(text, &line.text)
    });
    if !echo {
        emitted.push((line.channel, line.at, line.text.clone()));
        if emitted.len() > 8 {
            emitted.remove(0);
        }
        inflight.fetch_add(1, Ordering::SeqCst);
        if tx.send(line).is_err() {
            inflight.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
