//! Application routing is local to the installation. Never merge these rules into a subscription.
use crate::config::Config;
pub mod custom;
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
    Games,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Routing {
    pub mode: Mode,
    pub whitelist: Vec<String>,
    pub blacklist: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accelerators: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<GameExit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<custom::Rule>,
}

pub const GAME: &str = "MEOW-GAME";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum GameExit {
    Driver,
    Adapter(String),
    Socks(u16),
}

pub(crate) fn valid_adapter_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 1024
        && !name.chars().any(char::is_control)
}

fn path(config: &Path) -> PathBuf {
    config.with_file_name("data").join("app-routing.json")
}

fn process_name(name: &str) -> Result<String> {
    let name = name.trim().to_lowercase();
    if name.len() <= 4
        || !name.ends_with(".exe")
        || name.encode_utf16().count() > 255
        || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
    {
        bail!("请输入有效的进程文件名，例如 chrome.exe");
    }
    Ok(name)
}

fn normalize(names: &mut Vec<String>) -> Result<()> {
    if names.len() > 512 {
        bail!("每份名单最多选择 512 个应用");
    }
    for name in names.iter_mut() {
        *name = process_name(name)?;
    }
    names.sort();
    names.dedup();
    Ok(())
}

fn process_predicate<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    // Quote both the rule grammar and regex metacharacters (including commas
    // and parentheses). The Meow process regex matcher ignores case.
    let alternatives = names
        .into_iter()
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
    format!("PROCESS-NAME-REGEX,^(?:{alternatives})$")
}

impl Routing {
    pub fn validate(&mut self) -> Result<()> {
        custom::validate(&mut self.custom)?;
        normalize(&mut self.whitelist)?;
        normalize(&mut self.blacklist)?;
        normalize(&mut self.games)?;
        normalize(&mut self.accelerators)?;
        if self.mode == Mode::Games
            && self
                .games
                .iter()
                .any(|n| self.accelerators.binary_search(n).is_ok())
        {
            bail!("游戏与加速器进程不能重复");
        }
        if self.mode == Mode::Games && (self.games.is_empty() || self.exit.is_none()) {
            bail!("请选择游戏进程和加速器出口");
        }
        match &self.exit {
            Some(GameExit::Adapter(name)) if !valid_adapter_name(name) => {
                bail!("请选择有效的加速器网卡")
            }
            Some(GameExit::Socks(0)) => bail!("请输入有效的加速器端口"),
            _ => {}
        }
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
            Mode::Games => Some(&self.games),
        }
    }

    pub fn same_policy(&self, other: &Self) -> bool {
        self.mode == other.mode
            && self.active() == other.active()
            && (self.mode != Mode::Games
                || (self.exit == other.exit && self.accelerators == other.accelerators))
    }

    pub fn dedicated_exit(&self) -> bool {
        self.mode == Mode::Games && !matches!(self.exit, Some(GameExit::Driver))
    }

    pub fn check_exit(&self, base: &Config) -> Result<()> {
        if !self.dedicated_exit() {
            return Ok(());
        }
        if base.proxies.iter().flatten().any(|p| p.name == GAME)
            || base
                .proxy_groups
                .iter()
                .flatten()
                .any(|g| g.name == GAME || g.proxies.iter().any(|n| n == GAME))
        {
            bail!("订阅与游戏出口名称冲突");
        }
        match &self.exit {
            Some(GameExit::Adapter(name))
                if name.eq_ignore_ascii_case("MeowTun")
                    || base
                        .tun
                        .as_ref()
                        .is_some_and(|t| name.eq_ignore_ascii_case(&t.device)) =>
            {
                bail!("不能使用 Clash 自身的网卡")
            }
            Some(GameExit::Socks(port))
                if [
                    base.port,
                    base.socks_port,
                    base.mixed_port.unwrap_or_default(),
                    base.redir_port,
                    base.tunnel_port,
                ]
                .contains(port) =>
            {
                bail!("加速器端口不能与 Clash 监听端口相同")
            }
            _ => Ok(()),
        }
    }

    // An empty whitelist is an explicit all-direct policy. An empty
    // blacklist has no effect, including across mode changes.
    pub fn has_policy(&self) -> bool {
        self.mode != Mode::Off && (self.mode != Mode::Blacklist || !self.blacklist.is_empty())
    }

    pub fn has_custom(&self) -> bool {
        self.custom.iter().any(|r| r.enabled)
    }

    pub fn needs_rules(&self, mode: &str) -> bool {
        self.dedicated_exit()
            || (self.has_policy() && !mode.eq_ignore_ascii_case("direct"))
            || (mode.eq_ignore_ascii_case("rule") && self.has_custom())
    }

    #[cfg(test)]
    fn effective(&self, base: &Config) -> Option<Config> {
        let mut config = base.clone();
        self.apply(&mut config).then_some(config)
    }

    fn apply(&self, config: &mut Config) -> bool {
        if !self.has_policy() || !self.needs_rules(&config.mode) {
            return false;
        }
        let names = self.active().expect("active policy");
        let global = config.mode.eq_ignore_ascii_case("global");
        let direct = config.mode.eq_ignore_ascii_case("direct");
        // Global mode bypasses Meow's rule engine. Keep the GLOBAL selector as the
        // catch-all target behind the per-app exception instead.
        config.mode = "rule".to_owned();
        let mut rules = if global {
            vec!["MATCH,GLOBAL".to_owned()]
        } else if direct {
            vec!["MATCH,DIRECT".to_owned()]
        } else {
            config.rules.take().unwrap_or_default()
        };
        if names.is_empty() {
            rules = vec!["MATCH,DIRECT".to_owned()];
        } else {
            // Driver mode sends both lists to the same target. Match them
            // once so unrelated traffic only traverses one process regex.
            let predicate = if self.mode == Mode::Games && self.exit == Some(GameExit::Driver) {
                process_predicate(names.iter().chain(&self.accelerators))
            } else {
                process_predicate(names)
            };
            let first = if self.dedicated_exit() {
                let (kind, details) = match self.exit.as_ref().expect("validated game exit") {
                    GameExit::Driver => unreachable!("driver needs no proxy"),
                    GameExit::Socks(port) => (
                        "socks5",
                        [
                            ("server".into(), "127.0.0.1".into()),
                            ("port".into(), (*port).into()),
                            ("udp".into(), true.into()),
                        ]
                        .into(),
                    ),
                    GameExit::Adapter(name) => (
                        "direct",
                        [("interface-name".into(), name.clone().into())].into(),
                    ),
                };
                for group in config.proxy_groups.iter_mut().flatten() {
                    if group
                        .options
                        .get("include-all-proxies")
                        .and_then(|v| v.as_bool())
                        == Some(true)
                    {
                        group.exclude_filter = Some(
                            match group.exclude_filter.take().filter(|s| !s.is_empty()) {
                                Some(old) => format!("(?:{old})|^{GAME}$"),
                                None => format!("^{GAME}$"),
                            },
                        );
                    }
                }
                if global
                    && config.proxies.iter().flatten().next().is_none()
                    && config.proxy_groups.iter().flatten().next().is_none()
                {
                    rules = vec!["MATCH,DIRECT".into()];
                }
                config
                    .proxies
                    .get_or_insert_with(Vec::new)
                    .push(crate::config::ProxyConfig {
                        name: GAME.into(),
                        proxy_type: kind.into(),
                        details,
                    });
                if !self.accelerators.is_empty() {
                    rules.insert(
                        0,
                        format!("{},DIRECT", process_predicate(&self.accelerators)),
                    );
                }
                // A skipped rule must not send the game to the normal proxy.
                rules.insert(0, format!("{predicate},REJECT"));
                format!("{predicate},{GAME}")
            } else if self.mode == Mode::Whitelist {
                format!("NOT,(({predicate})),DIRECT")
            } else {
                // Driver mode lets the accelerator intercept the original connection.
                // Anything it leaves to Meow must avoid subscription and relay nodes.
                format!("{predicate},DIRECT")
            };
            rules.insert(0, first);
        }
        config.rules = Some(rules);
        true
    }
}

