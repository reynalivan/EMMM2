/// Sanitizes GameBanana HTML (`_sText`) into a minimal, XSS-safe subset for rich rendering.
/// Drops dangerous tags (`script`, `style`, `iframe`, `svg`, `form`, `object`, `embed`),
/// removes event handlers and inline styles, and permits only `http:`/`https:` links and `https:` images.
pub fn sanitize_rich_html(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut skip_until_close: Option<String> = None;

    while let Some(c) = chars.next() {
        if c != '<' {
            if skip_until_close.is_none() {
                match c {
                    '>' => out.push_str("&gt;"),
                    '&' if !starts_with_html_entity(chars.clone()) => out.push_str("&amp;"),
                    _ => out.push(c),
                }
            }
            continue;
        }

        let mut tag_buf = String::new();
        for tc in chars.by_ref() {
            if tc == '>' {
                break;
            }
            tag_buf.push(tc);
        }

        let trimmed = tag_buf.trim();
        if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
            continue;
        }

        let is_closing = trimmed.starts_with('/');
        let name_start = usize::from(is_closing);
        let raw_name: String = trimmed[name_start..]
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric())
            .collect();
        let tag_name = raw_name.to_ascii_lowercase();
        if tag_name.is_empty() {
            continue;
        }

        if let Some(ref blocked) = skip_until_close {
            if is_closing && &tag_name == blocked {
                skip_until_close = None;
            }
            continue;
        }

        if !is_closing
            && matches!(
                tag_name.as_str(),
                "script" | "style" | "iframe" | "object" | "embed" | "svg" | "form"
            )
        {
            if !trimmed.ends_with('/') {
                skip_until_close = Some(tag_name);
            }
            continue;
        }

        let mapped_tag = match tag_name.as_str() {
            "h5" | "h6" => "h4",
            other => other,
        };

        let is_allowed = matches!(
            mapped_tag,
            "p" | "br"
                | "b"
                | "strong"
                | "i"
                | "em"
                | "u"
                | "s"
                | "del"
                | "code"
                | "pre"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "ul"
                | "ol"
                | "li"
                | "blockquote"
                | "hr"
                | "a"
                | "img"
        );
        if !is_allowed {
            if tag_name == "div" && is_closing {
                out.push_str("<br />");
            }
            continue;
        }

        if is_closing {
            if !matches!(mapped_tag, "br" | "hr" | "img") {
                out.push_str("</");
                out.push_str(mapped_tag);
                out.push('>');
            }
            continue;
        }

        let attrs_raw = &trimmed[tag_name.len()..];
        match mapped_tag {
            "br" | "hr" => {
                out.push('<');
                out.push_str(mapped_tag);
                out.push_str(" />");
            }
            "a" => {
                if let Some(href) = extract_attr(attrs_raw, "href").filter(|u| is_safe_http_url(u))
                {
                    out.push_str("<a href=\"");
                    push_escaped_attr(&mut out, &href);
                    out.push_str("\">");
                }
            }
            "img" => {
                if let Some(src) = extract_attr(attrs_raw, "src").filter(|u| is_safe_https_url(u)) {
                    let alt = extract_attr(attrs_raw, "alt").unwrap_or_default();
                    out.push_str("<img src=\"");
                    push_escaped_attr(&mut out, &src);
                    out.push_str("\" alt=\"");
                    push_escaped_attr(&mut out, &alt);
                    out.push_str("\" />");
                }
            }
            _ => {
                out.push('<');
                out.push_str(mapped_tag);
                out.push('>');
            }
        }
    }

    out.trim().to_string()
}

fn is_safe_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://")) && !lower.contains('\0')
}

fn is_safe_https_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://") && !lower.contains('\0')
}

fn starts_with_html_entity(mut rest: std::iter::Peekable<std::str::Chars<'_>>) -> bool {
    let first = match rest.next() {
        Some(ch) => ch,
        None => return false,
    };
    if first == '#' {
        let mut is_hex = false;
        if let Some(&next) = rest.peek() {
            if next == 'x' || next == 'X' {
                is_hex = true;
                rest.next();
            }
        }
        for (len, ch) in rest.enumerate() {
            if ch == ';' {
                return len > 0;
            }
            let valid = if is_hex {
                ch.is_ascii_hexdigit()
            } else {
                ch.is_ascii_digit()
            };
            if !valid || len >= 10 {
                return false;
            }
        }
        return false;
    }
    if !first.is_ascii_alphabetic() {
        return false;
    }
    for (idx, ch) in rest.enumerate() {
        let len = idx + 1;
        if ch == ';' {
            return len >= 2;
        }
        if !ch.is_ascii_alphanumeric() || len >= 16 {
            return false;
        }
    }
    false
}

fn push_escaped_attr(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '\'' => out.push_str("&#39;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
}

fn extract_attr(attrs: &str, target_name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = attrs.get(name_start..i)?.to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let val = attrs.get(val_start..i).unwrap_or("").trim().to_string();
                if i < bytes.len() {
                    i += 1;
                }
                val
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                attrs.get(val_start..i).unwrap_or("").trim().to_string()
            }
        } else {
            String::new()
        };

        if name == target_name && !value.is_empty() {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::sanitize_rich_html;

    #[test]
    fn strips_scripts_handlers_and_javascript_urls_while_preserving_safe_markup() {
        let dirty = concat!(
            "<p onclick=\"alert(1)\">Hello <b>World</b>!</p>",
            "<script>alert('xss')</script>",
            "<style>body{display:none}</style>",
            "<a href=\"javascript:alert(1)\">bad</a>",
            "<a href=\"https://gamebanana.com/mods/1\" target=\"_blank\">Good Link</a>",
            "<img src=\"http://insecure.example/x.png\" onerror=\"alert(2)\" />",
            "<img src=\"https://images.gamebanana.com/img/ss/1.jpg\" alt=\"Preview\" onerror=\"alert(3)\" />",
            "<ul><li>One</li><li>Two</li></ul>"
        );
        let clean = sanitize_rich_html(dirty);
        assert!(!clean.contains("script"));
        assert!(!clean.contains("style"));
        assert!(!clean.contains("onclick"));
        assert!(!clean.contains("onerror"));
        assert!(!clean.contains("javascript:"));
        assert!(!clean.contains("http://insecure"));
        assert!(clean.contains("<p>Hello <b>World</b>!</p>"));
        assert!(clean.contains("<a href=\"https://gamebanana.com/mods/1\">Good Link</a>"));
        assert!(clean.contains(
            "<img src=\"https://images.gamebanana.com/img/ss/1.jpg\" alt=\"Preview\" />"
        ));
        assert!(clean.contains("<ul><li>One</li><li>Two</li></ul>"));
    }

    #[test]
    fn escapes_ampersands_quotes_and_raw_angle_brackets_without_double_escaping_entities() {
        let dirty =
            "<p>A & B &amp; C > D</p><a href=\"https://gamebanana.com/mods/1?a=1&b='2'\">Go</a>";
        let clean = sanitize_rich_html(dirty);
        assert!(clean.contains("<p>A &amp; B &amp; C &gt; D</p>"), "{clean}");
        assert!(
            clean
                .contains("<a href=\"https://gamebanana.com/mods/1?a=1&amp;b=&#39;2&#39;\">Go</a>"),
            "{clean}"
        );
    }
}
