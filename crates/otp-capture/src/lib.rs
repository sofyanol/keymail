//! Isolated Smart Verification Capture engine for OTP codes and activation links.
//!
//! Designed as a standalone crate so the fork's core feature stays cleanly separated from
//! upstream `flectar/mail` code and survives future upstream merges smoothly.

pub mod ai_analyzer;
pub mod autotype;
pub mod clipboard;
pub mod config;
pub mod cursor_orb;
pub mod engine;
pub mod html_extract;
pub mod local_analyzer;
pub mod secret;
pub mod sounds;
pub mod updater;

pub use config::{
    AiProvider, AiSource, AutoTypeSpeed, CodeAction, DetectionMode, OrbAction, OtpCaptureConfig,
    SoundStyle,
};
pub use cursor_orb::{OrbColor, OrbPayload, OrbTheme};
pub use engine::{
    AnalysisReport, OtpCaptureEngine, OtpHostAdapter, RecentCapture, analyze_email,
    dispatch_with_host, mock_email,
};
pub use local_analyzer::{ActionIntent, EmailInput, RiskLevel, VerificationCapture};
pub use sounds::SoundEvent;
