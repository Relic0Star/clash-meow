# Clash Meow

Windows x64 桌面代理客户端，基于 Meow 内核、Rust 和 WebView2。**让游戏交给加速器，浏览器和其他应用继续使用 Clash 规则。** 也可以手动编排多跳链路，或在需要时开启本次网络保护。

[下载最新正式版](https://github.com/Relic0Star/clash-meow/releases/latest) · [使用说明](defaults/README.md) · [构建与测试](BUILD.md) · [反馈问题](https://github.com/Relic0Star/clash-meow/issues)

![Clash Meow 概览，包含 TUN、代理模式、加速器优先和带地区标识的快捷节点](docs/screenshots/overview.png)

> 以下界面和概览均截自实际客户端。节点、应用和规则使用演示数据，安装包不含订阅。

## 开始使用

> **升级提示**　从 v0.1.35 升级到 v0.1.36 无需重装 TUN 服务。如果从更早版本升级且平时用普通权限开启 TUN，请在安装时勾选「安装 TUN 服务」，让服务同步使用新内核。使用绿色版或应用内更新后，请先关闭网络保护和 TUN，再点击「概览 → TUN 模式」旁的齿轮，选择「修复服务」。

1. 在 [Releases](https://github.com/Relic0Star/clash-meow/releases/latest) 下载以 `-Setup.exe` 结尾的安装版，或将 `-windows-x64.zip` 完整解压到可写目录，运行 `clash-meow.exe`。安装程序未签名，可使用同页的 `SHA256SUMS.txt` 校验下载。
2. 首次启动默认为直连。打开「订阅」添加 HTTPS 链接、导入本地 YAML 或粘贴节点分享链接，启用配置后到「代理节点」选择节点并测速。
3. 在「概览」开启系统代理。需要接管更多应用时，点击「TUN 模式」开关旁的齿轮，选择「安装服务」。批准 Windows 管理员授权后，日常可用普通权限开启 TUN 和网络保护。旧版服务可在同一位置修复。

![点击概览中 TUN 模式旁的齿轮，可查看状态、安装或修复服务](docs/screenshots/tun-service.png)

## 让游戏和其他应用分开走

在「应用分流 → 游戏分流」选择实际联网的游戏进程，按加速器提供的出口选择模式。保存后重新连接游戏，浏览器、下载工具等仍按原策略联网。

| 加速器提供的能力 | 选择的出口 | 使用方法 |
| --- | --- | --- |
| 通过驱动识别游戏，没有独立网卡 | 无网卡兼容 | 先启动加速。名单内的连接绕开 Clash 节点，驱动未接管时会直连 |
| 有专用虚拟网卡 | 虚拟网卡 | 选中对应网卡，避免误选其他 VPN |
| 提供本机免认证代理端口 | SOCKS5 | 填写本机端口，使用 UDP 的游戏需要出口支持 UDP |

还可以单独指定需要直连的加速器后台进程。只想让部分应用使用 Clash 时选「白名单」，想排除个别应用时选「黑名单」。如果希望所有应用暂时让出 TUN 和系统代理，可改用「概览 → 加速器优先」。[查看适用条件](defaults/README.md#游戏分流)

![游戏分流，示例中已选择无网卡兼容和两个游戏进程](docs/screenshots/games.png)

## 按连接顺序编排链式代理

依次添加入口、中继和出口，调整顺序后可测试整条链路。选取两个兼容的加密节点后，点击「试测加密双跳」可先比较出口单跳和完整双跳的 HTTPS 耗时，不会切换当前连接。图中演示了从本机经香港、东京、新加坡到目标的三跳设置。关闭链路后恢复原来的订阅规则和代理模式。

启用时，应用分流优先，需经过链路的 TCP 按指定顺序转发，需代理的 UDP（含 QUIC）会被阻断。请在切换订阅前先关闭链路。[查看链路限制](defaults/README.md#链式代理)

![链式代理编辑器，左侧为三跳连接顺序，右侧可搜索和添加节点](docs/screenshots/chain.png)

## 在「安全」中开启网络保护

Windows 会分别保存已连接物理网卡的 IPv4 和 IPv6 DNS 设置。关闭保护或从托盘退出时会恢复原来的自动或手动设置，保留你在保护期间手动改成的其他地址。点击窗口的「×」会让程序留在托盘，保护继续运行。

点击「优选低延迟」可以测速并复测候选节点，只预选两次都成功的线路，确认后才会改变网络。也可以手动选择符合条件的 IP 或域名节点（含 VLESS Reality / Vision），检查原配置的 DNS 上游，按需添加域名、IP、CIDR 或阻断常见 HTTP 端口。在「加密 DNS」中可选择阿里云、腾讯 DNSPod、Cloudflare 或 Google 的 8 个 DoH 地址，默认使用阿里云 223.5.5.5。可以先测试解析耗时。确认启用时，域名节点通过所选服务器解析，并为本次会话固定一个公网 IP。保护期间使用加密 DNS，通过 Windows 动态过滤限制 IPv4 和 IPv6 出站。内核异常退出时，只要负责保护的管理器和服务仍在运行，阻断就会保留。

**使用前请确认有本机操作权限。** 已安装服务时可直接用普通权限开启，未安装时需以管理员身份运行。请先关闭应用分流、链式代理及加速器优先。确认后会自动准备 TUN，成功启用后会记住你的选择，下次启动时自动恢复。手动关闭会取消自动恢复。开启可能中断局域网和远程桌面。关闭保护、完全退出客户端或管理器进程结束时会解除阻断。访问网站仍应使用 HTTPS。[保护范围与恢复方式](defaults/README.md#本次网络保护)

![安全设置，演示加密节点、双栈故障阻断、HTTP 端口和自定义规则，总开关未开启](docs/screenshots/security.png)

## 日常使用

- **跨客户端导入**　支持 [Shadowsocks SIP008 v1](https://shadowsocks.org/doc/sip008.html) 和 sing-box JSON 中的兼容静态节点。仅转换节点，不导入 sing-box 的 DNS、路由和监听设置。也可导入 MASQUE 链接、使用 UUID 和服务器地址的 VMess 链接，以及带 Encryption 参数的 VLESS 链接。[查看格式示例与限制](defaults/README.md#导入其他客户端的节点)

- **订阅格式**　支持完整 Clash YAML、纯节点列表、逐行或数组形式的分享链接、Base64 和 gzip 压缩订阅。可导入 SS、VMess、VLESS、Trojan、Hysteria2、AnyTLS、HTTP(S)、SOCKS5、Snell、WireGuard 和 TrustTunnel 等链接。纯节点列表自动生成选择组。[查看参数范围和限制](defaults/README.md#订阅格式和节点协议)
- **TUIC v4/v5、SSR 和 Hysteria 1**　Meow 继续负责规则、分组和 TUN。活动配置含这些静态节点时自动启动一个随包提供的 [Mihomo v1.19.35](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.35) 进程。切回普通订阅后自动退出。[支持范围和导入方法](defaults/README.md#兼容节点)
- **订阅与节点**　按服务商返回的信息显示用量、上限和到期时间。缺少流量上限或到期时间时，可在订阅卡片[手动补填](defaults/README.md#订阅信息与覆盖升级)。[查看补填后的效果](docs/screenshots/subscription-plan.png)。支持地区旗帜、名称和地区代码搜索，节点每页显示 200 条。批量测速覆盖全部匹配节点，同时最多测 8 个，测完一个就显示一个。可随时停止并保留已完成的结果。
- **开机自启动**　在「设置」中开启后，登录 Windows 会自动启动内核和托盘，打开窗口时再加载 WebView2。默认关闭。
- **夜间模式**　点击左下角的月亮或太阳切换配色，也可以在「设置」中切换。重启后保留上次选择。[预览夜间界面](docs/screenshots/night.png)
- **自定义规则**　在「规则 → 添加规则」按域名、进程、IP 网段、端口或 TCP/UDP 分流到指定节点、策略组、直连或拦截。支持排序和单条启停。[查看匹配顺序](defaults/README.md#自定义规则)
- **关窗与托盘**　点击「×」释放 WebView2，保留内核和托盘管理器。重新打开沿用原内核。若想保留未保存的编辑，请最小化窗口。
- **连接与性能**　可查看实时流量、连接、规则和日志。兼容配置下切换代理模式可保留现有连接。VLESS（含 Vision）和 Trojan 支持 TCP + TLS 节点预连接，可在设置中关闭。
- **语言与更新**　支持简体中文、繁體中文、English 和日本語。启动时自动检查正式版，也可从「设置」手动检查。下载更新包遇到短暂断线时，同一次任务最多自动重试一次。服务器支持续传时会保留已下载的内容。完整文件校验通过并经你确认后，客户端才会重启更新。
- **传输兼容性**　外部订阅需使用有效证书和最终 HTTPS 地址，仅本机回环 IP 允许 HTTP。跨域跳转和跳过证书校验的旧配置需要调整。[升级前查看详情](defaults/README.md#传输安全)

## 从源码运行

在 Windows x64 上安装 [构建依赖](BUILD.md)，然后从项目根目录运行 PowerShell 命令。

```powershell
.\build-core.ps1 -Test
.\package.bat
.\clash-meow-windows-x64\clash-meow.exe
```

关闭 TUN 后，客户端可保留已断开的 Wintun 网卡以加快下次开启和切换订阅，退出时释放。覆盖安装时，Setup 会请求同一目录下的旧版从托盘退出。

[使用说明](defaults/README.md) · [构建与测试](BUILD.md) · [Windows 打包](package-guide.md)

## 目录

| 位置 | 内容 |
| --- | --- |
| `src/` | 进程管理、本地 API、桌面窗口、托盘与系统集成 |
| `frontend/` | WebView2 使用的 HTML、CSS 和 JavaScript |
| `meow-rs-core/` | Meow 0.32.0 应用入口、定制代理模块及上游许可文件 |
| `defaults/` | 发布包使用的空白配置和说明 |

## 本地数据

运行目录的 `config.yaml` 和 `data/` 可能包含订阅地址、节点凭据和个人偏好。它们不随源码分发。请使用打包脚本生成的 ZIP 分享程序，避免直接压缩已使用过的运行目录。

## 贡献者

感谢 [@Lhatage](https://github.com/Lhatage) 参与 Clash Meow 项目。

## 上游项目

- [Meow](https://github.com/meow-rs/meow-rs) 提供代理内核。[上游许可](meow-rs-core/official-release/meow-v0.32.0-x86_64-pc-windows-msvc/LICENSE) 随源码保留。
- Windows TUN 使用 [Wintun](https://www.wintun.net/)，构建脚本在缺少驱动时下载并校验官方 x64 文件。[Wintun 预编译文件许可](meow-rs-core/official-release/meow-v0.32.0-x86_64-pc-windows-msvc/LICENSE.wintun.txt) 随发布包提供。
