//! High-level orchestrator: deduplication, 15-minute ephemeral history, hybrid AI+local
//! analysis, and mock test-playground email generators.

use crate::ai_analyzer;
use crate::autotype;
use crate::clipboard;
use crate::config::{AiSource, CodeAction, DetectionMode, OrbAction, OtpCaptureConfig};
use crate::cursor_orb::{self, OrbPayload, OrbTheme};
use crate::local_analyzer::{self, EmailInput, RiskLevel, VerificationCapture};
use crate::secret;
use crate::sounds::{self, SoundEvent};
use chrono::Utc;
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

const HISTORY_TTL_MS: i64 = 15 * 60 * 1000;
const HISTORY_MAX_ITEMS: usize = 20;

/// Entry stored ephemerally in memory (never written to disk for security).
#[derive(Debug, Clone)]
pub struct RecentCapture {
    pub capture: VerificationCapture,
    pub captured_at_ms: i64,
    pub used_ai: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct AnalysisReport {
    pub capture: VerificationCapture,
    pub used_ai: bool,
    pub elapsed_ms: u64,
    pub fallback_reason: Option<String>,
}

pub struct OtpCaptureEngine {
    pub config: OtpCaptureConfig,
    seen_message_ids: HashSet<i64>,
    history: VecDeque<RecentCapture>,
}

impl OtpCaptureEngine {
    pub fn new(config: OtpCaptureConfig) -> Self {
        Self {
            config,
            seen_message_ids: HashSet::new(),
            history: VecDeque::new(),
        }
    }

    pub fn mark_seen(&mut self, message_id: i64) -> bool {
        self.seen_message_ids.insert(message_id)
    }

    pub fn is_seen(&self, message_id: i64) -> bool {
        self.seen_message_ids.contains(&message_id)
    }

    pub fn record(&mut self, report: &AnalysisReport) {
        self.prune_history();
        self.history
            .retain(|item| item.capture.message_id != report.capture.message_id);
        self.history.push_front(RecentCapture {
            capture: report.capture.clone(),
            captured_at_ms: Utc::now().timestamp_millis(),
            used_ai: report.used_ai,
            elapsed_ms: report.elapsed_ms,
        });
        while self.history.len() > HISTORY_MAX_ITEMS {
            self.history.pop_back();
        }
    }

    pub fn recent(&mut self) -> Vec<RecentCapture> {
        self.prune_history();
        self.history.iter().cloned().collect()
    }

    pub fn latest_by_message(&mut self, message_id: i64) -> Option<VerificationCapture> {
        self.prune_history();
        self.history
            .iter()
            .find(|item| item.capture.message_id == message_id)
            .map(|item| item.capture.clone())
    }

