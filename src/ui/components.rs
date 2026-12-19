use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Button {
    pub label: String,
    pub variant: String,
    pub size: String,
    pub on_click: Option<String>,
}

impl Button {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            variant: "primary".to_string(),
            size: "default".to_string(),
            on_click: None,
        }
    }

    pub fn variant(mut self, variant: &str) -> Self {
        self.variant = variant.to_string();
        self
    }

    pub fn size(mut self, size: &str) -> Self {
        self.size = size.to_string();
        self
    }

    pub fn on_click(mut self, handler: &str) -> Self {
        self.on_click = Some(handler.to_string());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Card {
    pub title: String,
    pub content: String,
    pub actions: Vec<Button>,
}

impl Card {
    pub fn new(title: &str, content: &str) -> Self {
        Self {
            title: title.to_string(),
            content: content.to_string(),
            actions: Vec::new(),
        }
    }

    pub fn add_action(mut self, action: Button) -> Self {
        self.actions.push(action);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Input {
    pub placeholder: String,
    pub value: String,
    pub on_change: Option<String>,
}

impl Input {
    pub fn new(placeholder: &str) -> Self {
        Self {
            placeholder: placeholder.to_string(),
            value: String::new(),
            on_change: None,
        }
    }

    pub fn value(mut self, value: &str) -> Self {
        self.value = value.to_string();
        self
    }

    pub fn on_change(mut self, handler: &str) -> Self {
        self.on_change = Some(handler.to_string());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Select {
    pub options: Vec<String>,
    pub value: String,
    pub on_change: Option<String>,
}

impl Select {
    pub fn new(options: Vec<&str>) -> Self {
        Self {
            options: options.iter().map(|s| s.to_string()).collect(),
            value: String::new(),
            on_change: None,
        }
    }

    pub fn value(mut self, value: &str) -> Self {
        self.value = value.to_string();
        self
    }

    pub fn on_change(mut self, handler: &str) -> Self {
        self.on_change = Some(handler.to_string());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(headers: Vec<&str>) -> Self {
        Self {
            headers: headers.iter().map(|s| s.to_string()).collect(),
            rows: Vec::new(),
        }
    }

    pub fn add_row(mut self, row: Vec<&str>) -> Self {
        self.rows.push(row.iter().map(|s| s.to_string()).collect());
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Switch {
    pub checked: bool,
    pub on_change: Option<String>,
}

impl Switch {
    pub fn new(checked: bool) -> Self {
        Self {
            checked,
            on_change: None,
        }
    }

    pub fn on_change(mut self, handler: &str) -> Self {
        self.on_change = Some(handler.to_string());
        self
    }
}
