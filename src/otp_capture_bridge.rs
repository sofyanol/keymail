//! Isolated bridge wiring the standalone `otp-capture` crate into KeyMail (Slint UI + Core + Windows Toasts).
//!
//! Designed so upstream `flectar/mail` merges remain effortless: only tiny one-line hooks call into this module.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use flectar_mail_core::Core;
use flectar_mail_core::models::{ListOrder, View};
use otp_capture::config::{
    AiProvider, AiSource, AutoTypeSpeed, CodeAction, DetectionMode, OrbAction, OtpCaptureConfig,
    SoundStyle,
};
use otp_capture::cursor_orb::{OrbColor, OrbTheme};
use otp_capture::engine::{
    AnalysisReport, OtpCaptureEngine, OtpHostAdapter, RecentCapture, analyze_email,
    dispatch_with_host, mock_email,
};
use otp_capture::local_analyzer::{EmailInput, RiskLevel, VerificationCapture};
use otp_capture::updater::{self, UpdateCheckResult};
use otp_capture::{SoundEvent, clipboard, secret, sounds};
use slint::{Color, ComponentHandle, ModelRc, VecModel};

use crate::notifications::{Act, Alert, AlertId, NotificationHost, Route};
use crate::{
    AppTheme, AppWindow, LayoutMetrics, MotionSettings, OtpCaptureUi, OtpHistoryItem,
    OtpLinkConfirmUi,
};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

struct BridgeContext {
    engine: Mutex<OtpCaptureEngine>,
    data_dir: Mutex<PathBuf>,
    app: slint::Weak<AppWindow>,
    runtime: tokio::runtime::Handle,
    notification_host: Mutex<Option<Arc<dyn NotificationHost>>>,
    pending_link: Mutex<Option<String>>,
    cached_theme: Mutex<OrbTheme>,
    latest_update: Mutex<Option<UpdateCheckResult>>,
}

static BRIDGE: OnceLock<Arc<BridgeContext>> = OnceLock::new();
static CORE_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn color_to_orb(c: Color) -> OrbColor {
    OrbColor::new(c.red(), c.green(), c.blue())
}

fn live_orb_theme(app: &AppWindow) -> OrbTheme {
    let theme = app.global::<AppTheme>();
    let layout = app.global::<LayoutMetrics>();
    let motion = app.global::<MotionSettings>();
    OrbTheme {
        surface: color_to_orb(theme.get_surface()),
        border: color_to_orb(theme.get_border()),
        accent: color_to_orb(theme.get_accent()),
        title: color_to_orb(theme.get_title()),
        muted: color_to_orb(theme.get_secondary()),
        dark: theme.get_dark(),
        corner_radius: layout.get_corner_radius().clamp(6.0, 18.0),
        reduced_motion: motion.get_reduced(),
    }
}

fn refresh_cached_theme(ctx: &Arc<BridgeContext>) {
    let weak = ctx.app.clone();
    let ctx_t = Arc::clone(ctx);
    let _ = weak.upgrade_in_event_loop(move |app| {
        *ctx_t.cached_theme.lock().unwrap_or_else(|e| e.into_inner()) = live_orb_theme(&app);
    });
}

fn engine_badge_text(cfg: &OtpCaptureConfig) -> &'static str {
    match cfg.detection_mode {
        DetectionMode::Hybrid => "Hybrid · Local + AI",
        DetectionMode::AiOnly => "AI Only",
        DetectionMode::LocalOnly => "Local Instant (Offline)",
    }
}

fn risk_str(risk: RiskLevel) -> &'static str {
    match risk {
        RiskLevel::Safe => "safe",
        RiskLevel::Caution => "caution",
        RiskLevel::Suspicious => "suspicious",
    }
}

