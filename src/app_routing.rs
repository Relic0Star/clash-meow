//! Application routing is local to the installation. Never merge these rules into a subscription.
use crate::config::Config;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Whitelist,
    Blacklist,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Routing {
    pub mode: Mode,
    pub whitelist: Vec<String>,
    pub blacklist: Vec<String>,
}

fn path(config: &Path) -> PathBuf {
    config.with_file_name("data").join("app-routing.json")
}

fn normalize(names: &mut Vec<String>) -> Result<()> {
    if names.len() > 512 {
        bail!("每份名单最多选择 512 个应用");
    }
    for name in names.iter_mut() {
        *name = name.trim().to_lowercase();
        if name.len() <= 4
            || !name.ends_with(".exe")
            || name.encode_utf16().count() > 255
            || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            || name.chars().any(char::is_control)
        {
            bail!("请输入有效的进程文件名，例如 chrome.exe");
        }
    }
    names.sort();
    names.dedup();
    Ok(())
}

impl Routing {
    pub fn validate(&mut self) -> Result<()> {
        normalize(&mut self.whitelist)?;
        normalize(&mut self.blacklist)?;
        Ok(())
    }
    pub fn load(config: &Path) -> Result<Self> {
        let bytes = match fs::read(path(config)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut result: Self = serde_json::from_slice(&bytes).context("应用分流配置无法读取")?;
        result.validate()?;
        Ok(result)
    }
    pub fn save(&self, config: &Path) -> Result<()> {
        let dest = path(config);
        fs::create_dir_all(dest.parent().unwrap())?;
        let pending = dest.with_extension("json.tmp");
        fs::write(&pending, serde_json::to_vec_pretty(self)?)?;
        fs::rename(pending, dest)?;
        Ok(())
    }
    pub fn active(&self) -> Option<&[String]> {
        match self.mode {
            Mode::Off => None,
            Mode::Whitelist => Some(&self.whitelist),
            Mode::Blacklist => Some(&self.blacklist),
        }
    }

    fn effective(&self, base: &Config) -> Option<Config> {
        let names = self.active()?;
        if base.mode.eq_ignore_ascii_case("direct")
            || (names.is_empty() && self.mode == Mode::Blacklist)
        {
            return None;
        }
        let mut config = base.clone();
        // Global mode bypasses Meow's rule engine. Keep the GLOBAL selector as the
        // catch-all target behind the per-app exception instead.
        config.mode = "rule".to_owned();
        let mut rules = if base.mode.eq_ignore_ascii_case("global") {
            vec!["MATCH,GLOBAL".to_owned()]
        } else {
            config.rules.take().unwrap_or_default()
        };
        if names.is_empty() {
            rules = vec!["MATCH,DIRECT".to_owned()];
        } else {
            // Quote both the rule grammar and regex metacharacters (including commas
            // and parentheses). The Meow process regex matcher ignores case.
            let alternatives = names
                .iter()
                .map(|name| {
                    let mut encoded = String::new();
                    for c in name.chars() {
                        if c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii() {
                            encoded.push(c);
                        } else {
                            encoded.push_str(&format!("\\x{:02x}", c as u32));
                        }
                    }
                    encoded
                })
                .collect::<Vec<_>>()
                .join("|");
            let predicate = format!("PROCESS-NAME-REGEX,^(?:{alternatives})$");
            let first = if self.mode == Mode::Whitelist {
                format!("NOT,(({predicate})),DIRECT")
            } else {
                format!("{predicate},DIRECT")
            };
            rules.insert(0, first);
        }
        config.rules = Some(rules);
        Some(config)
    }
}

// Keep Meow's working directory, selector cache and relative resources beside
// the original config. Only the managed child receives this temporary file.
pub struct RuntimeFile {
    pub path: PathBuf,
    #[cfg(windows)]
    _file: fs::File,
}

// Cold starts and controller reloads must use identical routing and strictness.
pub fn overlay_yaml(
    base: &Config,
    selection: &crate::proxy_chain::Chain,
    routing: &Routing,
) -> Result<Option<String>> {
    let chain = selection.effective(base)?;
    let routed = routing.effective(chain.as_ref().unwrap_or(base));
    let Some(effective) = routed.as_ref().or(chain.as_ref()) else {
        return Ok(None);
    };
    let mut yaml = String::new();
    if chain.is_some() {
        yaml.push_str("strict: true\n");
    }
    if routed.is_some() {
        yaml.push_str("find-process-mode: always\n");
    }
    yaml.push_str(&serde_yaml::to_string(effective)?);
    Ok(Some(yaml))
}

impl RuntimeFile {
    pub fn prepare(base: &Config, config_path: &Path) -> Result<Option<Self>> {
        let routing = Routing::load(config_path)?;
        let chain = crate::proxy_chain::Chain::load(config_path)?;
        let Some(yaml) = overlay_yaml(base, &chain, &routing)? else {
            return Ok(None);
        };
        let path = config_path.with_file_name(format!(".meow-runtime-{}.yaml", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_DELETE_ON_CLOSE also cleans up after a manager crash.
            options.custom_flags(0x04000000);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).context("无法创建内核运行配置")?;
        file.write_all(yaml.as_bytes())?;
        file.flush()?;
        Ok(Some(Self {
            path,
            #[cfg(windows)]
            _file: file,
        }))
    }
}
#[cfg(not(windows))]
impl Drop for RuntimeFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(windows)]
pub fn running_apps() -> Result<Vec<String>> {
    use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
    let mut names = std::collections::BTreeSet::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let first = Process32FirstW(snapshot, &mut entry);
        if first.is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
                if name.ends_with(".exe") {
                    names.insert(name);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
        first?;
    }
    Ok(names.into_iter().collect())
}

#[cfg(not(windows))]
pub fn running_apps() -> Result<Vec<String>> {
    Ok(vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn app_names_are_literal_and_deduplicated() {
        let mut routing = Routing {
            mode: Mode::Whitelist,
            whitelist: vec!["Test (1),a.exe".into(), "TEST (1),A.EXE".into()],
            blacklist: vec![],
        };
        routing.validate().unwrap();
        assert_eq!(routing.whitelist.len(), 1);
        let config = routing.effective(&Config::default()).unwrap();
        assert_eq!(
            config.rules.unwrap()[0],
            r"NOT,((PROCESS-NAME-REGEX,^(?:test\x20\x281\x29\x2ca\x2eexe)$)),DIRECT"
        );
        routing.blacklist.push(r"C:\Windows\abc.exe".into());
        assert!(routing.validate().is_err());
    }
    #[test]
    fn preserve_base_rules_and_respect_direct() {
        let mut base = Config {
            rules: Some(vec!["MATCH,Pick".into()]),
            ..Default::default()
        };
        let mut routing = Routing::default();
        assert!(routing.effective(&base).is_none());
        routing.mode = Mode::Whitelist;
        assert_eq!(
            routing.effective(&base).unwrap().rules.unwrap(),
            ["MATCH,DIRECT"]
        );
        routing.mode = Mode::Blacklist;
        assert!(routing.effective(&base).is_none());
        routing.blacklist.push("a.exe".into());
        assert_eq!(
            routing.effective(&base).unwrap().rules.unwrap()[1],
            "MATCH,Pick"
        );
        base.mode = "global".into();
        assert_eq!(
            routing.effective(&base).unwrap().rules.unwrap()[1],
            "MATCH,GLOBAL"
        );
        base.mode = "direct".into();
        assert!(routing.effective(&base).is_none());
        assert_eq!(base.rules.unwrap(), ["MATCH,Pick"]);
    }
}
