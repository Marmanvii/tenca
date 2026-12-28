use super::*;
use crate::tr;

pub(super) fn parse_openai_transcript(json: &serde_json::Value) -> Transcript {
    let mut pieces = Vec::new();
    if let Some(segments) = json["segments"].as_array() {
        for segment in segments {
            let text = segment["text"].as_str().unwrap_or_default().trim();
            if text.is_empty() {
                continue;
            }
            pieces.push(Piece {
                start: segment["start"].as_f64().unwrap_or(0.0),
                end: segment["end"].as_f64().unwrap_or(0.0),
                speaker: segment["speaker"]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok()),
                text: text.to_string(),
            });
        }
    }
    let mut text = json["text"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() && !pieces.is_empty() {
        text = pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
    }
    if pieces.is_empty() && !text.is_empty() {
        pieces.push(Piece {
            start: 0.0,
            end: 0.0,
            speaker: None,
            text: text.clone(),
        });
    }
    Transcript { text, pieces }
}

pub(super) fn parse_deepgram_transcript(
    json: &serde_json::Value,
    diarize: bool,
) -> Result<Transcript> {
    let alternative = &json["results"]["channels"][0]["alternatives"][0];
    let text = alternative["transcript"]
        .as_str()
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr!("Deepgram returned a response without a transcript.")
            )
        })?
        .trim()
        .to_string();
    let mut pieces = Vec::new();
    if diarize {
        if let Some(words) = alternative["words"].as_array() {
            let mut group: Vec<&serde_json::Value> = Vec::new();
            let mut speaker: Option<usize> = None;
            let mut flush = |group: &mut Vec<&serde_json::Value>, speaker: Option<usize>| {
                if group.is_empty() {
                    return;
                }
                let text = deepgram_words_text(group);
                if !text.is_empty() {
                    let start = group[0]["start"].as_f64().unwrap_or(0.0);
                    let end = group[group.len() - 1]["end"].as_f64().unwrap_or(start);
                    pieces.push(Piece {
                        start,
                        end,
                        speaker,
                        text,
                    });
                }
                group.clear();
            };
            for word in words {
                let next_speaker = word["speaker"]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok());
                if !group.is_empty() && next_speaker != speaker {
                    flush(&mut group, speaker);
                }
                speaker = next_speaker;
                group.push(word);
            }
            flush(&mut group, speaker);
        }
    }
    if pieces.is_empty() && !text.is_empty() {
        pieces.push(Piece {
            start: 0.0,
            end: 0.0,
            speaker: None,
            text: text.clone(),
        });
    }
    Ok(Transcript { text, pieces })
}

pub(super) fn deepgram_words_text(words: &[&serde_json::Value]) -> String {
    let mut out = String::new();
    for word in words {
        let value = word["punctuated_word"]
            .as_str()
            .or_else(|| word["word"].as_str())
            .unwrap_or_default()
            .trim();
        if value.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(value);
        } else if value.starts_with([',', '.', '!', '?', ';', ':']) {
            out.push_str(value);
        } else {
            out.push(' ');
            out.push_str(value);
        }
    }
    out
}

pub(super) fn multipart_wav(wav: &[u8], fields: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{MULTIPART_BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "\r\n--{MULTIPART_BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("\r\n--{MULTIPART_BOUNDARY}--\r\n").as_bytes());
    body
}