fn open_link_confirm_on_ui(app: &AppWindow, capture: &VerificationCapture) {
    let Some(url) = capture.activation_url.clone() else {
        return;
    };
    if let Some(ctx) = BRIDGE.get() {
        *ctx.pending_link.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.clone());
    }
    let ui = app.global::<OtpLinkConfirmUi>();
    ui.set_service_name(capture.service_name.clone().into());
    ui.set_sender_email(capture.sender_email.clone().into());
    ui.set_button_text(
        capture
            .activation_button_text
            .clone()
            .unwrap_or_default()
            .into(),
    );
    ui.set_is_button_box(capture.activation_is_button_box);
    ui.set_activation_url(url.into());
    ui.set_activation_domain(
        capture
            .activation_domain
            .clone()
            .unwrap_or_default()
            .into(),
    );
    ui.set_risk_level(risk_str(capture.risk_level).into());
    ui.set_risk_reason(capture.risk_reason.clone().unwrap_or_default().into());
    ui.set_action_intent(format!("{:?}", capture.action_intent).into());
    ui.set_open(true);
}

fn push_history_snapshot(ctx: &Arc<BridgeContext>, snapshot: Vec<RecentCapture>) {
    let weak = ctx.app.clone();
    let _ = weak.upgrade_in_event_loop(move |app| {
        let rows: Vec<OtpHistoryItem> = snapshot
            .iter()
            .map(|r| {
                let cap = &r.capture;
                let has_code = cap.code.is_some();
                let has_link = cap.activation_url.is_some();
                let kind = if has_code && has_link {
                    "Code + Link"
                } else if has_code {
                    "OTP Code"
                } else {
                    "Activation Link"
                };
                let summary = cap
                    .code
                    .clone()
                    .or_else(|| cap.activation_domain.clone())
                    .unwrap_or_else(|| "Verified".to_owned());
                let time = chrono::DateTime::from_timestamp_millis(r.captured_at_ms)
                    .map(|dt| dt.format("%H:%M:%S").to_string())
                    .unwrap_or_default();
                OtpHistoryItem {
                    service: cap.service_name.clone().into(),
                    kind: kind.into(),
                    summary: summary.into(),
                    risk: risk_str(cap.risk_level).into(),
                    time: time.into(),
                    has_code,
                    code: cap.code.clone().unwrap_or_default().into(),
                    has_link,
                    url: cap.activation_url.clone().unwrap_or_default().into(),
                    sender: cap.sender_email.clone().into(),
                    button_text: cap.activation_button_text.clone().unwrap_or_default().into(),
                    is_button_box: cap.activation_is_button_box,
                    risk_reason: cap.risk_reason.clone().unwrap_or_default().into(),
                }
            })
            .collect();
        app.global::<OtpCaptureUi>()
            .set_history(ModelRc::new(VecModel::from(rows)));
    });
}

fn show_otp_toast(
    ctx: &Arc<BridgeContext>,
    capture: &VerificationCapture,
    title: &str,
    body: &str,
) {
    let host = ctx
        .notification_host
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(host) = host else { return };

    let mut actions = Vec::new();
    if capture.code.is_some() {
        actions.push((Act::OtpCopy, "Copy code".to_owned()));
        actions.push((Act::OtpAutoType, "Auto-Type".to_owned()));
    }
    if capture.activation_url.is_some() {
        actions.push((Act::OtpReviewLink, "Review link".to_owned()));
    }

    let alert = Alert {
        id: AlertId::Otp {
            message_id: capture.message_id,
        },
        count: 1,
        title: format!("KeyMail · {title}"),
        body: body.to_owned(),
        preview: capture.risk_reason.clone(),
        account: None,
        received_at: chrono::Utc::now().timestamp_millis(),
        sound: false,
        expires_at: Some(chrono::Utc::now().timestamp_millis() + 90_000),
        open: Route {
            account_id: capture.account_id,
            thread_id: capture.thread_id,
            message_id: Some(capture.message_id),
            event: None,
        },
        actions,
    };

    ctx.runtime.spawn(async move {
        let _ = host.show(vec![alert]).await;
    });
}

struct KeyMailHost {
    ctx: Arc<BridgeContext>,
    capture: VerificationCapture,
}

