use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub primary: String,
    pub secondary: String,
    pub background: String,
    pub foreground: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            primary: "#3b82f6".to_string(),
            secondary: "#10b981".to_string(),
            background: "#0f172a".to_string(),
            foreground: "#f8fafc".to_string(),
        }
    }
}

pub fn get_default_theme() -> Theme {
    Theme::default()
}
