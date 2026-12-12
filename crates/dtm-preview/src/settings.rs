//! Reads the few settings the preview needs from %APPDATA%\DiskTreemap\settings.json,
//! which the desktop app writes. Tiny hand parser to keep the DLL dependency-free.

use std::time::Duration;

pub struct PreviewSettings {
    pub threads: usize,
    pub time_limit: Duration,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            threads: 4,
            time_limit: Duration::from_secs(8),
        }
    }
}

pub fn load() -> PreviewSettings {
    let mut s = PreviewSettings::default();
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return s;
    };
    let path = std::path::Path::new(&appdata)
        .join("DiskTreemap")
        .join("settings.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return s;
    };
    if let Some(n) = number(&text, "preview_threads") {
        s.threads = (n as usize).clamp(1, 256);
    }
    if let Some(n) = number(&text, "preview_time_limit_secs") {
        s.time_limit = Duration::from_secs(n.clamp(1, 600));
    }
    s
}

fn number(json: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\"");
    let rest = &json[json.find(&pat)? + pat.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_numbers() {
        let j = r#"{ "threads": 32, "preview_threads" : 6, "preview_time_limit_secs":12 }"#;
        assert_eq!(super::number(j, "preview_threads"), Some(6));
        assert_eq!(super::number(j, "preview_time_limit_secs"), Some(12));
        assert_eq!(super::number(j, "missing"), None);
    }
}
