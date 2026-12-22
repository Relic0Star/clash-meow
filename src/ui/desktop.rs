use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

const API: &str = "http://127.0.0.1:9090";
const BG: egui::Color32 = egui::Color32::from_rgb(12, 18, 30);
const SIDEBAR: egui::Color32 = egui::Color32::from_rgb(15, 23, 38);
const PANEL: egui::Color32 = egui::Color32::from_rgb(20, 28, 43);
const PANEL_2: egui::Color32 = egui::Color32::from_rgb(25, 36, 54);
const TEXT: egui::Color32 = egui::Color32::from_rgb(226, 232, 240);
const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);
const BLUE: egui::Color32 = egui::Color32::from_rgb(96, 165, 250);
const GREEN: egui::Color32 = egui::Color32::from_rgb(52, 211, 153);
const YELLOW: egui::Color32 = egui::Color32::from_rgb(251, 191, 36);

pub fn run() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([880.0, 600.0])
            .with_title("Clash Meow"),
        ..Default::default()
    };
    eframe::run_native(
        "Clash Meow",
        options,
        Box::new(|cc| {
            configure_fonts(&cc.egui_ctx);
            Ok(Box::new(DesktopApp::default()))
        }),
    )
}

fn configure_fonts(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG;
    visuals.panel_fill = PANEL;
    visuals.faint_bg_color = PANEL_2;
    visuals.extreme_bg_color = egui::Color32::from_rgb(8, 13, 23);
    visuals.override_text_color = Some(TEXT);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.noninteractive.fg_stroke.color = TEXT;
    visuals.widgets.inactive.bg_fill = PANEL_2;
    visuals.widgets.inactive.fg_stroke.color = TEXT;
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(43, 78, 126);
    visuals.widgets.hovered.fg_stroke.color = egui::Color32::WHITE;
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.widgets.active.fg_stroke.color = egui::Color32::WHITE;
    visuals.widgets.open.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.widgets.open.fg_stroke.color = egui::Color32::WHITE;
    visuals.selection.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.selection.stroke.color = egui::Color32::WHITE;
    ctx.set_visuals(visuals);
    ctx.set_pixels_per_point(1.0);

    let mut candidates = vec![
        "C:\\Windows\\Fonts\\Deng.ttf".to_owned(),
        "C:\\Windows\\Fonts\\simhei.ttf".to_owned(),
        "C:\\Windows\\Fonts\\NotoSansSC-VF.ttf".to_owned(),
        "C:\\Windows\\Fonts\\msyh.ttc".to_owned(),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(
                0,
                dir.join("NotoSansSC-VF.ttf").to_string_lossy().into_owned(),
            );
        }
    }
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            let mut fonts = egui::FontDefinitions::default();
            fonts
                .font_data
                .insert("cjk".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".into());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "cjk".into());
            ctx.set_fonts(fonts);
            return;
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct AppState {
    manager: String,
    core: String,
    message: String,
    mode: String,
    port: u16,
    #[serde(rename = "socks-port")]
    socks_port: u16,
    proxy_count: usize,
    rule_count: usize,
    #[serde(default)]
    core_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Profile {
    id: String,
    name: String,
    active: bool,
}

#[derive(Debug, Clone)]
enum Reply {
    State(Result<AppState, String>),
    Profiles(Result<Vec<Profile>, String>),
    Saved(Result<String, String>),
    Activated(Result<String, String>),
    Core(Result<String, String>),
    SystemProxy(Result<String, String>),
    Data(&'static str, Result<serde_json::Value, String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    Profiles,
    Proxies,
    Connections,
    Rules,
    Logs,
    Settings,
}

struct DesktopApp {
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
    page: Page,
    busy: bool,
    last_refresh: Instant,
    state: AppState,
    profiles: Vec<Profile>,
    message: String,
    mode: String,
    port: String,
    socks_port: String,
    import_path: String,
    core_path: String,
    proxies: serde_json::Value,
    groups: serde_json::Value,
    rules: serde_json::Value,
    connections: serde_json::Value,
    traffic: serde_json::Value,
    logs: Vec<String>,
    system_proxy_enabled: bool,
    selected_group: String,
    delay_results: HashMap<String, String>,
}

impl Default for DesktopApp {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            tx,
            rx,
            page: Page::Dashboard,
            busy: false,
            last_refresh: Instant::now() - Duration::from_secs(10),
            state: AppState::default(),
            profiles: Vec::new(),
            message: String::new(),
            mode: "rule".into(),
            port: "7890".into(),
            socks_port: "7891".into(),
            import_path: String::new(),
            core_path: String::new(),
            proxies: serde_json::json!({}),
            groups: serde_json::json!({}),
            rules: serde_json::json!({}),
            connections: serde_json::json!({}),
            traffic: serde_json::json!({}),
            logs: Vec::new(),
            system_proxy_enabled: false,
            selected_group: String::new(),
            delay_results: HashMap::new(),
        };
        app.refresh();
        app
    }
}

impl DesktopApp {
    fn request(&self, task: impl FnOnce(Sender<Reply>) + Send + 'static) {
        let tx = self.tx.clone();
        thread::spawn(move || task(tx));
    }

    fn refresh(&mut self) {
        self.busy = true;
        self.last_refresh = Instant::now();
        self.request(|tx| {
            let state = reqwest::blocking::get(format!("{API}/api/state"))
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<AppState>())
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::State(state));

            let profiles = reqwest::blocking::get(format!("{API}/api/profiles"))
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<Vec<Profile>>())
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Profiles(profiles));

            if let Ok(client) = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
            {
                for (key, path) in [
                    ("proxies", "/api/core/proxies"),
                    ("groups", "/api/core/groups"),
                    ("rules", "/api/core/rules"),
                    ("connections", "/api/core/connections"),
                    ("traffic", "/api/core/traffic"),
                    ("logs", "/api/logs"),
                    ("system-proxy", "/api/system-proxy"),
                ] {
                    let result = client
                        .get(format!("{API}{path}"))
                        .send()
                        .and_then(|r| r.error_for_status())
                        .and_then(|r| r.json::<serde_json::Value>())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(Reply::Data(key, result));
                }
            }
        });
    }

    fn save(&mut self) {
        let Some(port) = self.port.parse::<u16>().ok().filter(|v| *v > 0) else {
            self.message = "HTTP 端口必须是 1 到 65535".into();
            return;
        };
        let Some(socks_port) = self.socks_port.parse::<u16>().ok().filter(|v| *v > 0) else {
            self.message = "SOCKS 端口必须是 1 到 65535".into();
            return;
        };
        let mode = self.mode.clone();
        let core_path = self.core_path.trim().to_owned();
        self.busy = true;
        self.request(move |tx| {
            let client = reqwest::blocking::Client::new();
            let result = (|| -> Result<String, Box<dyn std::error::Error>> {
                let mut config: serde_json::Value = client
                    .get(format!("{API}/v1/config"))
                    .send()?
                    .error_for_status()?
                    .json()?;
                let object = config.as_object_mut().ok_or("当前配置不是对象")?;
                object.insert("port".into(), serde_json::json!(port));
                object.insert("socks-port".into(), serde_json::json!(socks_port));
                object.insert("mode".into(), serde_json::json!(mode));
                if core_path.is_empty() {
                    object.remove("core-path");
                } else {
                    object.insert("core-path".into(), serde_json::json!(core_path));
                }
                client
                    .post(format!("{API}/v1/config"))
                    .json(&config)
                    .send()?
                    .error_for_status()?;
                Ok("配置保存成功".into())
            })()
            .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Saved(result));
        });
    }

    fn activate(&mut self, id: String) {
        self.busy = true;
        self.request(move |tx| {
            let result = reqwest::blocking::Client::new()
                .post(format!("{API}/api/profiles/{id}/activate"))
                .send()
                .and_then(|r| r.error_for_status())
                .map(|_| "配置已切换，运行中的核心已自动重载".to_owned())
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Activated(result));
        });
    }

    fn core_action(&mut self, start: bool) {
        self.busy = true;
        self.request(move |tx| {
            let route = if start { "start" } else { "stop" };
            let result = reqwest::blocking::Client::new()
                .post(format!("{API}/api/core/{route}"))
                .send()
                .and_then(|r| {
                    if r.status().is_success() {
                        r.json::<serde_json::Value>().map_err(reqwest::Error::from)
                    } else {
                        Err(r.error_for_status().unwrap_err())
                    }
                })
                .map(|v| v["message"].as_str().unwrap_or("操作完成").to_owned())
                .map_err(|e| human_http_error(&e.to_string()));
            let _ = tx.send(Reply::Core(result));
        });
    }

    fn system_proxy(&mut self, enable: bool) {
        self.busy = true;
        self.request(move |tx| {
            let client = reqwest::blocking::Client::new();
            let result = if enable {
                client.post(format!("{API}/api/system-proxy")).send()
            } else {
                client.delete(format!("{API}/api/system-proxy")).send()
            }
            .and_then(|r| r.error_for_status())
            .map(|_| {
                if enable {
                    "系统代理已开启".to_owned()
                } else {
                    "系统代理已关闭".to_owned()
                }
            })
            .map_err(|e| e.to_string());
            let _ = tx.send(Reply::SystemProxy(result));
        });
    }

    fn select_proxy(&mut self, group: String, node: String) {
        self.request(move |tx| {
            let result = reqwest::blocking::Client::new()
                .put(format!(
                    "{API}/api/core/groups/{}/select",
                    path_escape(&group)
                ))
                .json(&serde_json::json!({ "name": node }))
                .send()
                .and_then(|r| r.error_for_status())
                .map(|_| format!("{group} 已切换到 {node}"))
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Core(result));
        });
    }

    fn test_delay(&mut self, name: String) {
        self.request(move |tx| {
            let result = reqwest::blocking::Client::new()
                .get(format!(
                    "{API}/api/core/proxies/{}/delay",
                    path_escape(&name)
                ))
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<serde_json::Value>())
                .map(|v| {
                    v["delay"]
                        .as_u64()
                        .map(|n| format!("{n} ms"))
                        .unwrap_or_else(|| v.to_string())
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Data(
                "delay",
                result.map(|value| serde_json::json!({ "name": name, "value": value })),
            ));
        });
    }

    fn close_connections(&mut self) {
        self.request(|tx| {
            let result = reqwest::blocking::Client::new()
                .delete(format!("{API}/api/core/connections/close"))
                .send()
                .and_then(|r| r.error_for_status())
                .map(|_| "已关闭全部连接".to_owned())
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Core(result));
        });
    }

    fn clear_logs(&mut self) {
        self.request(|tx| {
            let result = reqwest::blocking::Client::new()
                .post(format!("{API}/api/logs/clear"))
                .send()
                .and_then(|r| r.error_for_status())
                .map(|_| "日志缓冲已清空".to_owned())
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Core(result));
        });
    }

    fn import_profile(&mut self) {
        let path = self.import_path.trim().to_owned();
        if path.is_empty() {
            self.message = "请填写 YAML 文件路径".into();
            return;
        }
        self.busy = true;
        self.request(move |tx| {
            let result = reqwest::blocking::Client::new()
                .post(format!("{API}/api/profiles"))
                .json(&serde_json::json!({ "path": path }))
                .send()
                .and_then(|r| r.error_for_status())
                .and_then(|r| r.json::<Profile>())
                .map(|p| format!("已导入配置：{}", p.name))
                .map_err(|e| e.to_string());
            let _ = tx.send(Reply::Saved(result));
        });
    }

    fn consume_replies(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            self.busy = false;
            match reply {
                Reply::State(Ok(state)) => {
                    self.mode = state.mode.clone();
                    self.port = state.port.to_string();
                    self.socks_port = state.socks_port.to_string();
                    self.core_path = state.core_path.clone().unwrap_or_default();
                    self.state = state;
                }
                Reply::State(Err(error)) => {
                    self.state.core = "error".into();
                    self.state.message = error;
                }
                Reply::Profiles(Ok(profiles)) => self.profiles = profiles,
                Reply::Profiles(Err(error)) => self.message = error,
                Reply::Saved(Ok(message)) | Reply::Activated(Ok(message)) => {
                    self.message = message;
                    self.refresh();
                }
                Reply::Saved(Err(error))
                | Reply::Activated(Err(error))
                | Reply::Core(Err(error)) => {
                    self.message = error;
                }
                Reply::Core(Ok(message)) => {
                    self.message = message;
                    self.refresh();
                }
                Reply::SystemProxy(Ok(message)) => {
                    self.message = message;
                    self.refresh();
                }
                Reply::SystemProxy(Err(error)) => self.message = error,
                Reply::Data(key, Ok(value)) => match key {
                    "proxies" => self.proxies = value,
                    "groups" => self.groups = value,
                    "rules" => self.rules = value,
                    "connections" => self.connections = value,
                    "traffic" => self.traffic = value,
                    "logs" => {
                        self.logs = value["logs"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|item| item.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                    }
                    "system-proxy" => {
                        self.system_proxy_enabled = value["enabled"].as_bool().unwrap_or(false)
                    }
                    "delay" => {
                        if let (Some(name), Some(delay)) =
                            (value["name"].as_str(), value["value"].as_str())
                        {
                            self.delay_results.insert(name.into(), delay.into());
                        }
                    }
                    _ => {}
                },
                Reply::Data(_, Err(_)) => {}
            }
        }
    }

    fn nav(ui: &mut egui::Ui, page: &mut Page, label: &str, target: Page, icon: &str) {
        let selected = *page == target;
        let fill = if selected {
            egui::Color32::from_rgb(38, 93, 161)
        } else {
            egui::Color32::TRANSPARENT
        };
        let response = ui.add_sized(
            [ui.available_width(), 40.0],
            egui::Button::new(
                egui::RichText::new(format!("{icon}  {label}"))
                    .size(14.0)
                    .color(TEXT),
            )
            .fill(fill)
            .stroke(if selected {
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(78, 147, 224))
            } else {
                egui::Stroke::NONE
            })
            .rounding(egui::Rounding::same(8.0)),
        );
        if response.clicked() {
            *page = target;
        }
    }

    fn card(ui: &mut egui::Ui, title: &str, value: &str, accent: egui::Color32) {
        egui::Frame::none()
            .fill(PANEL)
            .stroke(egui::Stroke::new(
                1.0_f32,
                egui::Color32::from_rgb(45, 67, 96),
            ))
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::symmetric(16.0, 14.0))
            .show(ui, |ui| {
                ui.set_min_height(68.0);
                ui.colored_label(MUTED, egui::RichText::new(title).size(13.0));
                ui.add_space(5.0);
                ui.colored_label(accent, egui::RichText::new(value).size(23.0).strong());
            });
    }

    fn render_dashboard(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(egui::RichText::new("运行总览").size(27.0).strong());
            ui.add_space(8.0);
            ui.colored_label(MUTED, "HOME");
        });
        ui.colored_label(MUTED, "代理核心、流量和系统代理状态");
        ui.add_space(20.0);
        let connection_count = self.connections["connections"]
            .as_array()
            .map(|items| items.len())
            .unwrap_or(0)
            .to_string();
        let core_color = if self.state.core == "running" {
            GREEN
        } else {
            YELLOW
        };
        let proxy_label = if self.system_proxy_enabled {
            "已开启"
        } else {
            "已关闭"
        };
        let proxy_color = if self.system_proxy_enabled {
            GREEN
        } else {
            MUTED
        };
        egui::Grid::new("stats")
            .num_columns(3)
            .spacing([12.0, 12.0])
            .show(ui, |ui| {
                Self::card(ui, "核心状态", core_label(&self.state.core), core_color);
                Self::card(ui, "当前模式", &self.mode, BLUE);
                Self::card(ui, "系统代理", proxy_label, proxy_color);
                ui.end_row();
                Self::card(ui, "HTTP 端口", &self.port, TEXT);
                Self::card(ui, "SOCKS 端口", &self.socks_port, TEXT);
                Self::card(ui, "活跃连接", &connection_count, BLUE);
                ui.end_row();
            });
        ui.add_space(20.0);
        egui::Frame::none()
            .fill(PANEL)
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("快速操作");
                    ui.add_space(16.0);
                    if ui.button("启动核心").clicked() {
                        self.core_action(true);
                    }
                    if ui.button("停止核心").clicked() {
                        self.core_action(false);
                    }
                    if ui.button("开启系统代理").clicked() {
                        self.system_proxy(true);
                    }
                    if ui.button("关闭系统代理").clicked() {
                        self.system_proxy(false);
                    }
                });
                ui.separator();
                ui.colored_label(MUTED, format!("流量：{}", pretty_json(&self.traffic)));
            });
        if !self.message.is_empty() {
            ui.add_space(12.0);
            ui.colored_label(BLUE, &self.message);
        }
    }

    fn render_profiles(&mut self, ui: &mut egui::Ui) {
        ui.heading("配置文件");
        ui.colored_label(MUTED, "导入、管理和激活 Clash YAML 配置");
        ui.add_space(14.0);
        egui::Frame::none()
            .fill(PANEL)
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("YAML 路径");
                    ui.text_edit_singleline(&mut self.import_path);
                    if ui.button("导入并校验").clicked() {
                        self.import_profile();
                    }
                });
                ui.separator();
                for profile in self.profiles.clone() {
                    ui.horizontal(|ui| {
                        ui.strong(&profile.name);
                        ui.colored_label(MUTED, &profile.id);
                        if profile.active {
                            ui.colored_label(GREEN, "当前配置");
                        } else if ui.button("切换").clicked() {
                            self.activate(profile.id.clone());
                        }
                    });
                }
            });
    }

    fn render_proxies(&mut self, ui: &mut egui::Ui) {
        ui.heading("代理与策略");
        ui.colored_label(MUTED, "选择策略组、测试节点并查看当前流量");
        ui.add_space(14.0);
        let groups: Vec<(String, String, Vec<String>)> = self.groups["proxies"]
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .map(|(name, value)| {
                        let current = value["now"].as_str().unwrap_or("未知").to_owned();
                        let nodes = value["all"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|item| item.as_str().map(str::to_owned))
                                    .collect()
                            })
                            .unwrap_or_default();
                        (name.clone(), current, nodes)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if self.selected_group.is_empty() {
            self.selected_group = groups
                .first()
                .map(|item| item.0.clone())
                .unwrap_or_default();
        }
        ui.horizontal(|ui| {
            ui.label("策略组");
            egui::ComboBox::from_id_salt("proxy_group")
                .selected_text(if self.selected_group.is_empty() {
                    "选择策略组"
                } else {
                    &self.selected_group
                })
                .show_ui(ui, |ui| {
                    for (name, _, _) in &groups {
                        ui.selectable_value(&mut self.selected_group, name.clone(), name);
                    }
                });
            if ui.button("关闭全部连接").clicked() {
                self.close_connections();
            }
        });
        let selected = groups
            .iter()
            .find(|item| item.0 == self.selected_group)
            .cloned();
        if let Some((group_name, current, nodes)) = selected {
            ui.add_space(12.0);
            ui.label(format!("{group_name}  ·  当前节点：{current}"));
            egui::ScrollArea::vertical()
                .max_height(300.0)
                .show(ui, |ui| {
                    for node in nodes {
                        let is_current = current == node;
                        egui::Frame::none()
                            .fill(if is_current {
                                egui::Color32::from_rgb(24, 52, 75)
                            } else {
                                PANEL
                            })
                            .rounding(egui::Rounding::same(7.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(is_current, &node).clicked() {
                                        self.select_proxy(group_name.clone(), node.clone());
                                    }
                                    if ui.small_button("测速").clicked() {
                                        self.test_delay(node.clone());
                                    }
                                    if let Some(delay) = self.delay_results.get(&node) {
                                        ui.colored_label(GREEN, delay);
                                    }
                                });
                            });
                    }
                });
        } else {
            ui.colored_label(MUTED, "核心未运行或暂无策略组数据");
        }
        ui.add_space(14.0);
        ui.colored_label(MUTED, format!("流量：{}", pretty_json(&self.traffic)));
    }

    fn render_connections(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("连接");
            if ui.button("关闭全部连接").clicked() {
                self.close_connections();
            }
        });
        ui.colored_label(MUTED, "实时连接、目标地址和匹配规则");
        ui.add_space(12.0);
        let rows = self.connections["connections"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (index, row) in rows.iter().enumerate() {
                egui::Frame::none()
                    .fill(PANEL)
                    .rounding(egui::Rounding::same(7.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(MUTED, format!("#{:03}", index + 1));
                            ui.label(row["metadata"]["sourceIP"].as_str().unwrap_or("-"));
                            ui.label("→");
                            ui.label(row["metadata"]["destinationIP"].as_str().unwrap_or("-"));
                            ui.colored_label(BLUE, row["metadata"]["host"].as_str().unwrap_or("-"));
                            ui.weak(row["metadata"]["rule"].as_str().unwrap_or("-"));
                        });
                    });
            }
            if rows.is_empty() {
                ui.colored_label(MUTED, "暂无连接");
            }
        });
    }

    fn render_rules(&mut self, ui: &mut egui::Ui) {
        ui.heading("规则");
        ui.colored_label(MUTED, "当前配置的路由规则");
        ui.add_space(14.0);
        let rules = self.rules["rules"].as_array().cloned().unwrap_or_default();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (index, rule) in rules.iter().enumerate() {
                egui::Frame::none()
                    .fill(PANEL)
                    .rounding(egui::Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(MUTED, format!("{:02}", index + 1));
                            ui.monospace(rule["type"].as_str().unwrap_or("rule"));
                            ui.label(rule["payload"].as_str().unwrap_or(""));
                            ui.weak("→");
                            ui.colored_label(BLUE, rule["proxy"].as_str().unwrap_or(""));
                        });
                    });
            }
            if rules.is_empty() {
                ui.colored_label(MUTED, "暂无规则");
            }
        });
    }

    fn render_logs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("运行日志");
            if ui.button("清空日志").clicked() {
                self.clear_logs();
            }
        });
        ui.add_space(10.0);
        egui::Frame::none()
            .fill(egui::Color32::from_rgb(8, 13, 23))
            .rounding(egui::Rounding::same(8.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.colored_label(MUTED, line);
                        }
                        if self.logs.is_empty() {
                            ui.colored_label(MUTED, "暂无日志");
                        }
                    });
            });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("设置");
        ui.colored_label(MUTED, "核心路径、端口、工作模式和系统代理");
        ui.add_space(14.0);
        egui::Frame::none()
            .fill(PANEL)
            .rounding(egui::Rounding::same(10.0))
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.label("连接参数");
                ui.horizontal(|ui| {
                    ui.label("HTTP");
                    ui.text_edit_singleline(&mut self.port);
                    ui.label("SOCKS");
                    ui.text_edit_singleline(&mut self.socks_port);
                });
                ui.add_space(8.0);
                ui.label("meow-rs 核心路径");
                ui.text_edit_singleline(&mut self.core_path);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label("工作模式");
                    egui::ComboBox::from_id_salt("mode")
                        .selected_text(&self.mode)
                        .show_ui(ui, |ui| {
                            for mode in ["rule", "global", "direct"] {
                                ui.selectable_value(&mut self.mode, mode.into(), mode);
                            }
                        });
                    if ui.button("保存配置").clicked() {
                        self.save();
                    }
                });
                ui.separator();
                ui.colored_label(
                    if self.system_proxy_enabled {
                        GREEN
                    } else {
                        MUTED
                    },
                    format!(
                        "系统代理：{}",
                        if self.system_proxy_enabled {
                            "已开启"
                        } else {
                            "已关闭"
                        }
                    ),
                );
                ui.horizontal(|ui| {
                    if ui.button("开启系统代理").clicked() {
                        self.system_proxy(true);
                    }
                    if ui.button("关闭系统代理").clicked() {
                        self.system_proxy(false);
                    }
                });
            });
    }
}

