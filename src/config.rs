//! Endpoint selection, stored next to the app's other state.

use crate::tr;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Spanish];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Spanish => "es",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.trim().split(['-', '_']).next()?.to_ascii_lowercase();
        match code.as_str() {
            "en" => Some(Self::English),
            "es" => Some(Self::Spanish),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Ui {
    pub sidebar_collapsed: bool,
    pub appearance: AppearanceMode,
    pub language: Language,
}

pub const DEFAULT_SUMMARY_PRESET: &str = "standard";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryPreset {
    pub id: String,
    pub name: String,
    pub instructions: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SummaryConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub auto: bool,
    pub preset: String,
    pub presets: Vec<SummaryPreset>,
}

impl Default for SummaryConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            model: String::new(),
            api_key: String::new(),
            auto: false,
            preset: DEFAULT_SUMMARY_PRESET.to_string(),
            presets: Vec::new(),
        }
    }
}

fn already_onboarded() -> bool {
    true
}

/// Where transcription audio is sent. `None` in old configs means infer from
/// `base_url`: loopback on the STT Bridge port is local, anything else is
/// external.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineMode {
    Local,
    External,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptionMode {
    #[default]
    Streaming,
    Batch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteProvider {
    #[default]
    #[serde(rename = "openai-compatible")]
    OpenAiCompatible,
    #[serde(rename = "openai")]
    OpenAi,
    #[serde(rename = "deepgram")]
    Deepgram,
}

impl RemoteProvider {
    pub const ALL: [Self; 3] = [Self::OpenAiCompatible, Self::OpenAi, Self::Deepgram];

    pub fn label(self) -> String {
        match self {
            Self::OpenAiCompatible => tr!("OpenAI compatible"),
            Self::OpenAi => "OpenAI".to_string(),
            Self::Deepgram => "Deepgram".to_string(),
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "compatible",
            Self::OpenAi => "openai",
            Self::Deepgram => "deepgram",
        }
    }

    pub fn default_base(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Deepgram => "https://api.deepgram.com/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "tenca",
            Self::OpenAi => "gpt-4o-mini-transcribe",
            Self::Deepgram => "nova-3",
        }
    }

    pub fn needs_api_key(self) -> bool {
        matches!(self, Self::OpenAi | Self::Deepgram)
    }

    pub fn description(self) -> String {
        match self {
            Self::OpenAiCompatible => {
                tr!("Any server with POST /audio/transcriptions. API key and language are optional.")
            }
            Self::OpenAi => {
                tr!("OpenAI transcription. Requires an API key; the default model is gpt-4o-mini-transcribe.")
            }
            Self::Deepgram => {
                tr!("Deepgram listen API. Requires an API key; the default model is nova-3.")
            }
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteConfig {
    pub provider: RemoteProvider,
    pub api_key: String,
    pub model: String,
    pub language: String,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            provider: RemoteProvider::OpenAiCompatible,
            api_key: String::new(),
            model: String::new(),
            language: String::new(),
        }
    }
}

impl RemoteConfig {
    pub fn model_name(&self) -> &str {
        let model = self.model.trim();
        if model.is_empty() {
            self.provider.default_model()
        } else {
            model
        }
    }

    pub fn language_code(&self) -> Option<&str> {
        let language = self.language.trim();
        (!language.is_empty() && !language.eq_ignore_ascii_case("auto")).then_some(language)
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdatesConfig {
    /// `None` until the user answers the automatic update check prompt.
    pub auto_check: Option<bool>,
    /// Unix timestamp of the last automatic check attempt.
    pub last_checked: Option<i64>,
    /// Last version announced with a desktop notification.
    pub notified_version: Option<String>,
    /// Version whose in-app update banner the user dismissed.
    pub dismissed_version: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub base_url: String,
    pub engine_mode: Option<EngineMode>,
    pub transcription_mode: TranscriptionMode,
    pub remote: RemoteConfig,
    pub ui: Ui,
    pub summary: SummaryConfig,
    pub updates: UpdatesConfig,
    #[serde(default = "already_onboarded")]
    pub onboarded: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base_url: crate::bridge::DEFAULT_BASE.to_string(),
            engine_mode: None,
            transcription_mode: TranscriptionMode::Streaming,
            remote: RemoteConfig::default(),
            ui: Ui::default(),
            summary: SummaryConfig::default(),
            updates: UpdatesConfig::default(),
            onboarded: false,
        }
    }
}

fn path() -> PathBuf {
    crate::platform::support_dir().join("config.json")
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
        let Ok(text) = serde_json::to_string_pretty(self) else {
            return;
        };
        let temporary = path.with_extension("json.tmp");
        if let Err(err) = std::fs::write(&temporary, text) {
            eprintln!("config: {err}");
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600));
        }
        if let Err(err) = std::fs::rename(&temporary, &path) {
            let _ = std::fs::remove_file(&temporary);
            eprintln!("config: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_still_loads() {
        let config: Config =
            serde_json::from_str(r#"{"base_url":"http://127.0.0.1:9000/v1"}"#).unwrap();
        assert_eq!(config.base_url, "http://127.0.0.1:9000/v1");
        assert!(!config.ui.sidebar_collapsed);
        assert_eq!(config.ui.appearance, AppearanceMode::System);
        assert_eq!(config.ui.language, Language::English);
        assert!(!config.summary.auto);
        assert!(config.summary.model.is_empty());
        assert_eq!(config.summary.preset, DEFAULT_SUMMARY_PRESET);
        assert!(config.summary.presets.is_empty());
        assert!(config.onboarded);
        assert_eq!(config.engine_mode, None);
        assert_eq!(config.remote.provider, RemoteProvider::OpenAiCompatible);
        assert!(config.remote.api_key.is_empty());
        assert_eq!(config.updates.auto_check, None);
        assert_eq!(config.updates.last_checked, None);
    }

    #[test]
    fn update_preferences_round_trip() {
        let mut config = Config::default();
        config.updates.auto_check = Some(true);
        config.updates.last_checked = Some(1_700_000_000);
        config.updates.notified_version = Some("0.13.0".to_string());
        config.updates.dismissed_version = Some("0.12.3".to_string());
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.updates.auto_check, Some(true));
        assert_eq!(back.updates.last_checked, Some(1_700_000_000));
        assert_eq!(back.updates.notified_version.as_deref(), Some("0.13.0"));
        assert_eq!(back.updates.dismissed_version.as_deref(), Some("0.12.3"));
    }

    #[test]
    fn remote_settings_round_trip() {
        let mut config = Config::default();
        config.remote.provider = RemoteProvider::Deepgram;
        config.remote.api_key = "secret".to_string();
        config.remote.model = "nova-3".to_string();
        config.remote.language = "es".to_string();
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.remote.provider, RemoteProvider::Deepgram);
        assert_eq!(back.remote.api_key, "secret");
        assert_eq!(back.remote.model, "nova-3");
        assert_eq!(back.remote.language, "es");
    }

    #[test]
    fn provider_names_and_defaults() {
        let text = serde_json::to_string(&RemoteProvider::OpenAi).unwrap();
        assert_eq!(text, "\"openai\"");
        assert_eq!(
            RemoteProvider::Deepgram.default_base(),
            "https://api.deepgram.com/v1"
        );
        assert_eq!(
            RemoteProvider::OpenAi.default_model(),
            "gpt-4o-mini-transcribe"
        );
        assert_eq!(RemoteProvider::Deepgram.default_model(), "nova-3");
        assert!(RemoteProvider::OpenAi.needs_api_key());
        assert!(!RemoteProvider::OpenAiCompatible.needs_api_key());
    }

    #[test]
    fn remote_model_and_language_defaults() {
        let remote = RemoteConfig {
            provider: RemoteProvider::Deepgram,
            api_key: "k".to_string(),
            model: String::new(),
            language: " auto ".to_string(),
        };
        assert_eq!(remote.model_name(), "nova-3");
        assert_eq!(remote.language_code(), None);
        let remote = RemoteConfig {
            language: "es".to_string(),
            model: "custom".to_string(),
            ..remote
        };
        assert_eq!(remote.model_name(), "custom");
        assert_eq!(remote.language_code(), Some("es"));
    }

    #[test]
    fn transcription_mode_round_trips_and_defaults_to_streaming() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.transcription_mode, TranscriptionMode::Streaming);
        let mut batch = Config::default();
        batch.transcription_mode = TranscriptionMode::Batch;
        let text = serde_json::to_string(&batch).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.transcription_mode, TranscriptionMode::Batch);
        assert!(text.contains("\"batch\""));
    }

    #[test]
    fn engine_mode_round_trips() {
        let mut config = Config::default();
        config.engine_mode = Some(EngineMode::External);
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.engine_mode, Some(EngineMode::External));
    }

    #[test]
    fn appearance_mode_round_trips() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.ui.appearance, AppearanceMode::System);
        let mut dark = Config::default();
        dark.ui.appearance = AppearanceMode::Dark;
        let text = serde_json::to_string(&dark).unwrap();
        assert!(text.contains("\"dark\""));
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.ui.appearance, AppearanceMode::Dark);
        let legacy: Config = serde_json::from_str(r#"{"ui":{"sidebar_collapsed":true}}"#).unwrap();
        assert!(legacy.ui.sidebar_collapsed);
        assert_eq!(legacy.ui.appearance, AppearanceMode::System);
    }

    #[test]
    fn language_round_trips() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.ui.language, Language::English);
        let mut spanish = Config::default();
        spanish.ui.language = Language::Spanish;
        let text = serde_json::to_string(&spanish).unwrap();
        assert!(text.contains("\"es\""));
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.ui.language, Language::Spanish);
        assert_eq!(Language::ALL.len(), 2);
        assert_eq!(Language::Spanish.native_name(), "Español");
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
        config.summary.preset = "custom-brief".to_string();
        config.summary.presets.push(SummaryPreset {
            id: "custom-brief".to_string(),
            name: "Client brief".to_string(),
            instructions: "Keep it short.".to_string(),
        });
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(back.ui.sidebar_collapsed);
        assert_eq!(back.summary.model, "test/model");
        assert!(back.summary.auto);
        assert_eq!(back.summary.preset, "custom-brief");
        assert_eq!(back.summary.presets.len(), 1);
        assert_eq!(back.summary.presets[0].name, "Client brief");
        assert_eq!(back.summary.presets[0].instructions, "Keep it short.");
    }
}
