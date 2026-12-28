use super::capture::{run_capture_loop, run_system_capture, send_line, CaptureLoop, SystemEvent};
use super::recorder::Recorder;
use super::*;

pub fn start(base: String) -> Result<(Handle, Receiver<Line>)> {
    start_with_audio(base, None, None, String::new(), true)
}

pub fn start_with_audio(
    base: String,
    remote_config: Option<RemoteConfig>,
    audio_path: Option<PathBuf>,
    session_id: String,
    streaming: bool,
) -> Result<(Handle, Receiver<Line>)> {
    let echo_ranges = Arc::new(Mutex::new(Vec::<(f64, f64)>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let system_level = Arc::new(AtomicU32::new(0));
    let heard_signal = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let pending = Arc::new(AtomicUsize::new(0));
    let inflight = Arc::new(AtomicUsize::new(0));
    let mic_sink: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let mic_rate = Arc::new(Mutex::new(None::<u32>));
    let recorder = match audio_path {
        Some(path) => Some(Recorder::create(&path)?),
        None => None,
    };

    {
        let sink = mic_sink.clone();
        let stop = stop.clone();
        let rate = mic_rate.clone();
        thread::spawn(move || match audio::open_mic(sink) {
            Ok((mic, captured_rate)) => {
                *rate.lock().unwrap() = Some(captured_rate);
                if mic.play().is_err() {
                    return;
                }
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(100));
                }
                drop(mic);
            }
            Err(err) => eprintln!("mic: {err:#}"),
        });
    }

    let (sys_events_tx, sys_events_rx) = mpsc::channel::<SystemEvent>();
    {
        let stop = stop.clone();
        thread::spawn(move || run_system_capture(stop, sys_events_tx));
    }

    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let (line_tx, line_rx) = mpsc::channel::<Line>();

    let started = Instant::now();
    {
        let ctx = CaptureLoop {
            stop: stop.clone(),
            level: level.clone(),
            system_level: system_level.clone(),
            heard_signal: heard_signal.clone(),
            done: done.clone(),
            pending: pending.clone(),
            mic_sink: mic_sink.clone(),
            mic_rate: mic_rate.clone(),
            sys_events: sys_events_rx,
            work_tx,
            recorder,
            started,
            streaming,
            echo_ranges: echo_ranges.clone(),
        };
        thread::spawn(move || run_capture_loop(ctx));
    }

    if streaming {
        let cancel = cancel.clone();
        let pending = pending.clone();
        let inflight = inflight.clone();
        thread::spawn(move || {
            let mut held: Option<(Line, Instant)> = None;
            let mut emitted: Vec<(usize, f64, String)> = Vec::new();
            let mut speaker_ids: HashMap<usize, usize> = HashMap::new();
            let mut next_speaker = 1usize;
            loop {
                if cancel.load(Ordering::SeqCst) {
                    if let Some((line, _)) = held.take() {
                        send_line(line, &mut emitted, &line_tx, &inflight);
                        pending.fetch_sub(1, Ordering::SeqCst);
                    }
                    break;
                }
                match work_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(segment) => {
                        let seconds = segment.samples.len() as f32 / segment.rate as f32;
                        let rms = (segment.samples.iter().map(|s| s * s).sum::<f32>()
                            / segment.samples.len().max(1) as f32)
                            .sqrt();
                        if seconds < 0.3 || rms < 0.005 {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        }
                        let recording = audio::Recording {
                            samples: segment.samples,
                            rate: segment.rate,
                        };
                        let Ok(wav) = audio::wav_16k(&recording) else {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        };
                        let result: Result<Vec<(Option<usize>, f64, String)>> =
                            if segment.channel == 1 && remote_config.is_none() {
                                bridge::transcribe_rich(
                                    &wav,
                                    &base,
                                    Duration::from_secs(300),
                                    Some(session_id.as_str()),
                                    true,
                                )
                                .map(|transcript| {
                                    if transcript
                                        .pieces
                                        .iter()
                                        .any(|piece| piece.speaker.is_some())
                                    {
                                        transcript
                                            .pieces
                                            .into_iter()
                                            .filter_map(|piece| {
                                                let text = piece.text.trim().to_string();
                                                if text.is_empty() {
                                                    return None;
                                                }
                                                let start = if piece.start.is_finite() {
                                                    piece.start.max(0.0)
                                                } else {
                                                    0.0
                                                };
                                                Some((piece.speaker, segment.at + start, text))
                                            })
                                            .collect()
                                    } else if transcript.text.trim().is_empty() {
                                        Vec::new()
                                    } else {
                                        vec![(None, segment.at, transcript.text.trim().to_string())]
                                    }
                                })
                            } else {
                                let text = match &remote_config {
                                    Some(settings) => remote::transcribe(&wav, &base, settings),
                                    None => bridge::transcribe(&wav, &base),
                                };
                                text.map(|text| {
                                    if text.trim().is_empty() {
                                        Vec::new()
                                    } else {
                                        vec![(None, segment.at, text.trim().to_string())]
                                    }
                                })
                            };
                        if cancel.load(Ordering::SeqCst) {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            if let Some((line, _)) = held.take() {
                                send_line(line, &mut emitted, &line_tx, &inflight);
                                pending.fetch_sub(1, Ordering::SeqCst);
                            }
                            break;
                        }
                        match result {
                            Ok(pieces) if !pieces.is_empty() => {
                                if segment.channel == 1 {
                                    for (raw_speaker, at, text) in pieces {
                                        let speaker = raw_speaker.map(|raw| {
                                            *speaker_ids.entry(raw).or_insert_with(|| {
                                                let assigned = next_speaker;
                                                next_speaker += 1;
                                                assigned
                                            })
                                        });
                                        let line = Line {
                                            channel: 1,
                                            at,
                                            speaker,
                                            text,
                                        };
                                        send_line(line, &mut emitted, &line_tx, &inflight);
                                    }
                                    pending.fetch_sub(1, Ordering::SeqCst);
                                } else {
                                    let (_, _, text) = pieces.into_iter().next().unwrap();
                                    if let Some((old, _)) = held.take() {
                                        send_line(old, &mut emitted, &line_tx, &inflight);
                                        pending.fetch_sub(1, Ordering::SeqCst);
                                    }
                                    held = Some((
                                        Line {
                                            channel: 0,
                                            at: segment.at,
                                            speaker: None,
                                            text,
                                        },
                                        Instant::now(),
                                    ));
                                }
                            }
                            Ok(_) => {
                                pending.fetch_sub(1, Ordering::SeqCst);
                            }
                            Err(err) => {
                                pending.fetch_sub(1, Ordering::SeqCst);
                                eprintln!("bridge: {err:#}");
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        if let Some((line, _)) = held.take() {
                            send_line(line, &mut emitted, &line_tx, &inflight);
                            pending.fetch_sub(1, Ordering::SeqCst);
                        }
                        break;
                    }
                }

                let held_due = held
                    .as_ref()
                    .map(|(_, seen)| seen.elapsed() >= Duration::from_millis(2000))
                    .unwrap_or(false);
                if held_due {
                    let (line, _) = held.take().unwrap();
                    send_line(line, &mut emitted, &line_tx, &inflight);
                    pending.fetch_sub(1, Ordering::SeqCst);
                }
            }
        });
    } else {
        drop(work_rx);
        drop(line_tx);
    }

    Ok((
        Handle {
            stop,
            cancel,
            level,
            system_level,
            heard_signal,
            done,
            pending,
            inflight,
            echo_ranges,
            error: Arc::new(Mutex::new(None)),
        },
        line_rx,
    ))
}