impl OtpHostAdapter for KeyMailHost {
    fn live_theme(&self) -> OrbTheme {
        *self.ctx.cached_theme.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn on_review_link(&self, capture: &VerificationCapture) {
        let cap = capture.clone();
        let weak = self.ctx.app.clone();
        let _ = weak.upgrade_in_event_loop(move |app| {
            open_link_confirm_on_ui(&app, &cap);
        });
    }

    fn on_toast(&self, title: &str, body: &str) {
        show_otp_toast(&self.ctx, &self.capture, title, body);
    }
}

fn project_config_to_ui(app: &AppWindow, cfg: &OtpCaptureConfig) {
    let ui = app.global::<OtpCaptureUi>();
    ui.set_enabled(cfg.enabled);
    ui.set_capture_codes(cfg.capture_codes);
    ui.set_capture_links(cfg.capture_links);
    ui.set_detection_mode_index(match cfg.detection_mode {
        DetectionMode::Hybrid => 0,
        DetectionMode::AiOnly => 1,
        DetectionMode::LocalOnly => 2,
    });
    ui.set_code_action_index(match cfg.code_action {
        CodeAction::AutoCopy => 0,
        CodeAction::CopyOnClick => 1,
        CodeAction::AutoType => 2,
    });
    ui.set_secret_clipboard(cfg.secret_clipboard);
    ui.set_clipboard_clear_index(match cfg.clipboard_clear_secs {
        0 => 0,
        1..=40 => 1,
        41..=90 => 2,
        _ => 3,
    });
    ui.set_require_link_confirmation(cfg.require_link_confirmation);
    ui.set_cursor_orb_enabled(cfg.cursor_orb_enabled);
    ui.set_cursor_orb_action_index(match cfg.cursor_orb_action {
        OrbAction::AutoType => 0,
        OrbAction::CopyOnly => 1,
    });
    ui.set_auto_type_speed_index(cfg.auto_type_speed.to_index());
    ui.set_auto_type_browsers_only(cfg.auto_type_browsers_only);
    ui.set_sound_style_index(cfg.sound_style.to_index());
    ui.set_ai_provider_index(cfg.ai_provider.to_index());
    ui.set_ai_base_url(cfg.ai_base_url.clone().into());
    ui.set_ai_model(cfg.ai_model.clone().into());
    ui.set_ai_key_saved(secret::has_api_key());
    ui.set_engine_badge(engine_badge_text(cfg).into());
    ui.set_current_version(APP_VERSION.into());
}

fn read_config_from_ui(app: &AppWindow, base: &OtpCaptureConfig) -> OtpCaptureConfig {
    let ui = app.global::<OtpCaptureUi>();
    let mut cfg = base.clone();
    cfg.enabled = ui.get_enabled();
    cfg.capture_codes = ui.get_capture_codes();
    cfg.capture_links = ui.get_capture_links();
    cfg.detection_mode = match ui.get_detection_mode_index() {
        1 => DetectionMode::AiOnly,
        2 => DetectionMode::LocalOnly,
        _ => DetectionMode::Hybrid,
    };
    cfg.ai_source = AiSource::DedicatedApi;
    cfg.code_action = match ui.get_code_action_index() {
        1 => CodeAction::CopyOnClick,
        2 => CodeAction::AutoType,
        _ => CodeAction::AutoCopy,
    };
    cfg.clipboard_clear_secs = match ui.get_clipboard_clear_index() {
        0 => 0,
        1 => 30,
        3 => 120,
        _ => 60,
    };
    cfg.require_link_confirmation = ui.get_require_link_confirmation();
    cfg.cursor_orb_enabled = ui.get_cursor_orb_enabled();
    cfg.cursor_orb_action = match ui.get_cursor_orb_action_index() {
        1 => OrbAction::CopyOnly,
        _ => OrbAction::AutoType,
    };
    cfg.auto_type_speed = AutoTypeSpeed::from_index(ui.get_auto_type_speed_index());
    cfg.auto_type_browsers_only = ui.get_auto_type_browsers_only();
    cfg.sound_style = SoundStyle::from_index(ui.get_sound_style_index());
    cfg.ai_provider = AiProvider::from_index(ui.get_ai_provider_index());
    cfg.ai_base_url = ui.get_ai_base_url().to_string();
    cfg.ai_model = ui.get_ai_model().to_string();
    cfg
}

fn current_config(ctx: &BridgeContext) -> OtpCaptureConfig {
    ctx.engine
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .config
        .clone()
}

fn save_config(ctx: &BridgeContext, cfg: OtpCaptureConfig) {
    let dir = ctx.data_dir.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let _ = cfg.save(&dir);
    ctx.engine
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .config = cfg;
}

fn record_and_dispatch(ctx: &Arc<BridgeContext>, report: AnalysisReport) {
    let (cfg, snapshot) = {
        let mut engine = ctx.engine.lock().unwrap_or_else(|e| e.into_inner());
        engine.record(&report);
        (engine.config.clone(), engine.recent())
    };
    push_history_snapshot(ctx, snapshot);
    refresh_cached_theme(ctx);
    let host: Arc<dyn OtpHostAdapter> = Arc::new(KeyMailHost {
        ctx: Arc::clone(ctx),
        capture: report.capture.clone(),
    });
    dispatch_with_host(&report.capture, &cfg, &host);
}

fn spawn_update_check(ctx: Arc<BridgeContext>, manual: bool) {
    let weak = ctx.app.clone();
    let _ = weak.upgrade_in_event_loop(move |app| {
        let ui = app.global::<OtpCaptureUi>();
        ui.set_update_checking(true);
        if manual {
            ui.set_update_status("Checking GitHub releases…".into());
        }
    });

    let runtime = ctx.runtime.clone();
    runtime.spawn(async move {
        let result = updater::check_latest_release(APP_VERSION).await;
        match result {
            Ok(info) => {
                let available = info.update_available && info.download_url.is_some();
                let latest = info.latest_version.clone();
                *ctx.latest_update.lock().unwrap_or_else(|e| e.into_inner()) = Some(info);
                let weak = ctx.app.clone();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let ui = app.global::<OtpCaptureUi>();
                    ui.set_update_checking(false);
                    ui.set_update_available(available);
                    ui.set_update_latest_version(latest.clone().into());
                    if available {
                        ui.set_update_status(
                            format!("Update available: v{latest} — click Update Silently to install.")
                                .into(),
                        );
                    } else if manual {
                        ui.set_update_status(
                            format!("You're up to date (v{APP_VERSION}).").into(),
                        );
                    }
                });
            }
            Err(err) => {
                let weak = ctx.app.clone();
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let ui = app.global::<OtpCaptureUi>();
                    ui.set_update_checking(false);
                    if manual {
                        ui.set_update_status(format!("Update check failed: {err}").into());
                    }
                });
            }
        }
    });
}

