# Windows x64 构建与测试

## 准备环境

- Rust 1.91 或更高版本，使用 `x86_64-pc-windows-msvc` 工具链。
- Visual Studio C++ Build Tools 和 Windows SDK，包含资源编译器 `rc.exe`。
- CMake、LLVM（含 libclang）、NASM 和 Perl。非标准路径可通过 `PATH` 和 `LIBCLANG_PATH` 指定。
- Microsoft Edge WebView2 Runtime 用于桌面界面。Node.js 20 或更高版本用于运行回归脚本。

## 编译

在项目根目录使用 PowerShell 运行以下命令。

```powershell
.\build-core.ps1 -Test
.\package.bat
```

第一步使用锁定版本的 Cargo 依赖编译 Meow，并将 `meow.exe` 放到 `release-windows/`。应用入口通过 Cargo 的本地依赖覆盖加载项目内的 `meow-proxy`。首次构建缺少驱动时，脚本会从 Wintun 官网获取 0.14.1 并校验压缩包和 x64 DLL。

第二步编译桌面管理器并生成 `clash-meow-windows-x64/` 和同名 ZIP。前端文件直接随管理器和发布包提供，无需额外的前端编译步骤。

- 依赖和 Wintun 已缓存时可运行 `.\build-core.ps1 -Offline -Test`。
- 只检查内核且保留现有发布文件时，可加 `-NoInstall`。
- 修改管理器或前端后，可单独运行 `.\package.bat`。

## 回归测试

以下测试使用独立临时配置和动态分配的本机端口。前两个测试也可通过环境变量 `MEOW_TEST_PORT` 指定空闲的管理端口。

```powershell
node verify-proxy-view.cjs
node verify-app-routing.cjs
.\verify-subscription.ps1
```

订阅测试也可直接运行 `node verify-config.cjs <解压目录>`。它使用本机 HTTP 服务模拟订阅，检查 DNS 和策略组字段、重复或已占用的端口、活动订阅保护、更新失败回滚、下载选项保留和清除订阅地址。无需提供真实订阅，也不会启用系统代理或 TUN。

安装好 Node.js 的 Playwright 模块和 Microsoft Edge 后，可运行 `node verify-preferences.cjs`。该脚本使用独立的本机管理端口，检查四种语言、偏好持久化、启动检查和更新提示。添加 `--live` 时请显式传入程序目录，例如 `node verify-preferences.cjs clash-meow-windows-x64 --live`，以同时验证 GitHub 发布接口。

## 性能回归

默认编译 WebView2 桌面界面。旧版 egui 源码保留在 `legacy-desktop` 可选功能中，可通过 `cargo check --locked --features legacy-desktop` 检查。

在已安装 Playwright 和 Edge 的 Windows 环境中，运行下面的命令。使用 `--large` 将并发回环连接数从 48 增至 240。

```powershell
node verify-performance.cjs clash-meow-windows-x64 --check --snapshot --large --resources
node verify-ui-load.cjs clash-meow-windows-x64
```

性能脚本会启动独立的管理器、Meow 和无窗口 Edge，使用临时目录、动态端口、180 个模拟节点、3,000 条域名规则以及 48 条本机回环连接。它不会启用系统代理或 TUN。对比旧版时，传入旧版解压目录并去掉 `--check` 和 `--snapshot`，避免检查旧版没有的接口。

- 每个页面连续采样 15 轮轮询。输出包含每轮请求数、管理器到 WebView 的平均响应正文大小和轮询耗时中位数。实际使用时的刷新周期仍为 2.5 秒。
- 批量测速使用固定响应，仅测量界面更新开销。真实网络延迟和代理吞吐量不在该测试范围内。
- `--resources` 记录连续 200 轮首页轮询期间管理器及其 Meow 子进程的 CPU 时间（加 `--long` 可提高至 1,000 轮），分开列出并计算总和。线程数、专用内存和工作集只统计管理器。浏览器进程不在采样范围内。
- `--snapshot` 验证连接列表稳定时只传输计数、流量变化时仍更新总量，以及连接总数不变时能识别不同连接。运行 `node verify-proxy-view.cjs clash-meow-windows-x64 --snapshot` 可检验鉴权、普通版本请求及重启后连接池隔离。
- `--check` 额外验证节点列表不会整表重建、隐藏页面暂停轮询、日志清空后的同步、设置更新和订阅保留。

