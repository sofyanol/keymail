use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How verification emails are analyzed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DetectionMode {
    /// Local heuristic filters first; only likely verification messages go to AI.
    #[default]
    Hybrid,
    /// Send every incoming message directly to the configured AI API.
    AiOnly,
    /// Offline heuristic engine only (never calls external APIs).
    LocalOnly,
}

/// Which AI server configuration the engine uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AiSource {
    /// Reuse host app's AI endpoint if supported.
    ReuseAppAi,
    /// Use the unified provider/model/key configured right inside Smart Capture.
    #[default]
    DedicatedApi,
}

/// Supported dedicated API providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AiProvider {
    #[default]
    OpenAi,
    Gemini,
    Anthropic,
    OpenRouter,
    Ollama,
    Custom,
}

impl AiProvider {
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::Anthropic => "https://api.anthropic.com/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::Ollama => "http://localhost:11434/v1",
            Self::Custom => "",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Gemini => "gemini-2.5-flash-lite",
            Self::Anthropic => "claude-3-5-haiku-latest",
            Self::OpenRouter => "openai/gpt-4o-mini",
            Self::Ollama => "qwen2.5:7b",
            Self::Custom => "",
        }
    }

    pub fn requires_api_key(self) -> bool {
        !matches!(self, Self::Ollama)
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Gemini,
            2 => Self::Anthropic,
            3 => Self::OpenRouter,
            4 => Self::Ollama,
            5 => Self::Custom,
            _ => Self::OpenAi,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            Self::OpenAi => 0,
            Self::Gemini => 1,
            Self::Anthropic => 2,
            Self::OpenRouter => 3,
            Self::Ollama => 4,
            Self::Custom => 5,
        }
    }
}

/// Primary automatic action when a verification code (OTP) arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CodeAction {
    /// Immediately copy to clipboard and notify.
    #[default]
    AutoCopy,
    /// Only copy when the user clicks the notification or its Copy button.
    CopyOnClick,
    /// Immediately type into the active window (guarded by app filter).
    AutoType,
}

/// Action performed when the user left-clicks the floating Cursor Orb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OrbAction {
    /// Smoothly auto-type the code into the focused field without stealing focus.
    #[default]
    AutoType,
    /// Copy the code to the clipboard only.
    CopyOnly,
}

/// Character-by-character typing animation cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AutoTypeSpeed {
    /// 25ms per character.
    Fast,
    /// 50ms per character.
    #[default]
    Smooth,
    /// 80ms per character.
    Classic,
}

impl AutoTypeSpeed {
    pub fn delay_ms(self) -> u64 {
        match self {
            Self::Fast => 25,
            Self::Smooth => 50,
            Self::Classic => 80,
        }
    }

    pub fn from_index(index: i32) -> Self {
        match index {
            0 => Self::Fast,
            2 => Self::Classic,
            _ => Self::Smooth,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            Self::Fast => 0,
            Self::Smooth => 1,
            Self::Classic => 2,
        }
    }
}

/// Synthesized notification micro-sound style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SoundStyle {
    /// Warm ascending crystalline chime.
    #[default]
    ModernGlass,
    /// Gentle marimba-like tone.
    SoftWarm,
    /// Default OS notification sound.
    System,
    /// Silent.
    Off,
}

