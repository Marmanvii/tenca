use super::*;

pub(super) fn stable_hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Whether each model has a complete checkpoint in the shared Hugging Face
/// cache. Used by the Settings list to enable Download or Delete.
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
    if let Some(files) = llama_files(model) {
        let dir = llama_model_dir(model);
        return files.iter().all(|file| {
            dir.join(file)
                .metadata()
                .map(|meta| meta.len() > 1_000_000)
                .unwrap_or(false)
        });
    }
    let Some(dir) = stt_bridge::uninstall::model_dir(model) else {
        return false;
    };
    if !dir.is_dir() {
        return false;
    }
    let mut seen = HashSet::new();
    let mut size = 0u64;
    let mut broken = false;
    scan_cache(&dir, &mut seen, &mut size, &mut broken);
    !broken && size > 1_000_000
}

pub(super) fn scan_cache(path: &Path, seen: &mut HashSet<PathBuf>, size: &mut u64, broken: &mut bool) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if entry.file_name().to_string_lossy().ends_with(".incomplete") {
            *broken = true;
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            match std::fs::canonicalize(&child) {
                Ok(target) => {
                    if seen.insert(target.clone()) {
                        if let Ok(meta) = std::fs::metadata(&target) {
                            *size += meta.len();
                        }
                    }
                }
                Err(_) => *broken = true,
            }
        } else if kind.is_dir() {
            scan_cache(&child, seen, size, broken);
        } else if seen.insert(child) {
            if let Ok(meta) = entry.metadata() {
                *size += meta.len();
            }
        }
    }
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