    pub fn latest_capture(&mut self) -> Option<RecentCapture> {
        self.prune_history();
        self.history.front().cloned()
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    fn prune_history(&mut self) {
        let cutoff = Utc::now().timestamp_millis() - HISTORY_TTL_MS;
        self.history.retain(|item| item.captured_at_ms >= cutoff);
    }
}

/// Runs the configured detection pipeline (Hybrid / AI-only / Local-only) with
/// hard timeout and automatic fallback to the local multilingual analyzer.
pub async fn analyze_email<F, Fut>(
    config: &OtpCaptureConfig,
    input: &EmailInput,
    app_ai_caller: F,
) -> Option<AnalysisReport>
where
    F: FnOnce(String, String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    if !config.enabled {
        return None;
    }
    if input.message_id > 0 && !config.is_account_included(input.account_id) {
        return None;
    }
    if config.is_sender_ignored(&input.sender_email) || config.is_sender_ignored(&input.sender_name)
    {
        return None;
    }

    let started = Instant::now();
    let mut fallback_reason = None;
    let mut used_ai = false;

    let capture = match config.detection_mode {
        DetectionMode::LocalOnly => local_analyzer::analyze_local(input),
        DetectionMode::Hybrid => {
            if !local_analyzer::looks_like_verification_candidate(input) {
                return None;
            }
            match try_ai(config, input, app_ai_caller).await {
                Ok(Some(ai_cap)) => {
                    used_ai = true;
                    Some(ai_cap)
                }
                Ok(None) => local_analyzer::analyze_local(input),
                Err(reason) => {
                    fallback_reason = Some(reason);
                    local_analyzer::analyze_local(input)
                }
            }
        }
        DetectionMode::AiOnly => match try_ai(config, input, app_ai_caller).await {
            Ok(Some(ai_cap)) => {
                used_ai = true;
                Some(ai_cap)
            }
            Ok(None) => None,
            Err(reason) => {
                fallback_reason = Some(reason);
                local_analyzer::analyze_local(input)
            }
        },
    }?;

    // Respect per-kind toggles.
    let mut filtered = capture;
    if !config.capture_codes {
        filtered.code = None;
    }
    if !config.capture_links {
        filtered.activation_url = None;
        filtered.activation_domain = None;
        filtered.activation_button_text = None;
    }
    if filtered.code.is_none() && filtered.activation_url.is_none() {
        return None;
    }

    Some(AnalysisReport {
        capture: filtered,
        used_ai,
        elapsed_ms: started.elapsed().as_millis() as u64,
        fallback_reason,
    })
}

async fn try_ai<F, Fut>(
    config: &OtpCaptureConfig,
    input: &EmailInput,
    app_ai_caller: F,
) -> Result<Option<VerificationCapture>, String>
where
    F: FnOnce(String, String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    match config.ai_source {
        AiSource::DedicatedApi => {
            let api_key = secret::load_api_key();
            ai_analyzer::analyze_with_dedicated_api(config, api_key.as_deref(), input).await
        }
        AiSource::ReuseAppAi => {
            let prompt = ai_analyzer::build_user_prompt(input);
            let raw = tokio::time::timeout(
                std::time::Duration::from_millis(4500),
                app_ai_caller(prompt, ai_analyzer::SYSTEM_INSTRUCTION.to_owned()),
            )
            .await
            .map_err(|_| "App AI timed out after 4.5s".to_owned())??;
            ai_analyzer::parse_ai_capture(&raw, input)
        }
    }
}

/// Plug-and-play adapter trait allowing ANY Rust email client (Tauri, Slint, Qt, Iced,
/// egui, or headless IMAP daemon) to embed `otp-capture` in ~20 lines of code.
pub trait OtpHostAdapter: Send + Sync + 'static {
    /// Return the host app's live visual theme so the Cursor Orb matches automatically.
    fn live_theme(&self) -> OrbTheme {
        OrbTheme::default()
    }
    /// Called when the user clicks an activation link orb/button — show a safe confirmation dialog.
    fn on_review_link(&self, capture: &VerificationCapture);
    /// Called to display a lightweight native notification/toast.
    fn on_toast(&self, title: &str, body: &str);
}

/// Executes configured Smart Capture actions (micro-sound, clipboard/auto-type, floating
/// Cursor Orb, and host toast) using any [`OtpHostAdapter`] implementation.
pub fn dispatch_with_host(
    capture: &VerificationCapture,
    cfg: &OtpCaptureConfig,
    host: &Arc<dyn OtpHostAdapter>,
) {
    let has_code = capture.code.is_some();
    let has_link = capture.activation_url.is_some();

    if has_code {
        sounds::play(cfg.sound_style, SoundEvent::CodeCaptured, cfg.sound_volume);
    } else if has_link {
        sounds::play(cfg.sound_style, SoundEvent::LinkAlert, cfg.sound_volume);
    }

    if let Some(code) = capture.code.clone() {
        match cfg.code_action {
            CodeAction::AutoCopy => {
                let _ = clipboard::copy_code(&code, cfg.secret_clipboard, cfg.clipboard_clear_secs);
            }
            CodeAction::CopyOnClick => {}
            CodeAction::AutoType => {
                let speed = cfg.auto_type_speed;
                let browsers_only = cfg.auto_type_browsers_only;
                let press_enter = cfg.auto_type_press_enter;
                let secret_cb = cfg.secret_clipboard;
                let clear_secs = cfg.clipboard_clear_secs;
                std::thread::spawn(move || {
                    if autotype::type_text(&code, speed, browsers_only, press_enter)
                        != autotype::AutoTypeOutcome::Typed
                    {
                        let _ = clipboard::copy_code(&code, secret_cb, clear_secs);
                    }
                });
            }
        }
    }

    if cfg.cursor_orb_enabled && (has_code || (has_link && cfg.cursor_orb_for_links)) {
        let theme = host.live_theme();
        let payload = if let Some(code) = &capture.code {
            let shown = if cfg.privacy_screen_share_mode {
                "••••••".to_owned()
            } else {
                code.clone()
            };
            let hint = match cfg.cursor_orb_action {
                OrbAction::AutoType => format!("{} · Click to type", capture.service_name),
                OrbAction::CopyOnly => format!("{} · Click to copy", capture.service_name),
            };
            OrbPayload {
                primary_text: shown,
                secondary_text: hint,
                is_link: false,
                timeout_secs: cfg.cursor_orb_timeout_secs,
                theme,
            }
        } else {
            OrbPayload {
                primary_text: "Verify Link".to_owned(),
                secondary_text: format!(
                    "{} · Click to review",
                    capture
                        .activation_domain
                        .as_deref()
                        .unwrap_or(&capture.service_name)
                ),
                is_link: true,
                timeout_secs: cfg.cursor_orb_timeout_secs,
                theme,
            }
        };

        let host_cb = Arc::clone(host);
        let cap_cb = capture.clone();
        let cfg_cb = cfg.clone();
        cursor_orb::show(
            payload,
            Arc::new(move || {
                if let Some(code) = &cap_cb.code {
                    match cfg_cb.cursor_orb_action {
                        OrbAction::AutoType => {
                            let outcome = autotype::type_text(
                                code,
                                cfg_cb.auto_type_speed,
                                cfg_cb.auto_type_browsers_only,
                                cfg_cb.auto_type_press_enter,
                            );
                            if outcome != autotype::AutoTypeOutcome::Typed {
                                let _ = clipboard::copy_code(
                                    code,
                                    cfg_cb.secret_clipboard,
                                    cfg_cb.clipboard_clear_secs,
                                );
                            }
                        }
                        OrbAction::CopyOnly => {
                            let _ = clipboard::copy_code(
                                code,
                                cfg_cb.secret_clipboard,
                                cfg_cb.clipboard_clear_secs,
                            );
                        }
                    }
                    sounds::play(
                        cfg_cb.sound_style,
                        SoundEvent::ActionSuccess,
                        cfg_cb.sound_volume,
                    );
                } else if cap_cb.activation_url.is_some() {
                    host_cb.on_review_link(&cap_cb);
                }
            }),
        );
    }

    let title = if let Some(code) = &capture.code {
        let shown = if cfg.privacy_screen_share_mode {
            "••••••"
        } else {
            code.as_str()
        };
        format!(
            "{}{} — {}",
            if capture.risk_level == RiskLevel::Suspicious {
                "⚠ "
            } else {
                ""
            },
            capture.service_name,
            shown
        )
    } else {
        format!("{} — Activation Link", capture.service_name)
    };
    let body = if capture.code.is_some() {
        match cfg.code_action {
            CodeAction::AutoCopy => "Copied securely to clipboard.".to_owned(),
            CodeAction::CopyOnClick => "Click Smart Capture or Cursor Orb to copy.".to_owned(),
            CodeAction::AutoType => "Ready for auto-type.".to_owned(),
        }
    } else {
        format!(
            "Domain: {} — Review before opening.",
            capture.activation_domain.as_deref().unwrap_or("link")
        )
    };
    host.on_toast(&title, &body);
}

/// Built-in mock emails for the in-app Interactive Test Playground.
pub fn mock_email(scenario_index: i32, custom_text: &str) -> EmailInput {
    // Use negative synthetic message_ids so real mail deduplication is never touched.
    let synthetic_id = -(Utc::now().timestamp_millis() % 1_000_000_000);
    match scenario_index {
        0 => EmailInput {
            account_id: 0,
            message_id: synthetic_id,
            thread_id: None,
            sender_name: "متجر سحاب".into(),
            sender_email: "noreply@sahab.sa".into(),
            subject: "رمز التحقق الخاص بك".into(),
            text_body: Some(
                "مرحباً، رمز التحقق الخاص بك لتسجيل الدخول في متجر سحاب هو ٤٨٢٩١٠، صالح لمدة 5 دقائق. لا تشاركه مع أحد."
                    .into(),
            ),
            html_body: None,
        },
        1 => EmailInput {
            account_id: 0,
            message_id: synthetic_id,
            thread_id: None,
            sender_name: "GitHub".into(),
            sender_email: "noreply@github.com".into(),
            subject: "Please verify your device".into(),
            text_body: Some(
                "Hey there! Your GitHub sign-in verification code is 739412. This code expires in 10 minutes."
                    .into(),
            ),
            html_body: None,
        },
        2 => EmailInput {
            account_id: 0,
            message_id: synthetic_id,
            thread_id: None,
            sender_name: "CloudDocs".into(),
            sender_email: "verify@clouddocs.example".into(),
            subject: "Confirm your email address".into(),
            text_body: None,
            html_body: Some(
                r##"<html><body>
                  <p>Welcome to CloudDocs! Please click the button below to activate your account.</p>
                  <table><tr><td bgcolor="#2563eb" style="border-radius:8px;padding:12px;">
                    <a href="https://accounts.clouddocs.example/verify?token=demo_9x8k2m" style="background-color:#2563eb;color:#ffffff;padding:12px 24px;border-radius:8px;text-decoration:none;font-weight:bold;">
                      تأكيد البريد الإلكتروني · Verify Email
                    </a>
                  </td></tr></table>
                  <p style="font-size:12px;color:#888;"><a href="https://clouddocs.example/unsubscribe">Unsubscribe</a></p>
                </body></html>"##
                    .into(),
            ),
        },
        _ => EmailInput {
            account_id: 0,
            message_id: synthetic_id,
            thread_id: None,
            sender_name: "Test Sandbox".into(),
            sender_email: "test@sandbox.local".into(),
            subject: "Custom Verification Test".into(),
            text_body: if custom_text.contains('<') {
                None
            } else {
                Some(custom_text.to_owned())
            },
            html_body: if custom_text.contains('<') {
                Some(custom_text.to_owned())
            } else {
                None
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct MockHost {
        toasts: Mutex<Vec<(String, String)>>,
    }

    impl OtpHostAdapter for MockHost {
        fn on_review_link(&self, _capture: &VerificationCapture) {}
        fn on_toast(&self, title: &str, body: &str) {
            self.toasts
                .lock()
                .unwrap()
                .push((title.to_owned(), body.to_owned()));
        }
    }

    #[test]
    fn host_adapter_dispatches_toast_without_ui_dependencies() {
        let host = Arc::new(MockHost {
            toasts: Mutex::new(Vec::new()),
        });
        let adapter: Arc<dyn OtpHostAdapter> = host.clone();
        let cap = local_analyzer::analyze_local(&mock_email(1, "")).expect("should detect OTP");
        let cfg = OtpCaptureConfig {
            cursor_orb_enabled: false,
            sound_style: crate::config::SoundStyle::Off,
            code_action: CodeAction::CopyOnClick,
            ..Default::default()
        };
        dispatch_with_host(&cap, &cfg, &adapter);
        let toasts = host.toasts.lock().unwrap();
        assert_eq!(toasts.len(), 1);
        assert!(toasts[0].0.contains("739412"));
    }
}