// Keep Meow's working directory, selector cache and relative resources beside
// the original config. Only the managed child receives this temporary file.
pub struct RuntimeFile {
    pub path: PathBuf,
    #[cfg(windows)]
    _file: fs::File,
}

// Apply the same routing policy for local starts, service starts and reloads.
// The service transports a typed Config and the process flag separately.
pub(crate) fn apply_runtime(
    config: &mut Config,
    selection: &crate::proxy_chain::Chain,
    routing: &Routing,
) -> Result<bool> {
    routing.check_exit(config)?;
    selection.apply(config)?;
    let mut custom_processes = false;
    if !selection.enabled && config.mode.eq_ignore_ascii_case("rule") && routing.has_custom() {
        custom_processes = custom::prepend(config, &routing.custom);
    }
    let routed = routing.apply(config);
    if selection.enabled || routing.dedicated_exit() {
        config.strict = true;
    }
    Ok(custom_processes || (routed && routing.active().is_some_and(|names| !names.is_empty())))
}

pub(crate) fn document(config: &Config, processes: bool) -> Result<String> {
    let mut yaml = Vec::new();
    if processes {
        yaml.extend_from_slice(b"find-process-mode: always\n");
    }
    serde_yaml::to_writer(&mut yaml, config)?;
    Ok(String::from_utf8(yaml)?)
}

pub fn runtime_yaml(
    mut config: Config,
    selection: &crate::proxy_chain::Chain,
    routing: &Routing,
) -> Result<String> {
    let processes = apply_runtime(&mut config, selection, routing)?;
    document(&config, processes)
}