/// Called from `src/notifications.rs` when the user clicks a Smart Capture button on a Windows toast.
pub(crate) fn handle_toast_action(message_id: i64, act: Act) {
    let Some(ctx) = BRIDGE.get().cloned() else {
        return;
    };
    let (capture, cfg) = {
        let mut engine = ctx.engine.lock().unwrap_or_else(|e| e.into_inner());
        (engine.latest_by_message(message_id), engine.config.clone())
    };
    let Some(capture) = capture else { return };

    match act {
        Act::OtpCopy => {
            if let Some(code) = &capture.code {
                if clipboard::copy_code(code, cfg.secret_clipboard, cfg.clipboard_clear_secs)
                    .is_ok()
                {
                    sounds::play(cfg.sound_style, SoundEvent::ActionSuccess, cfg.sound_volume);
                }
            }
        }
        Act::OtpAutoType => {
            if let Some(code) = &capture.code {
                let code = code.clone();
                let speed = cfg.auto_type_speed;
                let browsers_only = cfg.auto_type_browsers_only;
                let press_enter = cfg.auto_type_press_enter;
                let style = cfg.sound_style;
                let vol = cfg.sound_volume;
                std::thread::spawn(move || {
                    let _ =
                        otp_capture::autotype::type_text(&code, speed, browsers_only, press_enter);
                    sounds::play(style, SoundEvent::ActionSuccess, vol);
                });
            }
        }
        Act::OtpReviewLink => {
            crate::notifications::raise(None);
            let weak = ctx.app.clone();
            let _ = weak.upgrade_in_event_loop(move |app| {
                open_link_confirm_on_ui(&app, &capture);
            });
        }
        _ => {}
    }
}

