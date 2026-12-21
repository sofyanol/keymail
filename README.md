<div align="center">

<img src="assets/banner.jpg" alt="KeyMail — Native Rust + Slint Email Client with Smart Verification Capture" width="100%" />

# ✦ KeyMail

**Fast, ultra-clean native Rust + Slint email client supercharged with Smart Verification Capture (Arabic & English OTP, Floating Cursor Orb, Unicode Auto-Type, HTML Button-Box Link Detection & Phishing Protection).**

<p>
  <a href="https://github.com/sofyanol/keymail/releases/latest/download/KeyMail-Setup.exe">
    <img src="https://img.shields.io/badge/DOWNLOAD-KeyMail--Setup.exe-10B981?style=for-the-badge&logo=windows&logoColor=white" alt="Download KeyMail-Setup.exe" />
  </a>
  <a href="https://github.com/sofyanol/keymail/releases/latest">
    <img src="https://img.shields.io/github/v/release/sofyanol/keymail?style=for-the-badge&color=0F172A&label=RELEASE&include_prereleases" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/STACK-Rust%20%2B%20Slint%20%2B%20Blitz%20%2B%20AI-F59E0B?style=for-the-badge&logo=rust&logoColor=white" alt="Tech Stack" />
  <a href="https://www.paypal.com/ncp/payment/HZXA4F94TEA2A">
    <img src="https://img.shields.io/badge/SUPPORT-PayPal-0070BA?style=for-the-badge&logo=paypal&logoColor=white" alt="Support via PayPal" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/LICENSE-AGPL--3.0--only-334155?style=for-the-badge" alt="AGPL-3.0-only License" />
  </a>
</p>

</div>

---

## Why ✦ KeyMail?

Every time you log in somewhere, you switch windows, wait for an email, squint at a code, copy it manually, switch back, and paste. **✦ KeyMail** keeps your native Rust email experience blazing fast and handles verification codes and activation links intelligently, safely, and automatically.

| Feature | Traditional Mail Clients | ✦ KeyMail |
| :--- | :--- | :--- |
| **Runtime & Speed** | Heavy Electron / WebView wrappers | Native **Rust + Slint + Blitz** |
| **OTP Detection** | Manual reading & copying | Instant **Arabic & English OTP** (`٠١٢٣ → 0123`) |
| **HTML Button Links** | Often missed or buried in tables | Extracts styled **HTML button-box** & VML links |
| **Auto-Type & Orb** | Switch apps, highlight, Ctrl+C, Ctrl+V | **Floating Cursor Orb** (`WS_EX_NOACTIVATE`) + smooth Unicode `SendInput` |
| **Phishing Safety** | One accidental click activates wrong signup | **Mandatory Safe Link Confirmation** (sender vs domain check) |
| **AI Smart Engine** | Separate complex menus or none | **Unified Smart Capture tab** (OpenAI, Gemini, Claude, OpenRouter, Ollama) |
| **Updates & Install** | Multiple confusing binaries | **One installer (`KeyMail-Setup.exe`)** + silent auto-updater + UniGetUI support |
| **Upgrade-Proof Code** | Deep hacks break on every upstream update | Isolated standalone **`crates/otp-capture`** crate |

---

## Visual Showcase

### Floating Cursor Orb & Animated Auto-Type
A sleek, non-focus-stealing orb floats gently beneath your cursor whenever a verification code arrives. One click types the code smoothly character-by-character using Unicode `SendInput` — identical on Arabic and English keyboard layouts, with instant `Esc` abort and automatic browser allow-listing.

<p align="center">
  <img src="assets/showcase-orb.jpg" alt="KeyMail Floating Cursor Orb and Animated Auto-Type" width="92%" />
</p>

### Safe Activation Link Confirmation
When an email contains a styled HTML activation button or magic login link, **✦ KeyMail** never opens it blindly. A native confirmation dialog displays the sender, button label, destination domain, and HTTPS/domain-match risk status so you never accidentally activate someone else's registration or fall for a phishing link.

<p align="center">
  <img src="assets/showcase-safety.jpg" alt="KeyMail Safe Activation Link Confirmation Dialog" width="92%" />
</p>

---

## 30-Second Quick Start

1. Download the **single Windows installer**: [**`KeyMail-Setup.exe`**](https://github.com/sofyanol/keymail/releases/latest/download/KeyMail-Setup.exe)
2. Run it — per-user install (no admin prompt required), Start Menu & Desktop shortcuts included, crisp custom **KeyMail** icon, and full **UniGetUI / WinGet** uninstall/update metadata.
3. Want to try Smart Capture right away **without adding an email account**? Click **`Smart Capture & Test Playground`** on the welcome screen, run the mock Arabic/English OTP or phishing button scenarios, and watch the Floating Cursor Orb and Safe Confirmation Dialog in action!
4. Optional: open **Settings → Smart Capture** to connect your API key (OpenAI, Google Gemini, Anthropic Claude, OpenRouter, local Ollama, or any OpenAI-compatible endpoint). Keys are stored encrypted in **Windows Credential Manager**.

### Built-In Silent Auto-Updater
**✦ KeyMail** automatically checks `github.com/sofyanol/keymail/releases/latest` 5 seconds after startup and every hour while idle. Updates download safely to a `.tmp` file, atomically rename, and install silently with `/S` before relaunching automatically.

---

## Reusable `crates/otp-capture` Engine

All Smart Verification Capture logic lives in the clean, UI-agnostic Rust crate [`crates/otp-capture`](crates/otp-capture/README.md) with a tiny 3-method **`OtpHostAdapter`** trait:

- `live_theme(&self) -> OrbTheme` — mirrors the host app's theme automatically
- `on_review_link(&self, capture: &VerificationCapture)` — displays the safe confirmation dialog
- `on_toast(&self, title: &str, body: &str)` — posts a native notification

That means:
- Updating **✦ KeyMail** from upstream `flectar/mail` stays clean and painless using:
  ```powershell
  .\scripts\sync-upstream.ps1
  ```
- You can drop `crates/otp-capture` into **any other Rust email client** in ~20 lines of code.

---

## Attribution, License & Trademark Notice

- **License:** Distributed under **`AGPL-3.0-only`** (see [LICENSE](LICENSE)), preserving all upstream copyright notices.
- **Derivation & Non-Endorsement Notice:** **✦ KeyMail** is an independent open-source fork derived from **[Flectar Mail](https://github.com/flectar/mail)** (`flectar/mail`). It uses a distinct name (`KeyMail`), distinct app icon, distinct application identifiers (`Sofyanol.KeyMail`), and independent update channels. KeyMail is **not produced, sponsored, certified, or supported by Flectar**.

---

<div align="center">

Made with ❤️ by [**sofyanol**](https://github.com/sofyanol) · If KeyMail saves you time every day, consider supporting its development on [**PayPal**](https://www.paypal.com/ncp/payment/HZXA4F94TEA2A).

</div>
