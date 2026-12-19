use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path, sync::Mutex};

#[derive(Clone, Copy, Default, Deserialize, Serialize, Debug, PartialEq, Eq)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Simplified,
    #[serde(rename = "zh-TW")]
    Traditional,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ja")]
    Japanese,
}

// The desktop and notification area share one UI language per running instance.
static CURRENT: Mutex<Language> = Mutex::new(Language::Simplified);

pub fn current() -> Language {
    *CURRENT.lock().unwrap()
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::Simplified => "zh-CN",
            Self::Traditional => "zh-TW",
            Self::English => "en",
            Self::Japanese => "ja",
        }
    }
}

pub fn load(config_path: &Path) {
    let path = config_path.with_file_name("data").join("language.json");
    *CURRENT.lock().unwrap() = fs::read(path)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
}

pub fn save(config_path: &Path, language: Language) -> io::Result<()> {
    let dir = config_path.with_file_name("data");
    let mut current = CURRENT.lock().unwrap();
    fs::create_dir_all(&dir)?;
    let tmp = dir.join("language.json.tmp");
    fs::write(&tmp, serde_json::to_vec(&language)?)?;
    fs::rename(tmp, dir.join("language.json"))?;
    *current = language;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_locales_round_trip() {
        for code in ["zh-CN", "zh-TW", "en", "ja"] {
            let lang: Language = serde_json::from_value(serde_json::json!(code)).unwrap();
            assert_eq!(lang.code(), code);
            assert_eq!(serde_json::to_value(lang).unwrap(), code);
        }
        assert!(serde_json::from_str::<Language>(r#""unknown""#).is_err());
    }
}
