use super::*;

/// Whether each model has a complete checkpoint in the native backend cache.
/// Used by the Settings list to enable Download or Delete.
pub fn cached_model_ids(models: &[String]) -> HashMap<String, bool> {
    models
        .iter()
        .map(|model| (model.clone(), model_is_cached(model)))
        .collect()
}

pub fn model_is_cached(model: &str) -> bool {
    if let Some(entry) = stt_bridge::tinyasr::entry(model) {
        return stt_bridge::tinyasr::is_cached(&entry);
    }
    if let Some(entry) = stt_bridge::rust_asr::entry(model) {
        return stt_bridge::rust_asr::is_cached(&entry);
    }
    false
}

pub(super) fn append_line(path: &Path, value: &str) {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    if existing.lines().any(|line| line == value) {
        return;
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(value);
    text.push('\n');
    let _ = std::fs::write(path, text);
}

pub(super) fn remove_line(path: &Path, value: &str) {
    let Ok(existing) = std::fs::read_to_string(path) else {
        return;
    };
    let kept: Vec<&str> = existing.lines().filter(|line| *line != value).collect();
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
}
