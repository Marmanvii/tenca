//! Endpoint selection, stored next to the app's other state.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Ui {
    pub sidebar_collapsed: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SummaryConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub auto: bool,
}

impl Default for SummaryConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            model: String::new(),
            api_key: String::new(),
            auto: false,
        }
    }
}

fn already_onboarded() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub base_url: String,
    pub ui: Ui,
    pub summary: SummaryConfig,
    #[serde(default = "already_onboarded")]
    pub onboarded: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: crate::bridge::DEFAULT_BASE.to_string(),
            ui: Ui::default(),
            summary: SummaryConfig::default(),
            onboarded: false,
        }
    }
}

fn path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/Tenca/config.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            if let Err(err) = std::fs::write(&path, text) {
                eprintln!("config: {err}");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_still_loads() {
        let config: Config = serde_json::from_str(r#"{"base_url":"http://127.0.0.1:9000/v1"}"#).unwrap();
        assert_eq!(config.base_url, "http://127.0.0.1:9000/v1");
        assert!(!config.ui.sidebar_collapsed);
        assert!(!config.summary.auto);
        assert!(config.summary.model.is_empty());
        assert!(config.onboarded);
    }

    #[test]
    fn fresh_config_starts_before_onboarding() {
        assert!(!Config::default().onboarded);
    }

    #[test]
    fn round_trips_the_sidebar_state() {
        let mut config = Config::default();
        config.ui.sidebar_collapsed = true;
        config.summary.base_url = "https://openrouter.ai/api/v1".to_string();
        config.summary.model = "test/model".to_string();
        config.summary.auto = true;
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(back.ui.sidebar_collapsed);
        assert_eq!(back.summary.model, "test/model");
        assert!(back.summary.auto);
    }
}