/// Installs Slint UI callbacks early during startup (before accounts load, so Playground works immediately).
pub(crate) fn install(
    app: &AppWindow,
    _state: &std::rc::Rc<std::cell::RefCell<crate::InboxState>>,
    runtime: &tokio::runtime::Handle,
) {
    let default_dir = default_config_dir();
    let cfg = OtpCaptureConfig::load(&default_dir);
    let ctx = Arc::new(BridgeContext {
        engine: Mutex::new(OtpCaptureEngine::new(cfg.clone())),
        data_dir: Mutex::new(default_dir),
        app: app.as_weak(),
        runtime: runtime.clone(),
        notification_host: Mutex::new(None),
        pending_link: Mutex::new(None),
        cached_theme: Mutex::new(live_orb_theme(app)),
        latest_update: Mutex::new(None),
    });
    let _ = BRIDGE.set(Arc::clone(&ctx));

    project_config_to_ui(app, &cfg);

    let ui = app.global::<OtpCaptureUi>();

    // Save settings
    {
        let ctx = Arc::clone(&ctx);
        ui.on_save_settings(move || {
            let Some(app) = ctx.app.upgrade() else { return };
            let updated = read_config_from_ui(&app, &current_config(&ctx));
            save_config(&ctx, updated.clone());
            app.global::<OtpCaptureUi>()
                .set_engine_badge(engine_badge_text(&updated).into());
        });
    }

    // Provider preset switch
    {
        let ctx = Arc::clone(&ctx);
        ui.on_provider_changed(move |idx| {
            let Some(app) = ctx.app.upgrade() else { return };
            let provider = AiProvider::from_index(idx);
            let ui = app.global::<OtpCaptureUi>();
            ui.set_ai_base_url(provider.default_base_url().into());
            ui.set_ai_model(provider.default_model().into());
            let updated = read_config_from_ui(&app, &current_config(&ctx));
            save_config(&ctx, updated);
            ui.set_ai_status("".into());
        });
    }

    // Save API key in Windows Credential Manager
    {
        let ctx = Arc::clone(&ctx);
        ui.on_save_api_key(move |key| {
            let Some(app) = ctx.app.upgrade() else { return };
            let ui = app.global::<OtpCaptureUi>();
            match secret::save_api_key(key.as_str()) {
                Ok(()) => {
                    ui.set_ai_key_saved(secret::has_api_key());
                    ui.set_ai_status("API key saved securely in Windows Credential Manager.".into());
                    ui.set_ai_status_kind("ok".into());
                }
                Err(err) => {
                    ui.set_ai_status(err.into());
                    ui.set_ai_status_kind("err".into());
                }
            }
        });
    }

    // Clear API key
    {
        let ctx = Arc::clone(&ctx);
        ui.on_clear_api_key(move || {
            let Some(app) = ctx.app.upgrade() else { return };
            let ui = app.global::<OtpCaptureUi>();
            let _ = secret::clear_api_key();
            ui.set_ai_key_saved(false);
            ui.set_ai_status("API key removed.".into());
            ui.set_ai_status_kind("".into());
        });
    }

    // Test AI API Connection
    {
        let ctx = Arc::clone(&ctx);
        ui.on_test_ai_connection(move || {
            let Some(app) = ctx.app.upgrade() else { return };
            let cfg = read_config_from_ui(&app, &current_config(&ctx));
            save_config(&ctx, cfg.clone());
            let ui = app.global::<OtpCaptureUi>();
            ui.set_ai_testing(true);
            ui.set_ai_status("Connecting…".into());
            ui.set_ai_status_kind("".into());
            let key = secret::load_api_key();
            let weak = ctx.app.clone();
            ctx.runtime.spawn(async move {
                let res = otp_capture::ai_analyzer::test_connection(&cfg, key.as_deref()).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let ui = app.global::<OtpCaptureUi>();
                    ui.set_ai_testing(false);
                    match res {
                        Ok(ms) => {
                            ui.set_ai_status(format!("Connected successfully ({ms} ms)!").into());
                            ui.set_ai_status_kind("ok".into());
                        }
                        Err(err) => {
                            ui.set_ai_status(err.into());
                            ui.set_ai_status_kind("err".into());
                        }
                    }
                });
            });
        });
    }

    // Preview micro-sound
    {
        let ctx = Arc::clone(&ctx);
        ui.on_preview_sound(move || {
            let cfg = current_config(&ctx);
            sounds::play(cfg.sound_style, SoundEvent::CodeCaptured, cfg.sound_volume);
        });
    }

    // Interactive Test Playground mock emails
    {
        let ctx = Arc::clone(&ctx);
        ui.on_run_mock_test(move |scenario| {
            let idx = match scenario.as_str() {
                "otp_ar" => 0,
                "otp_en" => 1,
                "button_link" => 2,
                "phishing_link" => 3,
                _ => 1,
            };
            let ctx = Arc::clone(&ctx);
            let email = mock_email(idx, "");
            let cfg = current_config(&ctx);
            let runtime = ctx.runtime.clone();
            runtime.spawn(async move {
                let report = analyze_email(&cfg, &email, |_, _| async {
                    Err("Dedicated API only".to_owned())
                })
                .await;
                if let Some(report) = report {
                    let cap = &report.capture;
                    let engine_label = if report.used_ai { "AI" } else { "Local" };
                    let summary = format!(
                        "Detected via {engine_label} ({} ms) — Service: {} | Code: {} | Link: {} | Risk: {:?}",
                        report.elapsed_ms,
                        cap.service_name,
                        cap.code.as_deref().unwrap_or("—"),
                        cap.activation_domain.as_deref().unwrap_or("—"),
                        cap.risk_level
                    );
                    let weak = ctx.app.clone();
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        app.global::<OtpCaptureUi>().set_last_result(summary.into());
                    });
                    record_and_dispatch(&ctx, report);
                } else {
                    let weak = ctx.app.clone();
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        app.global::<OtpCaptureUi>()
                            .set_last_result("No verification code or link detected.".into());
                    });
                }
            });
        });
    }

    // Copy from Recent Captures history
    {
        let ctx = Arc::clone(&ctx);
        ui.on_copy_history_code(move |code| {
            let cfg = current_config(&ctx);
            if clipboard::copy_code(code.as_str(), cfg.secret_clipboard, cfg.clipboard_clear_secs)
                .is_ok()
            {
                sounds::play(cfg.sound_style, SoundEvent::ActionSuccess, cfg.sound_volume);
            }
        });
    }

    // Review link from Recent Captures history
    {
        let ctx = Arc::clone(&ctx);
        ui.on_review_history_link(move |idx| {
            let Some(app) = ctx.app.upgrade() else { return };
            let found = ctx
                .engine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .recent()
                .get(idx as usize)
                .map(|r| r.capture.clone());
            if let Some(cap) = found {
                open_link_confirm_on_ui(&app, &cap);
            }
        });
    }

    // Check for Updates button
    {
        let ctx = Arc::clone(&ctx);
        ui.on_check_for_updates(move || {
            spawn_update_check(Arc::clone(&ctx), true);
        });
    }

    // Install Update Silently button
    {
        let ctx = Arc::clone(&ctx);
        ui.on_install_update(move || {
            let url = ctx
                .latest_update
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .and_then(|u| u.download_url.clone());
            let Some(url) = url else { return };
            let weak = ctx.app.clone();
            let _ = weak.upgrade_in_event_loop(move |app| {
                let ui = app.global::<OtpCaptureUi>();
                ui.set_update_installing(true);
                ui.set_update_status("Downloading KeyMail-Setup.exe…".into());
            });
            ctx.runtime.spawn(async move {
                match updater::download_and_silent_install(&url).await {
                    Ok(_) => {
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            app.global::<OtpCaptureUi>().set_update_status(
                                "Installing silently — KeyMail will relaunch automatically.".into(),
                            );
                        });
                    }
                    Err(err) => {
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            let ui = app.global::<OtpCaptureUi>();
                            ui.set_update_installing(false);
                            ui.set_update_status(format!("Update failed: {err}").into());
                        });
                    }
                }
            });
        });
    }

    // Safe Activation Link Confirmation dialog actions
    {
        let confirm = app.global::<OtpLinkConfirmUi>();
        let ctx_open = Arc::clone(&ctx);
        confirm.on_confirm_open(move || {
            let url = ctx_open
                .pending_link
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(url) = url
                && (url.starts_with("https://") || url.starts_with("http://"))
            {
                let _ = webbrowser::open(&url);
            }
        });
        let ctx_cancel = Arc::clone(&ctx);
        confirm.on_cancel(move || {
            *ctx_cancel
                .pending_link
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        });
    }
}

