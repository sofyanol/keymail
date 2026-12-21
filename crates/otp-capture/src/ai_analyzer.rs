//! Async AI verification email analyzer (OpenAI-compatible, Gemini, Anthropic).

use crate::config::{AiProvider, OtpCaptureConfig};
use crate::html_extract::format_links_for_ai;
use crate::local_analyzer::{
    ActionIntent, EmailInput, RiskLevel, VerificationCapture, domains_related, infer_service_name,
};
use serde::Deserialize;
use std::time::{Duration, Instant};
use url::Url;

const AI_TIMEOUT: Duration = Duration::from_millis(4500);

pub const SYSTEM_INSTRUCTION: &str = r#"You are a precise email verification detector.
Read the email (Arabic, English, or any language) and extract:
1. A one-time verification code (OTP) if present. Normalize Arabic-Indic digits (٠١٢٣٤٥٦٧٨٩) to ASCII (0123456789).
2. An account activation / email verification / magic sign-in / password reset link if present (especially inside [BUTTON_BOX] HTML buttons). Never return unsubscribe, social, or privacy links.
3. Assess phishing/impersonation risk by comparing the claimed service name, sender email domain, and activation link domain. Flag non-HTTPS links as suspicious.

Respond with STRICT JSON ONLY (no markdown fences, no commentary):
{
  "is_verification": boolean,
  "code": string or null,
  "activation_url": string or null,
  "activation_button_text": string or null,
  "service_name": string,
  "action_intent": "login" | "registration" | "password_reset" | "account_verification" | "unknown",
  "expires_in_minutes": number or null,
  "risk_level": "safe" | "caution" | "suspicious",
  "risk_reason": string or null,
  "confidence": number (0.0 to 1.0)
}"#;

#[derive(Debug, Deserialize)]
struct AiJsonResponse {
    #[serde(default)]
    is_verification: bool,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    activation_url: Option<String>,
    #[serde(default)]
    activation_button_text: Option<String>,
    #[serde(default)]
    service_name: Option<String>,
    #[serde(default)]
    action_intent: Option<String>,
    #[serde(default)]
    expires_in_minutes: Option<u32>,
    #[serde(default)]
    risk_level: Option<String>,
    #[serde(default)]
    risk_reason: Option<String>,
    #[serde(default)]
    confidence: Option<f32>,
}

/// Builds the structured user prompt from an email snapshot.
pub fn build_user_prompt(input: &EmailInput) -> String {
    let body = input.visible_text();
    let truncated_body: String = body.chars().take(2800).collect();
    let links = format_links_for_ai(&input.links());
    format!(
        "Sender Name: {}\nSender Email: {}\nSubject: {}\n\nVisible Body:\n{}\n\nExtracted Links & Buttons:\n{}",
        input.sender_name, input.sender_email, input.subject, truncated_body, links
    )
}

/// Parses strict JSON (tolerating optional ```json fences) returned by any AI backend.
pub fn parse_ai_capture(
    raw: &str,
    input: &EmailInput,
) -> Result<Option<VerificationCapture>, String> {
    let cleaned = strip_json_fence(raw);
    let parsed: AiJsonResponse =
        serde_json::from_str(cleaned).map_err(|e| format!("Invalid AI JSON response: {e}"))?;

    if !parsed.is_verification {
        return Ok(None);
    }

    let code = parsed
        .code
        .map(|c| c.trim().replace(' ', ""))
        .filter(|c| !c.is_empty() && c.len() <= 12);

    let activation_url = parsed
        .activation_url
        .map(|u| u.trim().to_owned())
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"));

    if code.is_none() && activation_url.is_none() {
        return Ok(None);
    }

    let confidence = parsed.confidence.unwrap_or(0.85).clamp(0.0, 1.0);
    if confidence < 0.45 {
        return Ok(None);
    }

    let activation_domain = activation_url
        .as_deref()
        .and_then(|u| Url::parse(u).ok())
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()));

    let links = input.links();
    let matched_link = activation_url
        .as_deref()
        .and_then(|u| links.iter().find(|l| l.href == u));

    let action_intent = match parsed.action_intent.as_deref().unwrap_or("") {
        "login" => ActionIntent::Login,
        "registration" => ActionIntent::Registration,
        "password_reset" => ActionIntent::PasswordReset,
        "account_verification" => ActionIntent::AccountVerification,
        _ => ActionIntent::Unknown,
    };

    let mut risk_level = match parsed.risk_level.as_deref().unwrap_or("safe") {
        "suspicious" => RiskLevel::Suspicious,
        "caution" => RiskLevel::Caution,
        _ => RiskLevel::Safe,
    };
    let mut risk_reason = parsed.risk_reason.filter(|s| !s.trim().is_empty());

    // Deterministic safety guardrails always run on top of AI output.
    if let Some(url) = &activation_url
        && url.starts_with("http://")
    {
        risk_level = RiskLevel::Suspicious;
        risk_reason = Some("Activation link uses insecure HTTP instead of HTTPS.".to_owned());
    } else if let (Some(sender_dom), Some(link_dom)) = (input.sender_domain(), &activation_domain)
        && !domains_related(&sender_dom, link_dom)
        && risk_level == RiskLevel::Safe
    {
        risk_level = RiskLevel::Caution;
        risk_reason = Some(format!(
            "Link domain ({link_dom}) differs from sender domain ({sender_dom})."
        ));
    }

    let service_name = parsed
        .service_name
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| infer_service_name(input));

    Ok(Some(VerificationCapture {
        account_id: input.account_id,
        message_id: input.message_id,
        thread_id: input.thread_id,
        service_name,
        sender_email: input.sender_email.clone(),
        subject: input.subject.clone(),
        code,
        activation_url,
        activation_domain,
        activation_button_text: parsed
            .activation_button_text
            .filter(|s| !s.trim().is_empty())
            .or_else(|| matched_link.map(|l| l.text.clone())),
        activation_is_button_box: matched_link.is_some_and(|l| l.is_button_box),
        action_intent,
        expires_in_minutes: parsed.expires_in_minutes,
        risk_level,
        risk_reason,
        confidence,
    }))
}

