//! Names for camera recordings. Shared by the UI (which names a take) and
//! the PC companion (which re-checks the name before touching the disk).

/// Longest name `safe_stem` returns, in bytes (all ASCII).
pub const MAX_STEM: usize = 100;

/// A file name stem with only `A-Z a-z 0-9 - _`. Whitespace becomes one `_`,
/// anything else is dropped, so it can never name a folder or a drive.
/// `None` when nothing usable is left, or when what is left is a Windows
/// device name (`CON`, `NUL`, `COM1`, ...), which is not a file.
pub fn safe_stem(raw: &str) -> Option<String> {
    clean(raw).filter(|s| !is_device(s))
}
/// True for the names Windows reserves for devices, in any case.
fn is_device(stem: &str) -> bool {
    let s = stem.to_ascii_uppercase();
    matches!(s.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (s.len() == 4
            && (s.starts_with("COM") || s.starts_with("LPT"))
            && s.as_bytes()[3].is_ascii_digit())
}
fn clean(raw: &str) -> Option<String> {
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            out.push(c);
        } else if (c == '_' || c.is_whitespace()) && !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        if out.len() >= MAX_STEM {
            break;
        }
    }
    let out = out.trim_end_matches('_');
    (!out.is_empty()).then(|| out.to_string())
}

/// `RustyPrompter_<title>_<stamp>`, e.g. `RustyPrompter_Easter_2026-11-05_19-58-03`.
pub fn file_stem(title: &str, stamp: &str) -> String {
    let title = clean(title)
        .map(|t| t.chars().take(60).collect::<String>())
        .map(|t| t.trim_end_matches('_').to_string());
    let stamp = clean(stamp).unwrap_or_default();
    let joined = match title {
        Some(t) if !t.is_empty() => format!("RustyPrompter_{t}_{stamp}"),
        _ => format!("RustyPrompter_{stamp}"),
    };
    safe_stem(&joined).unwrap_or_else(|| "RustyPrompter".into())
}