/// Called once `Core` is ready: rebinds config dir, starts background email watcher, and schedules periodic auto-updates.
pub(crate) fn core_ready(
    app: &AppWindow,
    runtime: &tokio::runtime::Handle,
    core: Arc<Core>,
    notification_host: Option<Arc<dyn NotificationHost>>,
    data_dir: &std::path::Path,
) {
    if CORE_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let Some(ctx) = BRIDGE.get().cloned() else {
        return;
    };
    *ctx.notification_host
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = notification_host;
    *ctx.data_dir.lock().unwrap_or_else(|e| e.into_inner()) = data_dir.to_path_buf();

    let cfg = OtpCaptureConfig::load(data_dir);
    ctx.engine
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .config = cfg.clone();
    project_config_to_ui(app, &cfg);

    // 1. Built-in silent periodic auto-updater: initial check after 5s, then every 60 minutes.
    let ctx_upd = Arc::clone(&ctx);
    runtime.spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        spawn_update_check(Arc::clone(&ctx_upd), false);
        loop {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            spawn_update_check(Arc::clone(&ctx_upd), false);
        }
    });

    // 2. Background watcher scanning newly synced unread inbox messages.
    let ctx_watch = Arc::clone(&ctx);
    runtime.spawn(async move {
        let mut seen: HashSet<i64> = HashSet::new();
        let mut primed = false;
        loop {
            let cfg = current_config(&ctx_watch);
            if cfg.enabled
                && let Ok(accounts) = core.list_accounts().await
            {
                let account_ids: Vec<i64> = accounts
                    .into_iter()
                    .map(|a| a.id)
                    .filter(|id| cfg.is_account_included(*id))
                    .collect();
                if !account_ids.is_empty()
                    && let Ok(page) = core
                        .list_messages_for_accounts(
                            View::Inbox,
                            None,
                            account_ids,
                            None,
                            None,
                            flectar_mail_core::MessagePageRequest {
                                cursor: None,
                                limit: 25,
                                order: ListOrder::NewestFirst,
                            },
                        )
                        .await
                {
                    if !primed {
                        for m in &page.messages {
                            seen.insert(m.id);
                        }
                        primed = true;
                    } else {
                        for m in page.messages {
                            if seen.contains(&m.id) || m.is_read || m.is_outgoing || m.is_draft {
                                seen.insert(m.id);
                                continue;
                            }
                            if let Ok(Some(detail)) = core.get_stored_body(m.id).await {
                                seen.insert(m.id);
                                if cfg.is_sender_ignored(&detail.from.email) {
                                    continue;
                                }
                                let email = EmailInput {
                                    account_id: detail.account_id,
                                    message_id: detail.id,
                                    thread_id: Some(detail.thread_id),
                                    sender_name: detail.from.name.clone().unwrap_or_default(),
                                    sender_email: detail.from.email.clone(),
                                    subject: detail.subject.clone(),
                                    text_body: detail.text_body.clone(),
                                    html_body: detail.html_body.clone(),
                                };
                                let report = analyze_email(&cfg, &email, |_, _| async {
                                    Err("Dedicated API only".to_owned())
                                })
                                .await;
                                if let Some(report) = report {
                                    record_and_dispatch(&ctx_watch, report);
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });
}

fn default_config_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("KeyMail")
}