impl eframe::App for DesktopApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.consume_replies();
        if self.last_refresh.elapsed() > Duration::from_secs(8) && !self.busy {
            self.refresh();
        }
        ctx.request_repaint_after(Duration::from_millis(300));

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(18, 29, 47))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgb(45, 67, 96),
                    ))
                    .inner_margin(egui::Margin::symmetric(22.0, 13.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        BLUE,
                        egui::RichText::new("🐱  Clash Meow").size(19.0).strong(),
                    );
                    ui.separator();
                    let running = self.state.core == "running";
                    ui.colored_label(
                        if running { GREEN } else { YELLOW },
                        format!("● {}", core_label(&self.state.core)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("⟳  刷新").clicked() {
                            self.refresh();
                        }
                        if self.busy {
                            ui.spinner();
                        }
                    });
                });
            });

        egui::SidePanel::left("sidebar")
            .resizable(false)
            .default_width(190.0)
            .frame(
                egui::Frame::none()
                    .fill(SIDEBAR)
                    .inner_margin(egui::Margin::symmetric(10.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.add_space(5.0);
                ui.colored_label(MUTED, "工作台");
                ui.add_space(8.0);
                Self::nav(ui, &mut self.page, "总览", Page::Dashboard, "⌂");
                Self::nav(ui, &mut self.page, "配置文件", Page::Profiles, "▣");
                Self::nav(ui, &mut self.page, "代理与策略", Page::Proxies, "⇄");
                Self::nav(ui, &mut self.page, "连接", Page::Connections, "◌");
                Self::nav(ui, &mut self.page, "规则", Page::Rules, "≡");
                Self::nav(ui, &mut self.page, "日志", Page::Logs, "▤");
                ui.add_space(18.0);
                ui.colored_label(MUTED, "系统");
                ui.add_space(8.0);
                Self::nav(ui, &mut self.page, "设置", Page::Settings, "⚙");
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.colored_label(MUTED, concat!("管理器 ", env!("CARGO_PKG_VERSION")));
                    ui.colored_label(MUTED, "Clash Meow");
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(24.0, 20.0)),
            )
            .show(ctx, |ui| match self.page {
                Page::Dashboard => self.render_dashboard(ui),
                Page::Profiles => self.render_profiles(ui),
                Page::Proxies => self.render_proxies(ui),
                Page::Connections => self.render_connections(ui),
                Page::Rules => self.render_rules(ui),
                Page::Logs => self.render_logs(ui),
                Page::Settings => self.render_settings(ui),
            });
    }
}

fn path_escape(value: &str) -> String {
    value
        .bytes()
        .flat_map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                vec![byte as char]
            } else {
                format!("%{byte:02X}").chars().collect()
            }
        })
        .collect()
}

fn pretty_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(object) if object.is_empty() => "暂无数据".into(),
        serde_json::Value::Array(items) if items.is_empty() => "暂无数据".into(),
        _ => value.to_string(),
    }
}

fn human_http_error(value: &str) -> String {
    if value.contains("400 Bad Request") {
        "meow-rs 内核未配置或文件不存在，请在设置中填写 meow.exe 路径".into()
    } else {
        value.to_owned()
    }
}

fn core_label(value: &str) -> &str {
    match value {
        "running" => "运行中",
        "starting" => "启动中",
        "stopped" => "已停止",
        "missing" => "未配置",
        "error" => "错误",
        "" => "检测中",
        _ => value,
    }
}