impl RuntimeFile {
    pub fn prepare(base: &Config, config_path: &Path) -> Result<Option<Self>> {
        let routing = Routing::load(config_path)?;
        let chain = crate::proxy_chain::Chain::load(config_path)?;
        if !chain.enabled && !routing.needs_rules(&base.mode) {
            return Ok(None);
        }
        let yaml = runtime_yaml(base.clone(), &chain, &routing)?;
        Self::create(config_path, &yaml).map(Some)
    }

    pub fn create(config_path: &Path, yaml: &str) -> Result<Self> {
        let path = config_path.with_file_name(format!(".meow-runtime-{}.yaml", std::process::id()));
        Self::write_new(path, yaml)
    }

    // Keep the startup overlay intact for rollback. The controller resolves
    // this random basename within its own home, never a client-provided path.
    pub(crate) fn for_reload(config_path: &Path, yaml: &str) -> Result<Self> {
        let home = config_path.with_file_name("meow");
        match fs::create_dir(&home) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        let meta = fs::symlink_metadata(&home)?;
        if !meta.is_dir() || meta.is_symlink() {
            bail!("内核配置目录不可用");
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                bail!("内核配置目录不可用");
            }
        }
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(|_| anyhow::anyhow!("无法生成临时文件名"))?;
        let name = format!(".meow-reload-{:032x}.yaml", u128::from_le_bytes(nonce));
        Self::write_new(home.join(name), yaml)
    }

    fn write_new(path: PathBuf, yaml: &str) -> Result<Self> {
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
        #[cfg(not(windows))]
        let guard = Self { path };
        file.write_all(yaml.as_bytes())?;
        file.flush()?;
        #[cfg(windows)]
        let guard = Self { path, _file: file };
        Ok(guard)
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
            ..Default::default()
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
    fn game_overlay_precedes_chain_and_keeps_local_settings_private() {
        let mut routing = Routing {
            mode: Mode::Games,
            games: vec!["Play.EXE".into()],
            accelerators: vec!["tunnel.exe".into()],
            exit: Some(GameExit::Adapter("Game Adapter".into())),
            ..Default::default()
        };
        routing.validate().unwrap();
        let base = Config {
            rules: Some(vec!["NETWORK,UDP,REJECT".into(), "MATCH,MEOW-CHAIN".into()]),
            ..Default::default()
        };
        let cfg = routing.effective(&base).unwrap();
        let rules = cfg.rules.unwrap();
        assert!(rules[0].ends_with(",MEOW-GAME"));
        assert!(rules[1].ends_with(",REJECT"));
        assert!(rules[2].ends_with(",DIRECT"));
        assert_eq!(&rules[3..], base.rules.as_ref().unwrap());
        assert_eq!(
            cfg.proxies.unwrap().last().unwrap().details["interface-name"],
            "Game Adapter"
        );
        routing.accelerators.push("PLAY.exe".into());
        assert!(routing.validate().is_err());
        routing.exit = Some(GameExit::Adapter("meowtun".into()));
        assert!(routing.check_exit(&base).is_err());
    }
    #[test]
    fn driver_needs_no_adapter_or_local_port() {
        let mut routing:Routing=serde_json::from_str(r#"{"mode":"games","whitelist":[],"blacklist":[],"games":["Game.exe"],"accelerators":["Boost.exe"],"exit":"driver"}"#).unwrap();
        routing.validate().unwrap();
        let base = Config {
            rules: Some(vec!["NETWORK,UDP,REJECT".into(), "MATCH,MEOW-CHAIN".into()]),
            ..Default::default()
        };
        let config = routing.effective(&base).unwrap();
        assert!(config.proxies.unwrap_or_default().is_empty());
        let rules = config.rules.unwrap();
        assert!(rules[0].contains("game") && rules[0].ends_with(",DIRECT"));
        assert!(rules[0].contains("boost"));
        assert_eq!(&rules[1..], base.rules.as_ref().unwrap());
        let mut edited = routing.clone();
        edited.whitelist.push("editor.exe".into());
        assert!(routing.same_policy(&edited));
        edited.accelerators.clear();
        assert!(!routing.same_policy(&edited));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        routing.save(&file).unwrap();
        assert_eq!(Routing::load(&file).unwrap(), routing);
    }
    #[test]
    fn empty_filters_and_driver_do_not_trigger_unneeded_process_lookup() {
        let mut routing = Routing {
            mode: Mode::Blacklist,
            ..Default::default()
        };
        assert!(!routing.has_policy());
        assert!(!routing.needs_rules("global"));
        routing.mode = Mode::Whitelist;
        assert!(routing.has_policy());
        let yaml = runtime_yaml(Config::default(), &Default::default(), &routing).unwrap();
        assert!(yaml.contains("MATCH,DIRECT"));
        assert!(!yaml.contains("find-process-mode: always"));
        routing.mode = Mode::Games;
        routing.games.push("game.exe".into());
        routing.exit = Some(GameExit::Driver);
        assert!(!routing.needs_rules("direct"));
        assert!(routing.needs_rules("rule"));
        routing.exit = Some(GameExit::Socks(9876));
        assert!(routing.needs_rules("direct"));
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
