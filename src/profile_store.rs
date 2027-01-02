use crate::config::{Config, ProxyConfig};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub file: String,
    pub active: bool,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub option: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<crate::subscription::Usage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<crate::subscription::Plan>,
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct ProfileIndex {
    profiles: Vec<ProfileInfo>,
    active: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProfileStore {
    root: PathBuf,
}

impl ProfileStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_dirs(&self) -> Result<(), String> {
        fs::create_dir_all(self.root.join("profiles")).map_err(|e| format!("创建配置目录失败：{e}"))
    }
    fn index_path(&self) -> PathBuf {
        self.root.join("profiles.json")
    }

    fn read_index(&self) -> Result<ProfileIndex, String> {
        self.ensure_dirs()?;
        let path = self.index_path();
        if !path.exists() {
            return Ok(ProfileIndex::default());
        }
        let text = fs::read_to_string(path).map_err(|e| format!("读取配置索引失败：{e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("解析配置索引失败：{e}"))
    }

    pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
        let parent = path.parent().ok_or("目标文件缺少父目录")?;
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temp = path.with_extension(format!("tmp-{stamp}"));
        if let Err(error) = fs::write(&temp, bytes) {
            let _ = fs::remove_file(&temp);
            return Err(format!("写入临时文件失败：{error}"));
        }
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(format!("原子替换文件失败：{error}"));
        }
        Ok(())
    }

    fn save_index(&self, index: &ProfileIndex) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(index).map_err(|e| format!("序列化索引失败：{e}"))?;
        Self::write_atomic(&self.index_path(), &bytes)
    }

    pub fn list(&self) -> Result<Vec<ProfileInfo>, String> {
        Ok(self.read_index()?.profiles)
    }

    pub fn patch_metadata(
        &self,
        id: &str,
        name: Option<&str>,
        url: Option<&str>,
        option: Option<serde_json::Value>,
        plan: Option<crate::subscription::Plan>,
    ) -> Result<(), String> {
        let mut index = self.read_index()?;
        let profile = index
            .profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("找不到指定配置")?;
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() {
                return Err("配置名称不能为空".into());
            }
            profile.name = name.to_owned();
        }
        if let Some(url) = url {
            let url = url.trim();
            if profile.url.as_deref() != Some(url) {
                profile.usage = None;
                profile.plan = None;
            }
            profile.url = (!url.is_empty()).then(|| url.to_owned());
        }
        if option.is_some() {
            profile.option = option;
        }
        if let Some(plan) = plan {
            if profile.url.is_none() {
                return Err("只能为远程订阅补填套餐".into());
            }
            // Bytes must round-trip through JS, and the calendar ends at year 9999.
            if plan
                .total
                .is_some_and(|n| !(1..=9_007_199_254_740_991).contains(&n))
                || plan
                    .expire
                    .is_some_and(|n| !(1..=253_402_300_799).contains(&n))
            {
                return Err("流量上限或到期时间无效".into());
            }
            profile.plan = (plan.total.is_some() || plan.expire.is_some()).then_some(plan);
        }
        self.save_index(&index)
    }

    pub fn reorder(&self, active_id: &str, over_id: &str) -> Result<(), String> {
        let mut index = self.read_index()?;
        let from = index
            .profiles
            .iter()
            .position(|profile| profile.id == active_id)
            .ok_or("找不到拖动配置")?;
        let to = index
            .profiles
            .iter()
            .position(|profile| profile.id == over_id)
            .ok_or("找不到目标配置")?;
        if from != to {
            let profile = index.profiles.remove(from);
            index.profiles.insert(to, profile);
            self.save_index(&index)?;
        }
        Ok(())
    }

    pub fn create(&self, name: &str, yaml: &str) -> Result<ProfileInfo, String> {
        let config: Config = serde_yaml::from_str(yaml).map_err(|e| format!("YAML 无效：{e}"))?;
        validate_config(&config)?;
        self.create_validated(name, yaml, None, None, None)
    }

    // The caller has already validated this exact YAML before taking the write lock.
    pub fn create_validated(
        &self,
        name: &str,
        yaml: &str,
        url: Option<String>,
        option: Option<serde_json::Value>,
        usage: Option<crate::subscription::Usage>,
    ) -> Result<ProfileInfo, String> {
        let mut index = self.read_index()?;
        let clean_name = name.trim();
        if clean_name.is_empty() {
            return Err("配置名称不能为空".into());
        }
        let mut id = format!(
            "profile-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        while index.profiles.iter().any(|profile| profile.id == id) {
            id.push('x');
        }
        let filename = format!("{id}.yaml");
        let profile_path = self.root.join("profiles").join(&filename);
        Self::write_atomic(&profile_path, yaml.as_bytes())?;
        let info = ProfileInfo {
            id: id.clone(),
            name: clean_name.to_owned(),
            file: filename,
            active: index.profiles.is_empty(),
            url,
            option,
            usage,
            plan: None,
        };
        if index.active.is_none() {
            index.active = Some(id);
        }
        index.profiles.push(info.clone());
        if let Err(error) = self.save_index(&index) {
            let _ = fs::remove_file(&profile_path);
            return Err(error);
        }
        Ok(info)
    }

    pub fn read_profile(&self, id: &str) -> Result<(ProfileInfo, Config), String> {
        let profile = self
            .read_index()?
            .profiles
            .into_iter()
            .find(|p| p.id == id)
            .ok_or("找不到指定配置")?;
        let text = fs::read_to_string(self.root.join("profiles").join(&profile.file))
            .map_err(|e| format!("读取配置失败：{e}"))?;
        let mut config: Config =
            serde_yaml::from_str(&text).map_err(|e| format!("YAML 无效：{e}"))?;
        prepare_profile(&mut config)?;
        Ok((profile, config))
    }

    // Commit the index only after the new runtime has proved ready.
    pub fn mark_active(&self, id: &str) -> Result<(), String> {
        let mut index = self.read_index()?;
        if !index.profiles.iter().any(|p| p.id == id) {
            return Err("找不到指定配置".into());
        }
        index.active = Some(id.to_owned());
        for profile in &mut index.profiles {
            profile.active = profile.id == id;
        }
        self.save_index(&index)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let mut index = self.read_index()?;
        let position = index
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .ok_or("找不到指定配置")?;
        if index.profiles[position].active || index.active.as_deref() == Some(id) {
            return Err("请先切换到其他配置再删除当前配置".into());
        }
        let removed = index.profiles.remove(position);
        self.save_index(&index)?;
        let path = self.root.join("profiles").join(&removed.file);
        if let Err(e) = fs::remove_file(path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                index.profiles.insert(position, removed);
                self.save_index(&index)?;
                return Err(format!("删除配置文件失败：{e}"));
            }
        }
        Ok(())
    }

    pub fn save_usage(
        &self,
        id: &str,
        expected_url: &str,
        usage: crate::subscription::Usage,
    ) -> Result<(), String> {
        let mut index = self.read_index()?;
        let entry = index
            .profiles
            .iter_mut()
            .find(|p| p.id == id && p.url.as_deref() == Some(expected_url))
            .ok_or("订阅来源已更改，请重新更新")?;
        entry.usage = Some(usage);
        self.save_index(&index)
    }

    pub fn save_download(
        &self,
        profile: &ProfileInfo,
        yaml: &str,
        old: &[u8],
        usage: crate::subscription::Usage,
    ) -> Result<(), String> {
        // The caller compared the previous source while holding config_change.
        let file = self.root.join("profiles").join(&profile.file);
        Self::write_atomic(&file, yaml.as_bytes())?;
        if let Err(error) = self.save_usage(
            &profile.id,
            profile.url.as_deref().unwrap_or_default(),
            usage,
        ) {
            Self::write_atomic(&file, old)?;
            return Err(error);
        }
        Ok(())
    }

    // The API has already parsed and validated this exact document.
    pub fn save_validated(&self, profile: &ProfileInfo, yaml: &str) -> Result<(), String> {
        Self::write_atomic(
            &self.root.join("profiles").join(&profile.file),
            yaml.as_bytes(),
        )
    }
}

