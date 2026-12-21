//! Multilingual (Arabic + English) heuristic OTP & Activation Link analyzer.

use crate::html_extract::{ExtractedLink, extract_links, html_to_plain_text, normalize_digits};
use serde::{Deserialize, Serialize};

/// Input email snapshot fed into both local and AI analyzers.
#[derive(Debug, Clone, Default)]
pub struct EmailInput {
    pub account_id: i64,
    pub message_id: i64,
    pub thread_id: Option<i64>,
    pub sender_name: String,
    pub sender_email: String,
    pub subject: String,
    pub text_body: Option<String>,
    pub html_body: Option<String>,
}

impl EmailInput {
    /// Clean normalized visible text derived from plain-text and/or HTML body.
    pub fn visible_text(&self) -> String {
        if let Some(text) = &self.text_body {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                return normalize_digits(trimmed);
            }
        }
        if let Some(html) = &self.html_body {
            return html_to_plain_text(html);
        }
        String::new()
    }

    pub fn links(&self) -> Vec<ExtractedLink> {
        extract_links(self.html_body.as_deref(), self.text_body.as_deref())
    }

    pub fn sender_domain(&self) -> Option<String> {
        let addr = self.sender_email.trim().to_ascii_lowercase();
        addr.rsplit_once('@')
            .map(|(_, d)| d.trim_matches('>').to_owned())
            .filter(|d| d.contains('.'))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ActionIntent {
    Login,
    Registration,
    PasswordReset,
    AccountVerification,
    #[default]
    Unknown,
}

impl ActionIntent {
    pub fn label(self) -> &'static str {
        match self {
            Self::Login => "Sign-in / Login",
            Self::Registration => "New Account Registration",
            Self::PasswordReset => "Password Reset",
            Self::AccountVerification => "Email / Account Verification",
            Self::Unknown => "Verification",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum RiskLevel {
    #[default]
    Safe,
    Caution,
    Suspicious,
}

/// Structured result of analyzing a single email.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationCapture {
    pub account_id: i64,
    pub message_id: i64,
    pub thread_id: Option<i64>,
    pub service_name: String,
    pub sender_email: String,
    pub subject: String,
    pub code: Option<String>,
    pub activation_url: Option<String>,
    pub activation_domain: Option<String>,
    pub activation_button_text: Option<String>,
    pub activation_is_button_box: bool,
    pub action_intent: ActionIntent,
    pub expires_in_minutes: Option<u32>,
    pub risk_level: RiskLevel,
    pub risk_reason: Option<String>,
    /// Confidence in 0.0..=1.0.
    pub confidence: f32,
}

const POSITIVE_CODE_KEYWORDS: &[&str] = &[
    "verification code",
    "verify code",
    "security code",
    "login code",
    "sign-in code",
    "sign in code",
    "signin code",
    "one-time",
    "one time",
    "otp",
    "passcode",
    "2fa",
    "two-factor",
    "two factor",
    "authentication code",
    "auth code",
    "confirmation code",
    "confirm code",
    "your code",
    "code is",
    "code:",
    "pin is",
    "رمز التحقق",
    "كود التحقق",
    "رمز التاكيد",
    "رمز التأكيد",
    "كود التاكيد",
    "كود التأكيد",
    "رمز الدخول",
    "كود الدخول",
    "رمز الامان",
    "رمز الأمان",
    "الرمز السري",
    "كلمة المرور لمرة واحدة",
    "كلمه المرور لمره واحده",
    "رمز التفعيل",
    "كود التفعيل",
    "رمزك هو",
    "كودك هو",
];

const POSITIVE_LINK_KEYWORDS: &[&str] = &[
    "verify email",
    "verify your email",
    "verify account",
    "verify your account",
    "confirm email",
    "confirm your email",
    "confirm account",
    "confirm your account",
    "confirm registration",
    "activate account",
    "activate your account",
    "activate email",
    "complete registration",
    "complete sign",
    "magic link",
    "sign in to",
    "log in to",
    "reset password",
    "reset your password",
    "تأكيد البريد",
    "تاكيد البريد",
    "تأكيد الحساب",
    "تاكيد الحساب",
    "تفعيل الحساب",
    "تفعيل البريد",
    "تفعيل بريدك",
    "تحقق من بريدك",
    "تأكيد التسجيل",
    "تاكيد التسجيل",
    "إعادة تعيين كلمة المرور",
    "اعادة تعيين كلمة المرور",
    "تغيير كلمة المرور",
    "اضغط هنا للتفعيل",
    "اضغط للتأكيد",
    "اضغط هنا للتحقق",
    "سجل الدخول",
];

const NEGATIVE_CODE_CONTEXT: &[&str] = &[
    "order #",
    "order no",
    "order number",
    "invoice",
    "receipt",
    "tracking",
    "shipment",
    "total:",
    "amount:",
    "subtotal",
    "zip code",
    "postal code",
    "phone",
    "tel:",
    "call ",
    "ext.",
    "رقم الطلب",
    "فاتورة",
    "رقم التتبع",
    "الشحنة",
    "المبلغ",
    "الإجمالي",
    "ر.س",
    "ريال",
    "الرمز البريدي",
    "هاتف",
    "جوال",
];

/// Fast check used in `Hybrid` mode to avoid sending ordinary personal mail to AI.
pub fn looks_like_verification_candidate(input: &EmailInput) -> bool {
    let text = format!(
        "{}\n{}",
        normalize_digits(&input.subject),
        input.visible_text()
    );
    let lower = text.to_lowercase();
    if POSITIVE_CODE_KEYWORDS.iter().any(|k| lower.contains(k))
        || POSITIVE_LINK_KEYWORDS.iter().any(|k| lower.contains(k))
    {
        return true;
    }
    // Check if there is a prominent CTA button box with verification words.
    input.links().iter().any(|link| {
        if !link.is_button_box {
            return false;
        }
        let label = link.text.to_lowercase();
        [
            "verify",
            "confirm",
            "activate",
            "sign in",
            "log in",
            "reset",
            "تأكيد",
            "تاكيد",
            "تفعيل",
            "تحقق",
            "دخول",
        ]
        .iter()
        .any(|w| label.contains(w))
    })
}

/// Runs full local contextual extraction for OTP code and/or activation link.
pub fn analyze_local(input: &EmailInput) -> Option<VerificationCapture> {
    let subject_norm = normalize_digits(&input.subject);
    let body_text = input.visible_text();
    let combined = format!("{subject_norm}\n{body_text}");
    let combined_lower = combined.to_lowercase();

    let links = input.links();
    let code = extract_best_code(&combined, &combined_lower);
    let best_link = extract_best_link(&links, &combined_lower);

    if code.is_none() && best_link.is_none() {
        return None;
    }

    let action_intent = detect_intent(&combined_lower);
    let expires_in_minutes = extract_expiry_minutes(&combined_lower);
    let service_name = infer_service_name(input);

    let (mut risk_level, mut risk_reason) = (RiskLevel::Safe, None);
    if let Some((link, _)) = &best_link {
        if !link.is_https {
            risk_level = RiskLevel::Suspicious;
            risk_reason = Some("Activation link uses insecure HTTP instead of HTTPS.".to_owned());
        } else if let Some(sender_dom) = input.sender_domain()
            && !domains_related(&sender_dom, &link.domain)
        {
            risk_level = RiskLevel::Caution;
            risk_reason = Some(format!(
                "Link domain ({}) differs from sender domain ({sender_dom}).",
                link.domain
            ));
        }
    }
    if action_intent == ActionIntent::PasswordReset && risk_level == RiskLevel::Safe {
        risk_level = RiskLevel::Caution;
        risk_reason = Some("Password reset request — verify you initiated this.".to_owned());
    }

    let confidence = match (&code, &best_link) {
        (Some((_, c_score)), Some((_, l_score))) => ((*c_score).max(*l_score)).min(0.99),
        (Some((_, c_score)), None) => *c_score,
        (None, Some((_, l_score))) => *l_score,
        (None, None) => 0.0,
    };

    if confidence < 0.55 {
        return None;
    }

    Some(VerificationCapture {
        account_id: input.account_id,
        message_id: input.message_id,
        thread_id: input.thread_id,
        service_name,
        sender_email: input.sender_email.clone(),
        subject: input.subject.clone(),
        code: code.map(|(c, _)| c),
        activation_url: best_link.as_ref().map(|(l, _)| l.href.clone()),
        activation_domain: best_link.as_ref().map(|(l, _)| l.domain.clone()),
        activation_button_text: best_link.as_ref().map(|(l, _)| l.text.clone()),
        activation_is_button_box: best_link.as_ref().is_some_and(|(l, _)| l.is_button_box),
        action_intent,
        expires_in_minutes,
        risk_level,
        risk_reason,
        confidence,
    })
}

fn extract_best_code(text: &str, lower: &str) -> Option<(String, f32)> {
    let has_global_kw = POSITIVE_CODE_KEYWORDS.iter().any(|k| lower.contains(k));
    if !has_global_kw {
        return None;
    }

    // Score candidate tokens (4–8 digits, or 6–8 uppercase alphanumeric with >=2 digits).
    let mut best: Option<(String, i32)> = None;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;

    while i < chars.len() {
        let (start_byte, ch) = chars[i];
        if !ch.is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < chars.len() && (chars[j].1.is_ascii_alphanumeric() || chars[j].1 == '-') {
            j += 1;
        }
        let end_byte = if j < chars.len() {
            chars[j].0
        } else {
            text.len()
        };
        let raw_token = text[start_byte..end_byte].trim_matches('-');
        i = j;

        // Allow hyphenated numeric codes like "123-456" -> "123456".
        let cleaned = if raw_token.contains('-')
            && raw_token.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        {
            raw_token.replace('-', "")
        } else {
            raw_token.to_owned()
        };

        if cleaned.len() < 4 || cleaned.len() > 8 {
            continue;
        }
        let digits = cleaned.bytes().filter(u8::is_ascii_digit).count();
        let is_all_digits = digits == cleaned.len();
        let is_alnum_code = !is_all_digits
            && digits >= 2
            && cleaned
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());

        if !is_all_digits && !is_alnum_code {
            continue;
        }
        // Reject CSS hex colors like #FFFFFF or #123456.
        if start_byte > 0 && text.as_bytes()[start_byte - 1] == b'#' && !is_all_digits {
            continue;
        }
        // Reject plausible calendar years (1990..=2035) standing alone.
        if is_all_digits
            && cleaned.len() == 4
            && let Ok(yr) = cleaned.parse::<u32>()
            && (1990..=2035).contains(&yr)
        {
            continue;
        }
        // Reject currency values like "$1234", "€1234", or "£1234".
        if text[..start_byte]
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '$' | '€' | '£'))
        {
            continue;
        }

        let ctx_start = floor_char_boundary(lower, start_byte.saturating_sub(90));
        let ctx_end = ceil_char_boundary(lower, (end_byte + 40).min(lower.len()));
        let context = &lower[ctx_start..ctx_end];

        let mut score: i32 = if is_all_digits { 40 } else { 25 };
        if matches!(cleaned.len(), 6) {
            score += 20;
        } else if matches!(cleaned.len(), 4 | 5 | 8) {
            score += 10;
        }
        if POSITIVE_CODE_KEYWORDS.iter().any(|k| context.contains(k)) {
            score += 35;
        }
        if NEGATIVE_CODE_CONTEXT.iter().any(|k| context.contains(k)) {
            score -= 55;
        }
        // Reject if immediately followed by currency word.
        let after_ctx = &lower[end_byte..ctx_end];
        if ["usd", "eur", "gbp", "sar", "aed", "ر.س", "ريال", "دولار"]
            .iter()
            .any(|cur| after_ctx.trim_start().starts_with(cur))
        {
            score -= 60;
        }

        if score > best.as_ref().map_or(0, |(_, s)| *s) {
            best = Some((cleaned, score));
        }
    }

    best.and_then(|(code, score)| {
        if score < 55 {
            None
        } else {
            let conf = (score as f32 / 100.0).clamp(0.55, 0.96);
            Some((code, conf))
        }
    })
}

