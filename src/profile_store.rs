use crate::config::Config;
use serde::{Deserialize, Serialize};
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
            }
            profile.url = (!url.is_empty()).then(|| url.to_owned());
        }
        if option.is_some() {
            profile.option = option;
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
        let config: Config = serde_yaml::from_str(&text).map_err(|e| format!("YAML 无效：{e}"))?;
        validate_config(&config)?;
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

pub fn validate_config(config: &Config) -> Result<(), String> {
    if config.port == 0 && config.socks_port == 0 && config.mixed_port.unwrap_or(0) == 0 {
        return Err("至少需要配置一个 HTTP、SOCKS 或 mixed 监听端口".into());
    }
    let mut ports = std::collections::HashSet::new();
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