fn unique_names(nodes: &mut [ProxyConfig]) {
    let mut used: HashSet<String> = [
        "global",
        "direct",
        "reject",
        "reject-drop",
        "pass",
        "compatible",
        "meow-select",
        "meow-chain",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let mut next = HashMap::new();
    for (i, node) in nodes.iter_mut().enumerate() {
        let name = node.name.trim();
        let base = if name.is_empty() {
            format!("{} {}", node.proxy_type, i + 1)
        } else {
            name.to_owned()
        };
        node.name = base.clone();
        let key = base.to_ascii_lowercase();
        if !used.insert(key.clone()) {
            let counter = next.entry(key).or_insert(2);
            loop {
                node.name = format!("{base} ({counter})");
                *counter += 1;
                if used.insert(node.name.to_ascii_lowercase()) {
                    break;
                }
            }
        }
    }
}

fn no_listener(c: &Config) -> bool {
    c.port == 0 && c.socks_port == 0 && c.mixed_port.unwrap_or(0) == 0
}

// Provider payloads often contain no local configuration at all. Inherit at
// activation, so changing a port never leaves stale listeners or credentials
// in the saved subscription.
pub fn inherit_listeners(config: &mut Config, local: &Config) {
    if !no_listener(config) {
        return;
    }
    config.port = local.port;
    config.socks_port = local.socks_port;
    config.mixed_port = local.mixed_port;
    config.bind_address.clone_from(&local.bind_address);
    config.allow_lan = local.allow_lan;
    config.authentication.clone_from(&local.authentication);
    config
        .external_controller
        .clone_from(&local.external_controller);
    config.secret.clone_from(&local.secret);
    if config.log_level.is_empty() {
        config.log_level.clone_from(&local.log_level);
    }
}

pub fn prepare_profile(config: &mut Config) -> Result<usize, String> {
    let mut skipped = 0;
    if let Some(nodes) = config.proxies.as_mut().filter(|nodes| !nodes.is_empty()) {
        let bare = config.proxy_groups.as_ref().is_none_or(Vec::is_empty)
            && config.rules.as_ref().is_none_or(Vec::is_empty)
            && config.proxy_providers.is_none();
        for node in &mut *nodes {
            let mut kind = std::mem::take(&mut node.proxy_type);
            kind.make_ascii_lowercase();
            node.proxy_type = match kind.as_str() {
                "hy2" => "hysteria2".into(),
                "hy" | "hysteria1" => "hysteria".into(),
                "shadowsocksr" => "ssr".into(),
                "wg" => "wireguard".into(),
                "shadowsocks" => "ss".into(),
                "https" => {
                    node.details.insert("tls".into(), true.into());
                    "http".into()
                }
                "socks" | "socks5h" => "socks5".into(),
                "socks5s" => {
                    node.details.insert("tls".into(), true.into());
                    "socks5".into()
                }
                _ => kind,
            };
            for key in ["password", "username", "psk", "token", "auth-str"] {
                if let Some(value) = node.details.get_mut(key).filter(|v| v.is_number()) {
                    *value = value.to_string().into();
                }
            }
            if let Some(p) = node.details.get_mut("port") {
                if let Some(n) = p.as_str().and_then(|s| s.parse::<u16>().ok()) {
                    *p = n.into();
                }
            }
            if matches!(node.proxy_type.as_str(), "tuic" | "hysteria") {
                if let Some(alpn) = node.details.get_mut("alpn") {
                    if let Some(s) = alpn.as_str() {
                        *alpn = serde_json::json!(s.split(',').map(str::trim).collect::<Vec<_>>());
                    }
                }
            }
        }
        // Never rewrite references in a rule set or an existing group.
        if bare {
            let before = nodes.len();
            nodes.retain(|n| {
                if crate::compat::kind(&n.proxy_type) {
                    return crate::compat::valid(n);
                }
                matches!(
                    n.proxy_type.as_str(),
                    "ss" | "vmess"
                        | "vless"
                        | "trojan"
                        | "socks5"
                        | "http"
                        | "hysteria2"
                        | "anytls"
                        | "snell"
                        | "wireguard"
                        | "masque"
                        | "trusttunnel"
                )
            });
            skipped = before - nodes.len();
            if nodes.is_empty() {
                return Err("当前内核不支持列表中的节点协议".into());
            }
            // Fail the whole activation if the core rejects a remaining node.
            // An empty selector must never become an implicit direct route.
            config.strict = true;
            unique_names(nodes);
            config.proxy_groups = Some(vec![crate::config::ProxyGroupConfig {
                name: "MEOW-SELECT".into(),
                group_type: "select".into(),
                proxies: nodes.iter().map(|node| node.name.clone()).collect(),
                options: Default::default(),
                url: None,
                interval: None,
                exclude_filter: None,
            }]);
            config.rules = Some(vec!["MATCH,MEOW-SELECT".into()]);
        }
        if !bare
            && nodes
                .iter()
                .any(|n| crate::compat::kind(&n.proxy_type) && !crate::compat::valid(n))
        {
            return Err("TUIC、SSR 或 Hysteria 节点参数不兼容，已保留原配置".into());
        }
        validate_fields(config)?;
    } else {
        validate_config(config)?;
    }
    Ok(skipped)
}

pub fn validate_config(config: &Config) -> Result<(), String> {
    if no_listener(config) {
        return Err("至少需要配置一个 HTTP、SOCKS 或 mixed 监听端口".into());
    }
    validate_fields(config)
}

fn validate_fields(config: &Config) -> Result<(), String> {
    let mut ports = HashSet::new();
    for port in [
        config.port,
        config.socks_port,
        config.mixed_port.unwrap_or(0),
    ] {
        if port != 0 && !ports.insert(port) {
            return Err("本地监听端口不能重复".into());
        }
    }
    let mode = config.mode.to_ascii_lowercase();
    if !["rule", "global", "direct"].contains(&mode.as_str()) {
        return Err("mode 只允许 rule、global 或 direct".into());
    }
    if let Some(proxies) = &config.proxies {
        let mut names = std::collections::HashSet::new();
        for proxy in proxies {
            if proxy.name.trim().is_empty() {
                return Err("代理名称不能为空".into());
            }
            if !names.insert(proxy.name.to_ascii_lowercase()) {
                return Err(format!("代理名称重复：{}", proxy.name));
            }
            if let Some(port) = proxy.details.get("port").and_then(|v| v.as_u64()) {
                if !(1..=65535).contains(&port) {
                    return Err(format!("代理 {} 的端口无效", proxy.name));
                }
            }
        }
    }
    Ok(())
}
