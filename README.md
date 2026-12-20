# Clash Meow

Clash Meow 是一款面向 Windows x64 的桌面代理客户端。Rust 管理器启动独立的 Meow 内核，通过本地控制接口管理订阅、节点、系统代理和 TUN。界面基于 WebView2，交互参考 Clash Verge。

## 下载

前往 [GitHub Releases](https://github.com/Relic0Star/clash-meow/releases/latest) 下载 Windows x64 版本。

- **安装版** 选择文件名以 `-Setup.exe` 结尾的安装程序，按向导完成安装。
- **绿色版** 选择文件名以 `-windows-x64.zip` 结尾的压缩包，完整解压到可写目录后运行 `clash-meow.exe`。

两个版本都使用空白直连配置。首次使用请在「订阅」中导入自己的配置。安装程序未签名，发布页提供 SHA-256 校验文件。

## 主要功能

- 启动时自动检查 GitHub 正式版。「设置」可手动检查更新或打开 [GitHub 仓库](https://github.com/Relic0Star/clash-meow)。从 v0.1.2 起，点击「下载更新」可在应用内下载和校验新版，准备好后再点击「重启并更新」。
- 点击左下角地球图标或「设置 → 界面语言」，在简体中文、繁體中文、English、日本語之间切换。

- 导入订阅链接或本地 YAML，更新和切换配置。订阅卡片展示提供商、上传下载用量、剩余额度、流量上限和到期时间。
- 节点列表按 200 条分页，搜索和批量测速覆盖当前组的全部匹配节点。可查看连接、规则和日志。首页、节点页和链式代理显示国家或地区旗帜，可用地区名称或代码搜索。
- 切换规则、全局和直连模式，管理 Windows 系统代理和 TUN。兼容配置下，单独更改代理模式可以保留现有连接。
- 「概览 → 加速器优先」支持自动避让其他虚拟网卡的公网路由，或手动选择「始终避让」。避让会暂停所有应用的 TUN 和本软件管理的系统代理，本地 HTTP 和 SOCKS 端口仍可使用。
- 按应用设置白名单或黑名单，支持从正在运行的进程中选择程序。
- 通过通知区域托盘显示窗口或退出，下次启动可恢复此前启用的 TUN。
- 为符合条件的 VLESS Vision 节点预先建立一条短时连接，减少连续访问时的握手等待。可在设置中关闭。

## 从源码运行

在 Windows x64 上安装 [构建依赖](BUILD.md)，然后从项目根目录运行 PowerShell 命令。

```powershell
.\build-core.ps1 -Test
.\package.bat
.\clash-meow-windows-x64\clash-meow.exe
```

首次运行使用空白直连配置。打开「订阅」导入并启用自己的配置，再到「代理节点」选择节点。使用 TUN 需要管理员权限。关闭窗口后程序会继续在托盘运行。关闭 TUN 后，客户端可保留已断开的 Wintun 网卡以加快下次开启和切换订阅，退出时释放。覆盖安装时，Setup 会请求同一目录下的旧版从托盘退出。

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

## 上游项目

- [Meow](https://github.com/meow-rs/meow-rs) 提供代理内核。[上游许可](meow-rs-core/official-release/meow-v0.32.0-x86_64-pc-windows-msvc/LICENSE) 随源码保留。
- Windows TUN 使用 [Wintun](https://www.wintun.net/)，构建脚本在缺少驱动时下载并校验官方 x64 文件。[Wintun 预编译文件许可](meow-rs-core/official-release/meow-v0.32.0-x86_64-pc-windows-msvc/LICENSE.wintun.txt) 随发布包提供。