fn extract_best_link<'a>(
    links: &'a [ExtractedLink],
    body_lower: &str,
) -> Option<(&'a ExtractedLink, f32)> {
    let body_has_link_kw = POSITIVE_LINK_KEYWORDS
        .iter()
        .any(|k| body_lower.contains(k));
    let mut best: Option<(&'a ExtractedLink, i32)> = None;

    for link in links {
        if link.is_footer_noise {
            continue;
        }
        let label = link.text.to_lowercase();
        let url_lower = link.href.to_lowercase();

        let mut score: i32 = 0;
        if link.is_button_box {
            score += 40;
        }
        if [
            "verify",
            "confirm",
            "activate",
            "تأكيد",
            "تاكيد",
            "تفعيل",
            "تحقق",
        ]
        .iter()
        .any(|w| label.contains(w))
        {
            score += 45;
        } else if [
            "sign in",
            "log in",
            "reset",
            "magic",
            "دخول",
            "إعادة تعيين",
            "اعادة تعيين",
        ]
        .iter()
        .any(|w| label.contains(w))
        {
            score += 35;
        }
        if [
            "verify",
            "confirm",
            "activate",
            "token=",
            "code=",
            "magic",
            "reset-password",
            "auth/callback",
            "validation",
        ]
        .iter()
        .any(|w| url_lower.contains(w))
        {
            score += 30;
        }
        if body_has_link_kw && link.is_button_box {
            score += 15;
        }
        if !link.is_https {
            score -= 10;
        }

        if score > best.as_ref().map_or(0, |(_, s)| *s) {
            best = Some((link, score));
        }
    }

    best.and_then(|(link, score)| {
        if score < 60 {
            None
        } else {
            let conf = (score as f32 / 110.0).clamp(0.58, 0.94);
            Some((link, conf))
        }
    })
}

fn detect_intent(lower: &str) -> ActionIntent {
    if [
        "reset password",
        "reset your password",
        "password reset",
        "إعادة تعيين كلمة المرور",
        "اعادة تعيين كلمة المرور",
        "تغيير كلمة المرور",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        ActionIntent::PasswordReset
    } else if [
        "sign in",
        "sign-in",
        "log in",
        "login",
        "تسجيل الدخول",
        "كود الدخول",
        "رمز الدخول",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        ActionIntent::Login
    } else if [
        "welcome",
        "new account",
        "registration",
        "create account",
        "إنشاء حساب",
        "انشاء حساب",
        "تأكيد التسجيل",
        "تاكيد التسجيل",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        ActionIntent::Registration
    } else if [
        "verify",
        "confirm",
        "activate",
        "تأكيد",
        "تاكيد",
        "تفعيل",
        "تحقق",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        ActionIntent::AccountVerification
    } else {
        ActionIntent::Unknown
    }
}

fn extract_expiry_minutes(lower: &str) -> Option<u32> {
    let markers = [
        "expires in ",
        "valid for ",
        "expire in ",
        "صالح لمدة ",
        "صالحة لمدة ",
        "ينتهي خلال ",
        "تنتهي خلال ",
    ];
    for marker in markers {
        if let Some(pos) = lower.find(marker) {
            let after = &lower[pos + marker.len()..];
            let num_str: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = num_str.parse::<u32>()
                && (1..=1440).contains(&n)
            {
                let rest = after[num_str.len()..].trim_start();
                if rest.starts_with("hour") || rest.starts_with("ساع") || rest.starts_with("hr")
                {
                    return Some((n * 60).min(1440));
                }
                return Some(n);
            }
        }
    }
    None
}

pub fn infer_service_name(input: &EmailInput) -> String {
    let name = input.sender_name.trim();
    if !name.is_empty() && !name.contains('@') {
        return name.to_owned();
    }
    if let Some(dom) = input.sender_domain() {
        let base = registrable_base(&dom);
        let mut chars = base.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    "Unknown Service".to_owned()
}

pub fn domains_related(a: &str, b: &str) -> bool {
    let a = a.to_ascii_lowercase();
    let b = b.to_ascii_lowercase();
    a == b
        || a.ends_with(&format!(".{b}"))
        || b.ends_with(&format!(".{a}"))
        || registrable_domain(&a) == registrable_domain(&b)
}

fn registrable_domain(host: &str) -> &str {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() >= 2 {
        let start = host.len() - parts[parts.len() - 2].len() - 1 - parts[parts.len() - 1].len();
        &host[start..]
    } else {
        host
    }
}

fn registrable_base(host: &str) -> &str {
    let reg = registrable_domain(host);
    reg.split('.').next().unwrap_or(host)
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_arabic_otp_with_eastern_digits_and_expiry() {
        let email = EmailInput {
            sender_name: "متجر سحاب".into(),
            sender_email: "noreply@sahab.sa".into(),
            subject: "رمز التحقق الخاص بك".into(),
            text_body: Some("مرحباً، رمز التحقق الخاص بك هو ٤٨٢٩١٠، صالح لمدة 5 دقائق.".into()),
            ..Default::default()
        };
        assert!(looks_like_verification_candidate(&email));
        let cap = analyze_local(&email).expect("should capture Arabic OTP");
        assert_eq!(cap.code.as_deref(), Some("482910"));
        assert_eq!(cap.expires_in_minutes, Some(5));
        assert_eq!(cap.service_name, "متجر سحاب");
    }

    #[test]
    fn ignores_order_numbers_and_prices() {
        let email = EmailInput {
            sender_name: "Shop".into(),
            sender_email: "orders@shop.com".into(),
            subject: "Your invoice #482910".into(),
            text_body: Some("Order #482910 total: $1299. Thank you for shopping in 2026!".into()),
            ..Default::default()
        };
        assert!(!looks_like_verification_candidate(&email));
        assert!(analyze_local(&email).is_none());
    }

    #[test]
    fn extracts_button_box_activation_link_and_flags_domain_mismatch() {
        let email = EmailInput {
            sender_name: "Example Cloud".into(),
            sender_email: "noreply@example.com".into(),
            subject: "Confirm your email address".into(),
            html_body: Some(
                r#"<p>Please verify your email.</p>
                <a href="https://verify.suspicious-tracker.net/confirm?token=xyz" style="background-color:#2563eb;padding:12px 24px;border-radius:8px;color:#fff;">Verify Email</a>"#
                    .into(),
            ),
            ..Default::default()
        };
        let cap = analyze_local(&email).expect("should capture activation link");
        assert_eq!(
            cap.activation_url.as_deref(),
            Some("https://verify.suspicious-tracker.net/confirm?token=xyz")
        );
        assert!(cap.activation_is_button_box);
        assert_eq!(cap.risk_level, RiskLevel::Caution);
    }

    #[test]
    fn flags_non_https_activation_link_as_suspicious() {
        let email = EmailInput {
            sender_name: "Bank".into(),
            sender_email: "auth@bank.example".into(),
            subject: "Verify your account".into(),
            html_body: Some(
                r#"<a href="http://bank.example/verify?t=1" style="padding:10px;background:#000;">Verify Account</a>"#
                    .into(),
            ),
            ..Default::default()
        };
        let cap = analyze_local(&email).expect("should capture link");
        assert_eq!(cap.risk_level, RiskLevel::Suspicious);
    }
}
