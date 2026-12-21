const STRIP_SUFFIXES: [&str; 10] = [
    "[1m]",
    "-preview-customtools",
    "-preview",
    "-thinking",
    "-tiered",
    "-highspeed",
    "-xhigh",
    "-high",
    "-medium",
    "-low",
];

pub fn normalize(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") {
        return Some("Other".to_string());
    }
    if trimmed.starts_with("faux-") {
        return None;
    }

    let stripped = strip_suffixes(trimmed.strip_prefix("antigravity-").unwrap_or(trimmed));
    if stripped.starts_with("faux-") {
        return None;
    }
    if stripped.is_empty() || stripped.eq_ignore_ascii_case("unknown") {
        return Some("Other".to_string());
    }

    if let Some(rest) = stripped.strip_prefix("claude-") {
        return Some(format_claude(rest).unwrap_or_else(|| stripped.to_string()));
    }
    if let Some(rest) = stripped.strip_prefix("gemini-") {
        return Some(format_gemini(rest));
    }
    if let Some(rest) = stripped.strip_prefix("gpt-") {
        return Some(format_gpt(rest));
    }
    Some(stripped.to_string())
}

fn strip_suffixes(mut name: &str) -> &str {
    loop {
        let before = name;
        for suffix in STRIP_SUFFIXES {
            if let Some(next) = name.strip_suffix(suffix) {
                name = next;
                break;
            }
        }
        if name == before {
            if let Some(next) = strip_date_suffix(name) {
                name = next;
            } else {
                return name;
            }
        }
    }
}

fn strip_date_suffix(name: &str) -> Option<&str> {
    let bytes = name.as_bytes();
    if bytes.len() <= 9 || bytes[bytes.len() - 9] != b'-' {
        return None;
    }
    let digits = &bytes[bytes.len() - 8..];
    if digits.iter().all(u8::is_ascii_digit) {
        Some(&name[..bytes.len() - 9])
    } else {
        None
    }
}

fn format_claude(rest: &str) -> Option<String> {
    let parts: Vec<&str> = rest.split('-').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [family, major] if is_digits(major) => Some(format!("{} {major}", title_word(family))),
        [family, major, minor] if is_digits(major) && is_digits(minor) => {
            Some(format!("{} {major}.{minor}", title_word(family)))
        }
        [major, minor, family] if is_digits(major) && is_digits(minor) => {
            Some(format!("{} {major}.{minor}", title_word(family)))
        }
        [major, family] if is_digits(major) => Some(format!("{} {major}", title_word(family))),
        _ => None,
    }
}

fn format_gemini(rest: &str) -> String {
    let parts: Vec<&str> = rest.split('-').filter(|p| !p.is_empty()).collect();
    let mut out = vec!["Gemini".to_string()];
    for (idx, part) in parts.iter().enumerate() {
        if idx == 0 && starts_with_digit(part) {
            out.push((*part).to_string());
        } else {
            out.push(title_word(part));
        }
    }
    out.join(" ")
}

fn format_gpt(rest: &str) -> String {
    let parts: Vec<&str> = rest.split('-').filter(|p| !p.is_empty()).collect();
    let Some((first, tail)) = parts.split_first() else {
        return "GPT".to_string();
    };
    let mut out = vec![format!("GPT-{first}")];
    for part in tail {
        out.push(title_word(part));
    }
    out.join(" ")
}

fn title_word(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn starts_with_digit(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn names_merge_effort_levels() {
        assert_eq!(
            normalize("claude-opus-5-5-high").as_deref(),
            Some("Opus 5.5")
        );
        assert_eq!(normalize("claude-opus-5-5").as_deref(), Some("Opus 5.5"));
        assert_eq!(
            normalize("gemini-4-neon-medium").as_deref(),
            Some("Gemini 4 Neon")
        );
        assert_eq!(
            normalize("antigravity-claude-opus-4-5-thinking").as_deref(),
            Some("Opus 4.5")
        );
        assert_eq!(
            normalize("gemini-4-hydrogen-tiered-high").as_deref(),
            Some("Gemini 4 Hydrogen")
        );
        assert_eq!(
            normalize("gemini-3.1-pro-preview-customtools").as_deref(),
            Some("Gemini 3.1 Pro")
        );
        assert_eq!(normalize("gpt-5.3-codex").as_deref(), Some("GPT-5.3 Codex"));
        assert_eq!(
            normalize("kimi-for-coding-highspeed").as_deref(),
            Some("kimi-for-coding")
        );
        assert_eq!(
            normalize("gpt-5.1-codex-max").as_deref(),
            Some("GPT-5.1 Codex Max")
        );
        assert_eq!(normalize("gemini-helium").as_deref(), Some("Gemini Helium"));
        assert_eq!(
            normalize("claude-sonnet-4-5-20250929[1m]").as_deref(),
            Some("Sonnet 4.5")
        );
        assert_eq!(normalize("faux-model"), None);
        assert_eq!(normalize("unknown").as_deref(), Some("Other"));
        assert_eq!(normalize("").as_deref(), Some("Other"));
    }
}