fn strip_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(start) = trimmed.find('{')
        && let Some(end) = trimmed.rfind('}')
        && end >= start
    {
        return &trimmed[start..=end];
    }
    trimmed
}

/// Calls the dedicated AI provider configured in `OtpCaptureConfig`.
pub async fn analyze_with_dedicated_api(
    config: &OtpCaptureConfig,
    api_key: Option<&str>,
    input: &EmailInput,
) -> Result<Option<VerificationCapture>, String> {
    let prompt = build_user_prompt(input);
    let raw = call_provider(
        config.ai_provider,
        config.effective_base_url(),
        config.effective_model(),
        api_key,
        SYSTEM_INSTRUCTION,
        &prompt,
        AI_TIMEOUT,
    )
    .await?;
    parse_ai_capture(&raw, input)
}

/// Tests connectivity and credentials against the configured dedicated AI provider.
pub async fn test_connection(
    config: &OtpCaptureConfig,
    api_key: Option<&str>,
) -> Result<u64, String> {
    let started = Instant::now();
    let _ = call_provider(
        config.ai_provider,
        config.effective_base_url(),
        config.effective_model(),
        api_key,
        "Reply with exactly: OK",
        "ping",
        Duration::from_secs(8),
    )
    .await?;
    Ok(started.elapsed().as_millis() as u64)
}

async fn call_provider(
    provider: AiProvider,
    base_url: &str,
    model: &str,
    api_key: Option<&str>,
    system: &str,
    user: &str,
    timeout: Duration,
) -> Result<String, String> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("AI base URL is empty".to_owned());
    }
    if model.trim().is_empty() {
        return Err("AI model name is empty".to_owned());
    }
    let key = api_key.map(str::trim).filter(|k| !k.is_empty());
    if provider.requires_api_key() && key.is_none() {
        return Err("API key is missing for the selected provider".to_owned());
    }

    // `otp-capture` is a standalone host-agnostic crate and cannot depend on `flectar-mail-core`.
    #[allow(clippy::disallowed_methods)]
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    match provider {
        AiProvider::Gemini => {
            call_gemini(&client, base, model, key.unwrap_or_default(), system, user).await
        }
        AiProvider::Anthropic => {
            call_anthropic(&client, base, model, key.unwrap_or_default(), system, user).await
        }
        AiProvider::OpenAi | AiProvider::OpenRouter | AiProvider::Ollama | AiProvider::Custom => {
            call_openai_compat(&client, base, model, key, system, user).await
        }
    }
}

async fn call_openai_compat(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    api_key: Option<&str>,
    system: &str,
    user: &str,
) -> Result<String, String> {
    let url = format!("{base}/chat/completions");
    let body = serde_json::json!({
        "model": model,
        "temperature": 0.0,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });
    let mut req = client
        .post(&url)
        .header("content-type", "application/json")
        .body(body.to_string());
    if let Some(key) = api_key {
        req = req.header("authorization", format!("Bearer {key}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("AI request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("Read error: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "HTTP {status}: {}",
            text.chars().take(200).collect::<String>()
        ));
    }
    let val: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON parse error: {e}"))?;
    val["choices"][0]["message"]["content"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "AI response missing choices[0].message.content".to_owned())
}

async fn call_gemini(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    api_key: &str,
    system: &str,
    user: &str,
) -> Result<String, String> {
    let url = format!("{base}/models/{model}:generateContent?key={api_key}");
    let body = serde_json::json!({
        "systemInstruction": { "parts": [{ "text": system }] },
        "contents": [{ "role": "user", "parts": [{ "text": user }] }],
        "generationConfig": { "temperature": 0.0 }
    });
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("Gemini request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("Read error: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "HTTP {status}: {}",
            text.chars().take(200).collect::<String>()
        ));
    }
    let val: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON parse error: {e}"))?;
    val["candidates"][0]["content"]["parts"][0]["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Gemini response missing text".to_owned())
}

async fn call_anthropic(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    api_key: &str,
    system: &str,
    user: &str,
) -> Result<String, String> {
    let url = format!("{base}/messages");
    let body = serde_json::json!({
        "model": model,
        "max_tokens": 512,
        "temperature": 0.0,
        "system": system,
        "messages": [{ "role": "user", "content": user }]
    });
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("Anthropic request failed: {e}"))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("Read error: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "HTTP {status}: {}",
            text.chars().take(200).collect::<String>()
        ));
    }
    let val: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON parse error: {e}"))?;
    val["content"][0]["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "Anthropic response missing content[0].text".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json_and_enforces_http_guardrail() {
        let email = EmailInput {
            sender_name: "Acme".into(),
            sender_email: "auth@acme.com".into(),
            subject: "Verify".into(),
            ..Default::default()
        };
        let raw = r#"```json
        {"is_verification":true,"code":"482910","activation_url":"http://acme.com/verify","service_name":"Acme","action_intent":"login","expires_in_minutes":5,"risk_level":"safe","confidence":0.97}
        ```"#;
        let cap = parse_ai_capture(raw, &email).unwrap().unwrap();
        assert_eq!(cap.code.as_deref(), Some("482910"));
        assert_eq!(cap.risk_level, RiskLevel::Suspicious);
        assert_eq!(cap.action_intent, ActionIntent::Login);
    }
}
