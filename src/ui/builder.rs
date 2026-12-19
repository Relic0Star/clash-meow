use crate::config::Config;
use crate::ui::components::{Button, Card, Input, Select, Switch, Table};

pub async fn build_ui() -> Result<(), Box<dyn std::error::Error>> {
    // UI 构建逻辑
    Ok(())
}

pub fn create_config_ui(config: &Config) -> Vec<Card> {
    let mut cards = Vec::new();

    // 基本配置卡片
    let basic_card = Card::new("基本配置", "配置 Clash 代理程序的基本设置")
        .add_action(Button::new("保存").variant("primary"));
    cards.push(basic_card);

    // DNS 配置卡片
    let dns_card = Card::new("DNS 配置", "配置 Clash 的 DNS 解析设置")
        .add_action(Button::new("保存").variant("primary"));
    cards.push(dns_card);

    // TUN 设备配置卡片
    let tun_card = Card::new("TUN 设备", "配置 Clash 的 TUN 设备")
        .add_action(Button::new("保存").variant("primary"));
    cards.push(tun_card);

    // 代理配置卡片
    let proxy_card = Card::new("代理配置", "管理代理服务器和代理组")
        .add_action(Button::new("添加代理").variant("outline"));
    cards.push(proxy_card);

    cards
}

pub fn create_proxies_ui(proxies: Vec<&str>) -> Table {
    let mut table = Table::new(vec!["名称", "类型", "延迟", "状态"]);

    for proxy in proxies {
        table = table.add_row(vec![proxy, "Shadowsocks", "100ms", "Active"]);
    }

    table
}

pub fn create_rules_ui() -> Table {
    let mut table = Table::new(vec!["域名", "策略", "类型", "操作"]);

    table = table.add_row(vec!["google.com", "PROXY", "DOMAIN", "编辑"]);
    table = table.add_row(vec!["github.com", "PROXY", "DOMAIN-SUFFIX", "编辑"]);
    table = table.add_row(vec!["192.168.0.0/16", "DIRECT", "IP-CIDR", "编辑"]);

    table
}
