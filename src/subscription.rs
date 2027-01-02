//! Subscription headers are provider snapshots, independent of local traffic counters.
use base64::Engine;
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

/// Local fallbacks, kept separate so refreshing provider data never overwrites them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub total: Option<u64>,
    pub expire: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub provider: Option<String>,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub total: Option<u64>,
    pub expire: Option<u64>,
    pub checked: u64,
    // Distinguish snapshots written in the same second. Older stores default to zero.
    pub checked_micros: u64,
}

fn title(value: &str) -> Option<String> {
    let value = value.trim().trim_matches(['"', '\'']);
    let text = if let Some(data) = value.strip_prefix("base64:") {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(data.trim()))
            .ok()?;
        String::from_utf8(bytes).ok()?
    } else {
        let value = value.split_once("''").map_or(value, |(_, s)| s);
        percent_encoding::percent_decode_str(value)
            .decode_utf8()
            .ok()?
            .into_owned()
    };
    let text = text
        .trim()
        .trim_end_matches(".yaml")
        .trim_end_matches(".yml")
        .trim();
    if text.is_empty()
        || text.chars().count() > 100
        || text.contains(['/', '\\', '?', '#', '&', '='])
        || text.chars().any(char::is_control)
        || text.eq_ignore_ascii_case("config")
        || text.eq_ignore_ascii_case("clash")
    {
        return None;
    }
    Some(text.to_owned())
}

fn host(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    url.host_str().map(str::to_owned)
}

impl Usage {
    pub fn from_headers(headers: &HeaderMap, url: &str) -> Self {
        let get = |key: &str| {
            headers
                .get(key)
                .and_then(|h| std::str::from_utf8(h.as_bytes()).ok())
        };
        let filename = |field: &str| {
            get("content-disposition")?.split(';').find_map(|pair| {
                let (k, v) = pair.trim().split_once('=')?;
                k.trim()
                    .eq_ignore_ascii_case(field)
                    .then(|| title(v))
                    .flatten()
            })
        };
        let provider = get("profile-title")
            .and_then(title)
            .or_else(|| filename("filename*"))
            .or_else(|| filename("filename"))
            .or_else(|| get("profile-web-page-url").and_then(host))
            .or_else(|| host(url));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let mut result = Self {
            provider,
            checked: now.as_secs(),
            checked_micros: now.as_micros() as u64,
            ..Default::default()
        };
        for header in headers.get_all("subscription-userinfo") {
            let Ok(text) = header.to_str() else { continue };
            for pair in text.split([';', ',']) {
                let Some((key, value)) = pair.trim().split_once('=') else {
                    continue;
                };
                let Ok(value) = value.trim().parse::<u64>() else {
                    continue;
                };
                match key.trim().to_ascii_lowercase().as_str() {
                    "upload" => result.upload = Some(value),
                    "download" => result.download = Some(value),
                    "total" => result.total = Some(value),
                    "expire" | "expiry" => {
                        result.expire = Some(if value >= 1_000_000_000_000 {
                            value / 1000
                        } else {
                            value
                        })
                    }
                    _ => {}
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_headers_and_never_shows_tokens() {
        let mut h = HeaderMap::new();
        h.insert(
            "content-disposition",
            "attachment; filename*=UTF-8''%E6%B5%8B%E8%AF%95.yaml"
                .parse()
                .unwrap(),
        );
        h.insert(
            "subscription-userinfo",
            "upload=0; DOWNLOAD = 4398046511104;total=5497558138880;expire=1900000000000"
                .parse()
                .unwrap(),
        );
        let info = Usage::from_headers(&h, "https://example.test/a?token=xyz");
        assert_eq!(info.provider.as_deref(), Some("测试"));
        assert_eq!(
            (info.upload, info.download, info.total, info.expire),
            (
                Some(0),
                Some(4398046511104),
                Some(5497558138880),
                Some(1900000000)
            )
        );
        h.insert("profile-title", "base64:VGVzdA==".parse().unwrap());
        assert_eq!(
            Usage::from_headers(&h, "").provider.as_deref(),
            Some("Test")
        );
        h.clear();
        h.insert(
            "content-disposition",
            "attachment; filename=\"https://example.test/a?token=xyz\""
                .parse()
                .unwrap(),
        );
        let empty = Usage::from_headers(&h, "https://example.test/a?token=xyz");
        assert_eq!(empty.provider.as_deref(), Some("example.test"));
        assert_eq!(empty.total, None);
        assert_eq!(empty.expire, None);
    }
}
