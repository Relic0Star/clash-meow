#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    pub name: String,
    pub rules: Vec<String>,
}

impl RuleSet {
    pub fn new(name: impl Into<String>, rules: Vec<String>) -> Self {
        Self {
            name: name.into(),
            rules,
        }
    }
}
