//! HTML parsing, Arabic-Indic digit normalization, and CTA button link extraction.

use serde::{Deserialize, Serialize};
use url::Url;

/// A link extracted from an email HTML or plain-text body, enriched with
/// visual button-box detection so activation CTAs stand out from footer noise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractedLink {
    pub href: String,
    pub text: String,
    pub domain: String,
    pub is_https: bool,
    pub is_button_box: bool,
    pub is_footer_noise: bool,
}

/// Converts Arabic-Indic (`٠-٩`) and Extended Arabic-Indic (`۰-۹`) digits
/// into ASCII `0-9` so OTP matchers work reliably on Arabic/Persian emails.
pub fn normalize_digits(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{0660}'..='\u{0669}' => {
                out.push(char::from(b'0' + (ch as u32 - 0x0660) as u8));
            }
            '\u{06F0}'..='\u{06F9}' => {
                out.push(char::from(b'0' + (ch as u32 - 0x06F0) as u8));
            }
            // Strip zero-width joiners/direction marks that sometimes break codes in RTL mail.
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Decodes common HTML character entities into plain text.
pub fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&i| i <= 12) {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some("&".to_owned()),
                "lt" => Some("<".to_owned()),
                "gt" => Some(">".to_owned()),
                "quot" => Some("\"".to_owned()),
                "apos" | "#39" => Some("'".to_owned()),
                "nbsp" | "#160" => Some(" ".to_owned()),
                "mdash" => Some("—".to_owned()),
                "ndash" => Some("–".to_owned()),
                "hellip" => Some("…".to_owned()),
                "copy" => Some("©".to_owned()),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                _ if entity.starts_with('#') => entity[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push_str(&ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Converts HTML email markup to clean readable text, dropping `<script>`/`<style>`.
pub fn html_to_plain_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let mut pos = 0;
    let bytes = html.as_bytes();
    while pos < bytes.len() {
        let Some(lt_rel) = lower[pos..].find('<') else {
            out.push_str(&html[pos..]);
            break;
        };
        let lt = pos + lt_rel;
        out.push_str(&html[pos..lt]);

        let Some(gt_rel) = lower[lt..].find('>') else {
            break;
        };
        let gt = lt + gt_rel;
        let tag_raw = lower[lt + 1..gt].trim();
        let tag_name = tag_raw
            .trim_start_matches('/')
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or("");

        if !tag_raw.starts_with('/') && matches!(tag_name, "script" | "style" | "head") {
            let close = format!("</{tag_name}");
            if let Some(close_rel) = lower[gt + 1..].find(&close) {
                let after_close = gt + 1 + close_rel;
                if let Some(end_gt) = lower[after_close..].find('>') {
                    pos = after_close + end_gt + 1;
                    continue;
                }
            }
            break;
        }

        if matches!(
            tag_name,
            "br" | "p" | "div" | "tr" | "td" | "th" | "li" | "h1" | "h2" | "h3" | "h4" | "section"
        ) {
            out.push('\n');
        }
        pos = gt + 1;
    }

    let decoded = decode_html_entities(&out);
    let normalized = normalize_digits(&decoded);
    collapse_whitespace(&normalized)
}

fn collapse_whitespace(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let compact = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !compact.is_empty() {
            lines.push(compact);
        }
    }
    lines.join("\n")
}

/// Extracts all `<a href="...">`, Outlook `<v:roundrect href="...">`, and plain-text URLs.
pub fn extract_links(html: Option<&str>, plain_text: Option<&str>) -> Vec<ExtractedLink> {
    let mut links = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Some(html) = html {
        extract_tag_links(html, "a", &mut links, &mut seen);
        extract_tag_links(html, "v:roundrect", &mut links, &mut seen);
    }

    if let Some(text) = plain_text {
        let clean = normalize_digits(text);
        for token in clean.split_whitespace() {
            let trimmed = token.trim_matches(|c: char| {
                matches!(
                    c,
                    '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';' | '.'
                )
            });
            if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
                && seen.insert(trimmed.to_owned())
                && let Some(link) = build_link(trimmed, trimmed, false)
            {
                links.push(link);
            }
        }
    }

    links
}

fn extract_tag_links(
    html: &str,
    tag: &str,
    out: &mut Vec<ExtractedLink>,
    seen: &mut std::collections::HashSet<String>,
) {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let close_needle = format!("</{tag}>");
    let mut cursor = 0;

    while let Some(rel_start) = lower[cursor..].find(&needle) {
        let start = cursor + rel_start;
        let after_name = start + needle.len();
        let Some(next_char) = lower[after_name..].chars().next() else {
            break;
        };
        if !next_char.is_ascii_whitespace() && next_char != '>' {
            cursor = after_name;
            continue;
        }
        let Some(rel_gt) = html[after_name..].find('>') else {
            break;
        };
        let open_end = after_name + rel_gt;
        let attrs = &html[after_name..open_end];
        let attrs_lower = &lower[after_name..open_end];

        let close_pos = lower[open_end + 1..]
            .find(&close_needle)
            .map(|r| open_end + 1 + r)
            .unwrap_or(open_end + 1);
        let inner_html = &html[open_end + 1..close_pos];
        cursor = (close_pos + close_needle.len()).min(html.len());

        let Some(raw_href) = extract_attr(attrs, "href") else {
            continue;
        };
        let href = decode_html_entities(&raw_href).trim().to_owned();
        if !href.starts_with("https://") && !href.starts_with("http://") {
            continue;
        }
        if !seen.insert(href.clone()) {
            continue;
        }

        let inner_text = html_to_plain_text(inner_html)
            .lines()
            .collect::<Vec<_>>()
            .join(" ");
        let label = if inner_text.is_empty() {
            extract_attr(attrs, "title")
                .or_else(|| extract_attr(attrs, "aria-label"))
                .unwrap_or_else(|| href.clone())
        } else {
            inner_text
        };

        // Look at enclosing <td>/<div> snippet (up to 220 bytes before <a>) for email button boxes.
        let parent_start = start.saturating_sub(220);
        let parent_ctx = &lower[parent_start..start];
        let is_button_box = tag == "v:roundrect"
            || looks_like_button_attrs(attrs_lower)
            || looks_like_button_parent(parent_ctx);

        if let Some(link) = build_link(&href, &label, is_button_box) {
            out.push(link);
        }
    }
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(name) {
        let idx = pos + rel;
        let prev_ok = idx == 0
            || attrs[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_whitespace());
        let after = idx + name.len();
        if !prev_ok {
            pos = after;
            continue;
        }
        let rest = attrs[after..].trim_start();
        let Some(after_eq) = rest.strip_prefix('=') else {
            pos = after;
            continue;
        };
        let val_start = after_eq.trim_start();
        if let Some(q) = val_start.chars().next().filter(|&c| c == '"' || c == '\'') {
            let inner = &val_start[q.len_utf8()..];
            let end = inner.find(q)?;
            return Some(inner[..end].to_owned());
        }
        let end = val_start
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(val_start.len());
        return Some(val_start[..end].to_owned());
    }
    None
}

fn looks_like_button_attrs(attrs_lower: &str) -> bool {
    let has_bg = attrs_lower.contains("background-color")
        || attrs_lower.contains("background:")
        || attrs_lower.contains("bgcolor");
    let has_pad_or_radius =
        attrs_lower.contains("padding") || attrs_lower.contains("border-radius");
    let has_btn_class = attrs_lower.contains("role=\"button\"")
        || attrs_lower.contains("role='button'")
        || attrs_lower.contains("class=\"btn")
        || attrs_lower.contains("class='btn")
        || attrs_lower.contains("button")
        || attrs_lower.contains("cta");
    has_btn_class || (has_bg && has_pad_or_radius)
}

fn looks_like_button_parent(parent_lower: &str) -> bool {
    if let Some(td_pos) = parent_lower.rfind("<td") {
        let td = &parent_lower[td_pos..];
        let has_color = td.contains("bgcolor=")
            || td.contains("background-color")
            || td.contains("background:");
        let has_box = td.contains("border-radius")
            || td.contains("padding")
            || td.contains("align=\"center\"")
            || td.contains("button")
            || td.contains("btn");
        return has_color && has_box;
    }
    false
}

fn build_link(href: &str, text: &str, is_button_box: bool) -> Option<ExtractedLink> {
    let parsed = Url::parse(href).ok()?;
    let is_https = parsed.scheme() == "https";
    let domain = parsed.host_str()?.to_ascii_lowercase();
    let lower_text = text.to_ascii_lowercase();
    let lower_href = href.to_ascii_lowercase();

    let noise_words = [
        "unsubscribe",
        "opt-out",
        "optout",
        "email preferences",
        "manage preferences",
        "privacy policy",
        "privacy",
        "terms of service",
        "terms and conditions",
        "terms",
        "cookie policy",
        "help center",
        "contact us",
        "support",
        "twitter.com",
        "x.com/",
        "facebook.com",
        "instagram.com",
        "linkedin.com",
        "youtube.com",
        "tiktok.com",
        "إلغاء الاشتراك",
        "الغاء الاشتراك",
        "سياسة الخصوصية",
        "الشروط والأحكام",
        "تواصل معنا",
        "تفضيلات البريد",
    ];
    let is_footer_noise = !is_button_box
        && noise_words
            .iter()
            .any(|w| lower_text.contains(w) || lower_href.contains(w));

    // Ignore pure image/asset URLs.
    if [
        ".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".css", ".ico",
    ]
    .iter()
    .any(|ext| parsed.path().to_ascii_lowercase().ends_with(ext))
    {
        return None;
    }

    Some(ExtractedLink {
        href: href.to_owned(),
        text: text.trim().chars().take(120).collect(),
        domain,
        is_https,
        is_button_box,
        is_footer_noise,
    })
}

/// Formats extracted links into a compact structured list for the AI prompt.
pub fn format_links_for_ai(links: &[ExtractedLink]) -> String {
    if links.is_empty() {
        return "(none)".to_owned();
    }
    links
        .iter()
        .take(12)
        .enumerate()
        .map(|(idx, link)| {
            let kind = if link.is_button_box {
                "BUTTON_BOX"
            } else if link.is_footer_noise {
                "FOOTER_NOISE"
            } else {
                "TEXT_LINK"
            };
            format!(
                "{}. [{}] label=\"{}\" domain=\"{}\" https={} url={}",
                idx + 1,
                kind,
                link.text.replace('"', "'"),
                link.domain,
                link.is_https,
                link.href
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_arabic_indic_digits_and_bidi_marks() {
        let s = "رمز التحقق هو \u{200F}٤٨٢٩١٠\u{200E} أو ۱۲۳۴۵۶";
        assert_eq!(normalize_digits(s), "رمز التحقق هو 482910 أو 123456");
    }

    #[test]
    fn detects_html_button_box_and_footer_noise() {
        let html = r##"
        <html><body>
          <p>Welcome! Click below to confirm your account.</p>
          <table><tr><td bgcolor="#2563eb" style="border-radius:8px;padding:12px;">
            <a href="https://accounts.example.com/verify?token=abc123" style="color:#fff;padding:12px 24px;background-color:#2563eb;border-radius:8px;">
              تأكيد البريد الإلكتروني
            </a>
          </td></tr></table>
          <p><a href="https://example.com/unsubscribe">Unsubscribe</a></p>
        </body></html>
        "##;
        let links = extract_links(Some(html), None);
        assert_eq!(links.len(), 2);
        assert!(links[0].is_button_box);
        assert!(!links[0].is_footer_noise);
        assert_eq!(links[0].domain, "accounts.example.com");
        assert!(links[0].text.contains("تأكيد البريد الإلكتروني"));
        assert!(links[1].is_footer_noise);
    }

    #[test]
    fn detects_outlook_vml_roundrect_button() {
        let html = r##"<v:roundrect href="https://auth.myservice.io/confirm?k=99" fillcolor="#0969da"><center>Verify Email</center></v:roundrect>"##;
        let links = extract_links(Some(html), None);
        assert_eq!(links.len(), 1);
        assert!(links[0].is_button_box);
        assert_eq!(links[0].text, "Verify Email");
    }
}
