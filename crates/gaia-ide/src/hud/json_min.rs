//! json_min.rs — Zero-dependency JSON field helpers (<100 lines) for <1.2s pure-std Rust builds.

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn find_val<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let idx = raw.find(&needle)?;
    let rest = raw[idx + needle.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    Some(rest)
}

pub fn str_field(raw: &str, key: &str) -> Option<String> {
    let rest = find_val(raw, key)?.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                if let Some(nc) = chars.next() {
                    out.push(nc);
                }
            }
            other => out.push(other),
        }
    }
    None
}

pub fn f64_field(raw: &str, key: &str) -> Option<f64> {
    let rest = find_val(raw, key)?;
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    rest[..end].parse::<f64>().ok()
}

pub fn bool_field(raw: &str, key: &str) -> Option<bool> {
    let rest = find_val(raw, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

pub fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut it = pair.splitn(2, '=');
        let k = it.next().unwrap_or("");
        let v = it.next().unwrap_or("1");
        if k == key {
            return Some(v.replace("%20", " ").replace('+', " "));
        }
    }
    None
}