大列表脚本用 3,000 个模拟节点检查分页、选中项、搜索、自动选择、离屏测速和旧批次取消。它还会检查导入和保存期间的页面跳转、重复提交和内核停止状态。使用 `--baseline` 记录旧版表现。

## 订阅与链路切换

在 Windows 运行 `node verify-switch.cjs <解压目录>`，脚本会创建 180 个模拟节点和 3,000 条域名规则，分别测试订阅、链式代理、代理模式和应用分流，核对策略组、规则和 Meow 子进程 PID。普通模式切换还会验证已建立的 HTTP CONNECT 回环隧道能继续收发数据。测试旧包时追加 `--baseline`，允许进程重启。脚本使用独立的回环端口，不会开启 TUN。

控制器、端口和启动参数兼容时，管理器通过本地 Meow 的 `PUT /configs` 更新运行配置，保留实际 TUN 开关及启动时选定的地址，校验链路和网卡状态后再保存。仅运行时配置带有启用状态，订阅和磁盘上的基础配置不记录临时网卡状态。配置超过接口大小限制、控制器不在本机或监听参数变化时沿用完整重启流程。内核切换规则时可能关闭现有 TCP 连接，Fake-IP 地址池变化时可能重建网卡。

仅切换代理模式、未启用应用分流及代理链时，通过本机控制器的 `PATCH /configs` 应用模式，确认生效后保存。控制器拒绝、实际状态不符或落盘失败时回滚。应用分流使用与订阅切换相同的运行配置更新流程。

界面使用 `PUT /api/core/tun` 并传入 `{"enable":true,"background":true}`。返回的 `pending` 表示目标状态，`enable` 为已确认的状态。通过 `GET /api/core/tun` 查询完成情况。省略 `background` 时仍等待最终结果。运行 `cargo test --locked live_reload` 可用模拟控制器验证网卡状态、写入顺序及驱动等待期间的页面读取。

## 桌面流量统计

从 Meow `0.32.0-clash.2` 起，管理器会在原有控制器上按需请求简要统计。内核使用已通过鉴权的 `GET /version` 响应，并通过请求头 `x-meow-snapshot` 选择 `summary` 或 `connections`。未指定该请求头时，版本和连接接口保持原有行为。

首页只读取累计上传、下载和活动连接数。连接页以连接 ID 序列判断是否需要重传列表，流量变化仍会返回最新总量。内核不支持简要统计时，管理器回退到 `/connections`。本地控制连接池与单次内核进程绑定，停止和重启时一同丢弃。

## Vision 预连接

设置项 `vision-preconnect` 默认开启，管理器通过子进程的 `MEOW_VISION_PRECONNECT` 传递开关。每个活跃节点最多准备一条连接，进程最多四条。从 `0.32.0-clash.3` 起，手动选中符合条件的 VLESS Vision 节点或成功建立普通 TCP 连接后，内核会在后台准备一次外层握手。握手限时 3 秒，就绪后最多保留 4 秒，过期即释放。仅在实际请求到达后才写入目标和业务数据。内部测速、UDP、代理链、启用多路复用或自定义套接字策略的连接不使用该预连接。

## 链式代理

管理器在 `data/proxy-chain.json` 保存开关和按入口到出口排列的节点名。`GET /api/proxy-chain` 返回选择和候选名称、协议，`PUT /api/proxy-chain` 接收 `{"enabled":true,"hops":["A","B"]}`。候选来自本地配置的静态节点。不会在此文件或接口中复制节点凭据。

