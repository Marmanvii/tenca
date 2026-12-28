use super::capture::same_speech;
use super::*;

pub fn start_batch(
    base: String,
    remote_config: Option<RemoteConfig>,
    audio_path: PathBuf,
    session_id: String,
    echo_ranges: Vec<(f64, f64)>,
) -> Result<(Handle, Receiver<Line>)> {
    let cancel = Arc::new(AtomicBool::new(false));
    let (line_tx, line_rx) = mpsc::channel::<Line>();
    let handle = Handle {
        stop: Arc::new(AtomicBool::new(true)),
        cancel: cancel.clone(),
        level: Arc::new(AtomicU32::new(0)),
        system_level: Arc::new(AtomicU32::new(0)),
        heard_signal: Arc::new(AtomicBool::new(false)),
        done: Arc::new(AtomicBool::new(true)),
        pending: Arc::new(AtomicUsize::new(0)),
        inflight: Arc::new(AtomicUsize::new(0)),
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
        error: Arc::new(Mutex::new(None)),
    };
    let inflight = handle.inflight.clone();
    let error = handle.error.clone();
    thread::spawn(move || {
        match batch_lines(
            &audio_path,
            &base,
            remote_config.as_ref(),
            &session_id,
            &echo_ranges,
        ) {
            Ok(lines) => {
                for line in lines {
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    inflight.fetch_add(1, Ordering::SeqCst);
                    if line_tx.send(line).is_err() {
                        inflight.fetch_sub(1, Ordering::SeqCst);
                        break;
                    }
                }
            }
            Err(err) => {
                eprintln!("batch: {err:#}");
                let message = format!("{err}");
                if let Ok(mut error) = error.lock() {
                    *error = Some(message);
                }
            }
        }
    });
    Ok((handle, line_rx))
}

pub(super) fn batch_lines(
    audio_path: &Path,
    base: &str,
    remote_config: Option<&RemoteConfig>,
    session_id: &str,
    echo_ranges: &[(f64, f64)],
) -> Result<Vec<Line>> {
    let (mic, sys) = audio::read_stereo(audio_path)?;
    let mut lines = Vec::new();
    let mut speaker_ids: HashMap<usize, usize> = HashMap::new();
    let mut next_speaker = 1usize;
    for (channel, recording) in [(0usize, mic), (1usize, sys)] {
        if recording.samples.is_empty() {
            continue;
        }
        let wav = audio::wav_16k(&recording)?;
        let transcript = match remote_config {
            Some(settings) => remote::transcribe_rich(&wav, base, settings, channel == 1)?,
            None => bridge::transcribe_rich(
                &wav,
                base,
                Duration::from_secs(45 * 60),
                Some(session_id),
                channel == 1,
            )?,
        };
        let mut pieces = transcript.pieces;
        if pieces.is_empty() && !transcript.text.trim().is_empty() {
            pieces.push(bridge::Piece {
                start: 0.0,
                end: 0.0,
                speaker: None,
                text: transcript.text.trim().to_string(),
            });
        }
        for piece in pieces {
            let text = piece.text.trim();
            if text.is_empty() {
                continue;
            }
            let at = if piece.start.is_finite() {
                piece.start.max(0.0)
            } else {
                0.0
            };
            let end = if piece.end.is_finite() {
                piece.end.max(at)
            } else {
                at
            };
            if channel == 0
                && echo_ranges
                    .iter()
                    .any(|(start, stop)| at < stop + 0.25 && end > start - 0.25)
            {
                continue;
            }
            let speaker = if channel == 1 {
                piece.speaker.map(|raw| {
                    *speaker_ids.entry(raw).or_insert_with(|| {
                        let assigned = next_speaker;
                        next_speaker += 1;
                        assigned
                    })
                })
            } else {
                None
            };
            lines.push(Line {
                channel,
                at,
                speaker,
                text: text.to_string(),
            });
        }
    }
    let system: Vec<(f64, String)> = lines
        .iter()
        .filter(|line| line.channel == 1)
        .map(|line| (line.at, line.text.clone()))
        .collect();
    lines.retain(|line| {
        !(line.channel == 0
            && system
                .iter()
                .any(|(at, text)| (at - line.at).abs() < 4.0 && same_speech(text, &line.text)))
    });
    lines.sort_by(|left, right| {
        left.at
            .total_cmp(&right.at)
            .then(left.channel.cmp(&right.channel))
    });
    Ok(lines)
}
