pub fn matches_domain(domain: &str, pattern: &str) -> bool {
    domain.eq_ignore_ascii_case(pattern)
}

pub fn matches_suffix(domain: &str, suffix: &str) -> bool {
    domain.eq_ignore_ascii_case(suffix)
        || domain.to_ascii_lowercase().ends_with(&format!(".{suffix}"))
}
