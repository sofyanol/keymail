# `otp-capture` — Drop-in Smart Verification Capture Engine

`otp-capture` is a **100% host-agnostic Rust crate** with zero dependency on Velo (or any UI toolkit). You can drop it directly into **any** Rust email client — **Tauri**, **Slint**, **Qt/QML**, **Iced**, **egui**, or a headless **IMAP** daemon — in under 20 lines of code!

## What's Included

- **Multilingual Heuristic + AI Analyzer** (`local_analyzer.rs`, `ai_analyzer.rs`): Arabic & English OTP extraction, Eastern Arabic digit normalization (`٠١٢٣ → 0123`), HTML CTA button-box extraction (`<a>`, Outlook `<v:roundrect>`), phishing & non-HTTPS guardrails, and hybrid mode supporting **OpenAI, Google Gemini, Anthropic Claude, OpenRouter, Ollama (100% local), and custom OpenAI-compatible servers**.
- **Floating Cursor Orb** (`cursor_orb.rs`): Non-focus-stealing Win32 layered popup (`WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TOPMOST`) rendered at 60fps with ease-out pop-in, countdown ring, hover highlight, checkmark flash, and dynamic `OrbTheme` color injection.
- **Unicode Auto-Type & Secret Clipboard** (`autotype.rs`, `clipboard.rs`): Layout-independent `KEYEVENTF_UNICODE` typing (immune to Arabic/English keyboard layout switches), browser-only safety guard, instant `Esc` abort, and Windows clipboard-history / cloud-sync exclusion.
- **Pure-Rust Micro-Sound Synthesizer** (`sounds.rs`): `Modern Glass` & `Soft Warm` chimes synthesized in memory as 44.1 kHz PCM WAV (zero external audio files).
- **Windows Credential Manager & Auto-Updater** (`secret.rs`, `updater.rs`).

## Quick Integration Into Any Rust Email Client

### 1. Implement `OtpHostAdapter` (3 tiny callbacks)

```rust
use otp_capture::{OtpHostAdapter, OrbTheme, VerificationCapture};

struct MyMailHost;

impl OtpHostAdapter for MyMailHost {
    fn live_theme(&self) -> OrbTheme {
        OrbTheme::default() // Pass your app's live colors & reduced-motion preference!
    }
    fn on_review_link(&self, capture: &VerificationCapture) {
        // Show your app's safe confirmation modal before opening capture.activation_url
    }
    fn on_toast(&self, title: &str, body: &str) {
        // Forward to your app's native notification system
    }
}
```

### 2. Feed Incoming Emails Into the Pipeline

```rust
use otp_capture::{analyze_email, dispatch_with_host, EmailInput, OtpCaptureConfig};

let cfg = OtpCaptureConfig::default();
let email = EmailInput {
    sender_name: "GitHub".into(),
    sender_email: "noreply@github.com".into(),
    subject: "Verification code".into(),
    text_body: Some("Your verification code is 739412.".into()),
    ..Default::default()
};

if let Some(report) = analyze_email(&cfg, &email, |_, _| async { Err("local only".into()) }).await {
    dispatch_with_host(&report.capture, &cfg, &MyMailHost);
}
```

## Individual Primitives

1. **`analyze_email(&cfg, &input, fallback)`** — Full hybrid/AI/local verification detector.
2. **`cursor_orb::show(OrbPayload { theme, .. }, on_click)`** — Show the non-focus-stealing floating pill next to the mouse cursor.
3. **`autotype::type_text(code, speed, browsers_only, press_enter)`** — Smooth Unicode character-by-character injection (with `velo.exe` and major browsers allowed by default).
4. **`clipboard::copy_code(code, secret_mode, clear_after_secs)`** — Secret clipboard copy excluded from `Win+V` history and cloud sync.
5. **`sounds::play(style, event, volume)`** — Gentle asynchronous synthesized micro-sound.

## License

Apache-2.0 — embed freely in open-source or commercial desktop clients.