impl SoundStyle {
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::SoftWarm,
            2 => Self::System,
            3 => Self::Off,
            _ => Self::ModernGlass,
        }
    }

    pub fn to_index(self) -> i32 {
        match self {
            Self::ModernGlass => 0,
            Self::SoftWarm => 1,
            Self::System => 2,
            Self::Off => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OtpCaptureConfig {
    pub enabled: bool,
    pub capture_codes: bool,
    pub capture_links: bool,

    pub detection_mode: DetectionMode,
    pub ai_source: AiSource,
    pub ai_provider: AiProvider,
    pub ai_base_url: String,
    pub ai_model: String,

    pub code_action: CodeAction,
    pub secret_clipboard: bool,
    pub clipboard_clear_secs: u32,
    pub privacy_screen_share_mode: bool,

    pub cursor_orb_enabled: bool,
    pub cursor_orb_action: OrbAction,
    pub cursor_orb_timeout_secs: u32,
    pub cursor_orb_for_links: bool,

    pub auto_type_speed: AutoTypeSpeed,
    pub auto_type_browsers_only: bool,
    pub auto_type_press_enter: bool,

    pub require_link_confirmation: bool,

    pub sound_style: SoundStyle,
    pub sound_volume: u8,

    pub mark_read_after_capture: bool,
    pub auto_archive_after_mins: u32,

    /// Empty means watch all connected accounts.
    pub included_account_ids: Vec<i64>,
    /// Case-insensitive substrings matched against sender email or domain.
    pub ignored_senders: Vec<String>,
}

impl Default for OtpCaptureConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            capture_codes: true,
            capture_links: true,
            detection_mode: DetectionMode::Hybrid,
            ai_source: AiSource::DedicatedApi,
            ai_provider: AiProvider::OpenAi,
            ai_base_url: AiProvider::OpenAi.default_base_url().to_owned(),
            ai_model: AiProvider::OpenAi.default_model().to_owned(),
            code_action: CodeAction::AutoCopy,
            secret_clipboard: true,
            clipboard_clear_secs: 60,
            privacy_screen_share_mode: false,
            cursor_orb_enabled: true,
            cursor_orb_action: OrbAction::AutoType,
            cursor_orb_timeout_secs: 12,
            cursor_orb_for_links: true,
            auto_type_speed: AutoTypeSpeed::Smooth,
            auto_type_browsers_only: true,
            auto_type_press_enter: false,
            require_link_confirmation: true,
            sound_style: SoundStyle::ModernGlass,
            sound_volume: 65,
            mark_read_after_capture: false,
            auto_archive_after_mins: 0,
            included_account_ids: Vec::new(),
            ignored_senders: Vec::new(),
        }
    }
}

impl OtpCaptureConfig {
    pub fn file_path(data_dir: &Path) -> PathBuf {
        data_dir.join("otp_capture.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = Self::file_path(data_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw).unwrap_or_default()
    }

    /// Atomically persists settings via a `.tmp` sibling and rename.
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let path = Self::file_path(data_dir);
        let tmp = data_dir.join("otp_capture.json.tmp");
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn effective_base_url(&self) -> &str {
        let trimmed = self.ai_base_url.trim();
        if trimmed.is_empty() {
            self.ai_provider.default_base_url()
        } else {
            trimmed
        }
    }

    pub fn effective_model(&self) -> &str {
        let trimmed = self.ai_model.trim();
        if trimmed.is_empty() {
            self.ai_provider.default_model()
        } else {
            trimmed
        }
    }

    pub fn is_account_included(&self, account_id: i64) -> bool {
        self.included_account_ids.is_empty() || self.included_account_ids.contains(&account_id)
    }

    pub fn is_sender_ignored(&self, sender: &str) -> bool {
        let lower = sender.to_ascii_lowercase();
        self.ignored_senders.iter().any(|entry| {
            let needle = entry.trim().to_ascii_lowercase();
            !needle.is_empty() && lower.contains(&needle)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_and_defaults() {
        let cfg = OtpCaptureConfig::default();
        assert!(cfg.enabled);
        assert!(cfg.require_link_confirmation);
        assert_eq!(cfg.detection_mode, DetectionMode::Hybrid);
        assert_eq!(cfg.auto_type_speed.delay_ms(), 50);

        let dir = std::env::temp_dir().join(format!("otp-capture-test-{}", std::process::id()));
        let mut modified = cfg.clone();
        modified.ai_provider = AiProvider::Ollama;
        modified.privacy_screen_share_mode = true;
        modified.ignored_senders = vec!["spam.example".into()];
        modified.save(&dir).unwrap();

        let loaded = OtpCaptureConfig::load(&dir);
        assert_eq!(loaded, modified);
        assert!(loaded.is_sender_ignored("alert@SPAM.example"));
        assert!(!loaded.is_sender_ignored("noreply@github.com"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
