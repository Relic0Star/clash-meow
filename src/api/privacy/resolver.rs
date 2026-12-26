//! A single literal address is used for bootstrap, the Meow DNS policy and
//! the per-session firewall exception. Profiles cannot add upstreams here.
use super::*;
use std::{net::Ipv4Addr, path::Path, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(in crate::api) struct Resolver {
    pub(super) ip: Ipv4Addr,
    provider: &'static str,
    mainland: bool,
}

impl Resolver {
    const fn new(provider: &'static str, mainland: bool, ip: [u8; 4]) -> Self {
        Self {
            provider,
            mainland,
            ip: Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3]),
        }
    }
    pub(super) fn url(self) -> String {
        format!("https://{}/dns-query", self.ip)
    }
    fn find(ip: Ipv4Addr) -> Option<Self> {
        OPTIONS.iter().copied().find(|s| s.ip == ip)
    }
    pub(super) fn load(config: &Path) -> Self {
        std::fs::read(path(config))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .and_then(Self::find)
            .unwrap_or_default()
    }
    fn save(self, config: &Path) -> Result<(), ApiError> {
        ProfileStore::write_atomic(
            &path(config),
            &serde_json::to_vec(&self.ip).map_err(internal_error)?,
        )
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "无法保存加密 DNS 选择".into(),
            )
        })
    }
}

pub(super) const OPTIONS: &[Resolver] = &[
    Resolver::new("AliDNS", true, [223, 5, 5, 5]),
    Resolver::new("AliDNS", true, [223, 6, 6, 6]),
    Resolver::new("DNSPod", true, [1, 12, 12, 12]),
    Resolver::new("DNSPod", true, [120, 53, 53, 53]),
    Resolver::new("Cloudflare", false, [1, 1, 1, 1]),
    Resolver::new("Cloudflare", false, [1, 0, 0, 1]),
    Resolver::new("Google", false, [8, 8, 8, 8]),
    Resolver::new("Google", false, [8, 8, 4, 4]),
];

impl Default for Resolver {
    fn default() -> Self {
        OPTIONS[0]
    }
}
fn path(config: &Path) -> PathBuf {
    config.with_file_name("data").join("encrypted-dns.json")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::api) struct Input {
    dns: Ipv4Addr,
}

fn check_origin(headers: &axum::http::HeaderMap, state: &AppState) -> Result<(), ApiError> {
    if !local_origin(headers, state.manager_port) {
        return Err((StatusCode::FORBIDDEN, "请从本机「安全」页面确认操作".into()));
    }
    Ok(())
}

pub(in crate::api) async fn change(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Input>,
) -> Result<StatusCode, ApiError> {
    check_origin(&headers, &state)?;
    let next = Resolver::find(input.dns).ok_or_else(|| invalid("请选择列表中的加密 DNS"))?;
    let _guard = state.config_change.write().await;
    state.privacy.check_idle()?;
    if state.privacy.resolver() != next {
        next.save(&state.config_path)?;
        *state.privacy.dns.lock().unwrap() = next;
    }
    Ok(StatusCode::NO_CONTENT)
}

// Only the chosen endpoint and a fixed public test domain. This operation
// is bounded and never takes the configuration lock while awaiting DNS.
pub(in crate::api) async fn test(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(input): Json<Input>,
) -> Result<Json<Value>, ApiError> {
    check_origin(&headers, &state)?;
    let _probe = state
        .privacy
        .probe
        .try_lock()
        .map_err(|_| (StatusCode::CONFLICT, "正在测试加密 DNS".into()))?;
    state.privacy.check_idle()?;
    let resolver = state.privacy.resolver();
    if resolver.ip != input.dns {
        return Err(invalid(STALE_DNS));
    }
    let start = Instant::now();
    resolve::selected(resolver, "example.com", "ipv4")
        .await
        .ok_or_else(|| {
            (
                StatusCode::BAD_GATEWAY,
                "加密 DNS 测试失败，请重试或选择其他服务器".into(),
            )
        })?;
    Ok(Json(
        json!({"dns":resolver.ip,"delay":start.elapsed().as_millis().max(1)}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_and_persisted_choices_are_allowlisted() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.yaml");
        let mut addresses = std::collections::HashSet::new();
        assert_eq!(Resolver::load(&config).ip, Ipv4Addr::new(223, 5, 5, 5));
        for &item in OPTIONS {
            assert!(addresses.insert(item.ip));
            assert!(resolve::public_address(item.ip.into()));
            item.save(&config).unwrap();
            assert_eq!(Resolver::load(&config), item);
        }
        for data in [
            r#""127.0.0.1""#,
            r#""192.0.2.1""#,
            "{broken",
            r#""https://example.org""#,
        ] {
            std::fs::write(path(&config), data).unwrap();
            assert_eq!(Resolver::load(&config), Resolver::default());
        }
        assert!(!config.exists());
    }
}