启动时只向临时运行配置写入选中节点和 Meow 原生 `relay` 组。启用严格解析并核对控制器返回的成员顺序。应用分流的直连规则优先，之后拒绝 UDP，TCP 交给固定链路，末尾追加拒绝规则。停止内核后自动删除临时文件。

在 Windows 执行 `node verify-chain.cjs <解压目录> --ui` 可用本地 HTTP CONNECT 转发器、UDP 接收端及 Edge 验证链路顺序、故障、回滚、分流、重启和界面。去掉 `--ui` 可仅运行网络与 API 测试。脚本使用临时配置和独立回环端口，不启用系统代理或 TUN。

## 加速器优先

`PUT /api/core/accelerator` 接收 `{"mode":"off"}`、`{"mode":"auto"}` 或 `{"mode":"always"}`。从 `GET /api/core/tun` 返回的 `accelerator` 读取当前模式、实际避让状态和错误。选择保存在 `data/accelerator.json`，不覆盖原 TUN 偏好。

自动模式在 Windows 上通过 `NotifyRouteChange2` 监听 IPv4 路由变化，用 `GetIpForwardTable2` 和 `GetIfEntry2` 读取路由及接口状态。过滤自身网卡、物理网关、回环、只在本地使用的网段和未连接的网卡。检测到冲突时只暂停本实例的 TUN 和自己接管的系统代理。避让期间每两秒采样一次，连续三次未检测到冲突后恢复。关闭和始终避让模式不轮询路由。

`cargo test --locked accelerator` 覆盖 Windows 路由通知、网络重连、读取失败、状态持久化和延迟恢复。测试脚本不会变更外部网卡和路由。

## Windows 网卡和安装升级回归测试

在管理员 PowerShell 中运行 `node verify-tun-switch.cjs <解压目录>`。脚本使用真实的独立 Wintun 网卡和 198.19.232.1/30，运行前请确认该地址空闲。自动路由、接口探测和 DNS 劫持均关闭。脚本检查跨 Fake-IP 配置切换、模式切换、分流、加速器避让、重启、偏好恢复、关闭后的连接状态和再次开启耗时。已有其他虚拟网卡接管公网路由时，可追加 `--expect-conflict` 强制验证自动检测。对比旧版时追加 `--baseline`。

运行 `.\verify-installer.ps1 -Directory <解压目录> -Compiler <ISCC.exe 路径>` 可编译独立测试安装程序。它在临时目录创建两个模拟旧版托盘窗口，验证只退出目标实例、保留配置和订阅、替换程序文件。测试不创建快捷方式或卸载项，不启动安装后的客户端。实际跨权限提升需要手动确认。

`node verify-config.cjs <解压目录>` 同时覆盖大于 2 MiB 的配置导入与编辑、换行 Base64、订阅响应头、后台查询乱序、登录页误响应、配置不变、失败回滚和清除链接后的缓存。运行 `node verify-preferences.cjs <解压目录>` 可验证四种语言下的额度、超额、过期和缺失状态。

## 节点旗帜

旗帜图集、区域代码、识别脚本和 MIT 许可文本从 frontend/ 嵌入管理器，打包和应用内更新沿用原文件列表。普通构建无需重新生成图集。要重新生成，可安装 sharp 0.35.6 和 flag-icons 7.5.0 后执行 `node build-flags.cjs`，或把解包后的 flag-icons 目录作为首个参数。来源见 [flag-icons](https://github.com/lipis/flag-icons)。

在 Windows 运行 `node verify-flags.cjs <解压目录>`，使用本机回环端口、临时配置和 Edge 验证旗帜、地区搜索、保留节点原名和链路顺序。可用 MEOW_TEST_MMDB 指定已有 Country.mmdb 进行附加离线测试，可用 MEOW_TEST_SCREENSHOTS 指定截图目录。
