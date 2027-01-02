# Windows x64 构建与测试

## 准备环境

- Rust 1.91 或更高版本，使用 `x86_64-pc-windows-msvc` 工具链。
- Visual Studio C++ Build Tools 和 Windows SDK，包含资源编译器 `rc.exe`。
- CMake、LLVM（含 libclang）、NASM 和 Perl。非标准路径可通过 `PATH` 和 `LIBCLANG_PATH` 指定。
- Microsoft Edge WebView2 Runtime 用于桌面界面。Node.js 20 或更高版本用于运行回归脚本。

## 编译

单独运行管理器的 `cargo build`、`cargo test` 或 Clippy 前，先执行 `.\prepare-compat.ps1`。打包入口 `package.bat` 会自动执行此步骤。脚本从 [Mihomo v1.19.35](https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.35) 下载 Windows amd64 v1 压缩包，校验 SHA-256 后缓存到 `target/compat`。离线构建时预先放入同一压缩包，再执行 `.\prepare-compat.ps1 -Offline`。清空 target 后需重新准备。

管理器内嵌原始压缩包，按需解压并再次校验可执行文件。Meow 和兼容进程之间仅使用本机回环地址，每个节点使用独立的临时凭据。回归测试使用 `node verify-compat.cjs clash-meow-windows-x64`，需将 `MEOW_TEST_MIHOMO`、`MEOW_HY1_SERVER` 和 `MEOW_TEST_OPENSSL` 分别指向 Mihomo v1.19.35、Hysteria 1.3.5 和 OpenSSL 可执行文件。临时证书只用于本次测试，不导入系统证书库。

在项目根目录使用 PowerShell 运行以下命令。

```powershell
.\build-core.ps1 -Test
.\package.bat
```

第一步使用锁定版本的 Cargo 依赖编译 Meow，并将 `meow.exe` 放到 `release-windows/`。应用入口通过 Cargo 的本地依赖覆盖加载项目内的 `meow-proxy`、`meow-common` 和 `meow-listener`。首次构建缺少驱动时，脚本会从 Wintun 官网获取 0.14.1 并校验压缩包和 x64 DLL。

第二步编译桌面管理器并生成 `clash-meow-windows-x64/` 和同名 ZIP。前端文件直接随管理器和发布包提供，无需额外的前端编译步骤。

- 依赖和 Wintun 已缓存时可运行 `.\build-core.ps1 -Offline -Test`。
- 只检查内核且保留现有发布文件时，可加 `-NoInstall`。
- 修改管理器或前端后，可单独运行 `.\package.bat`。

## 回归测试

兼容节点完整回归可运行 `node verify-compat.cjs <解压目录> --reorder --scale --lifecycle --faults --soak`。脚本在本机创建临时协议端点，验证 TCP / UDP、错误指纹、重复节点重排、500 和 2,000 个混合节点、8 路并发测速、连续切换和失败回滚。故障测试只终止本次启动的临时管理器下的兼容进程，检查有限重试、原生节点、手动恢复和退出清理。对照旧版可单独运行 `--lifecycle --baseline`。计时只包含本地操作。

使用 `--lifecycle --endurance` 连续切换 200 次，也可传入 `--endurance=800` 延长测试。每次切换后都发起一次实际回环请求，每 40 次核对进程和临时文件数量，记录日志保留行数，以及测试管理器和 Meow 子进程的句柄数、线程数和私有内存。

兼容组件由桌面管理器运行，TUN 服务只接收转换后的本机节点。兼容组件异常退出后用原端口和原凭据重试，连续失败会停止重试。Windows 默认路由通知触发物理网卡复核。运行 `cargo test --locked compat` 可验证模拟网卡变化和 Windows 通知的注册与注销，无需修改系统路由。

以下测试使用独立临时配置和动态分配的本机端口。前两个测试也可通过环境变量 `MEOW_TEST_PORT` 指定空闲的管理端口。

```powershell
node verify-proxy-view.cjs
node verify-app-routing.cjs
.\verify-subscription.ps1
```

运行 `node verify-protocols.cjs <解压目录> --ui` 验证逐行链接、纯节点订阅、sing-box JSON 的八类出站、SIP008 v1、VMess URI、完整 Base64 SOCKS、MASQUE QUIC 链接和 VLESS Encryption 参数。两个独立 Meow 实例使用回环地址和临时密钥，检查加载与切换、gzip / Base64 刷新、异常更新回滚、重名批量导入和重启。SS、HTTP、SOCKS5 还会实际转发请求并测速。省略 `--ui` 可跳过 Edge 的粘贴、文件导入和跳过提示检查。

额外的内核协议测试可在已配置构建工具的 PowerShell 中运行以下命令。

```powershell
cargo test --locked --release --target x86_64-pc-windows-msvc --manifest-path .\meow-rs-core\meow-proxy-0.32.0\Cargo.toml --lib --features masque,trusttunnel-h3 -- 'masque::loopback_test' 'vless::encryption::loopback_tests' 'vmess::' --test-threads=1
```

订阅测试也可直接运行 `node verify-config.cjs <解压目录>`。它使用本机 HTTP 服务模拟订阅，检查 DNS 和策略组字段、重复或已占用的端口、活动订阅保护、更新失败回滚、下载选项保留和清除订阅地址。Hysteria 2 样例还会验证手动套餐信息与提供商数据分开保存、更换链接后清空。无需提供真实订阅，也不会启用系统代理或 TUN。

安装好 Node.js 的 Playwright 模块和 Microsoft Edge 后，可运行 `node verify-preferences.cjs`。该脚本使用独立的本机管理端口，检查四种语言、偏好持久化、启动检查和更新提示。添加 `--live` 时请显式传入程序目录，例如 `node verify-preferences.cjs clash-meow-windows-x64 --live`，以同时验证 GitHub 发布接口。

## 性能回归

完成内核编译后，可在项目根目录用以下命令复测 3,000 个静态节点的策略组选取开销。测试分别选中首项、中间项和末项，预热后重复读取 10 万次。计时只覆盖组内查找，不含网络连接。

```powershell
cargo test --manifest-path meow-rs-core/meow-proxy-0.32.0/Cargo.toml --target-dir target/meow-core --release --locked --target x86_64-pc-windows-msvc --lib selector_lookup_large -- --ignored --nocapture
```

从 `0.32.0-clash.6` 起，构建脚本额外启用 `trusttunnel-h3`，同时提供 TrustTunnel HTTP/2 和 HTTP/3。使用 `-Test` 会运行两种传输的协议测试和本地 HTTP/2 集成测试。运行 `node verify-protocols.cjs clash-meow-windows-x64 --ui` 可复测链接导入、压缩订阅、异常回滚、节点选择与本地转发。

普通权限 TUN 服务会校验安装包中的内核。重新构建并测试可信内核后，用 `Get-FileHash .\release-windows\meow.exe -Algorithm SHA256` 核对 `src/api/service/windows.rs` 中的 `KERNEL`，同步校验值后重新编译管理器。即使版本号相同，重新链接也可能改变文件摘要。打包脚本在写入发布目录前核对管理器与 Cargo.toml 中的版本号，并让待打包的管理器校验内核和驱动的 SHA-256。这一步不会载入配置、启动内核或操作服务。升级已有服务时请在安装程序中勾选「安装 TUN 服务」，或关闭 TUN 和网络保护后点击「概览 → TUN 模式」旁的齿轮，选择「修复服务」。

在有 Explorer 的 Windows 桌面上使用 PowerShell 7.4 或更高版本运行 `.\verify-webview.ps1 -Directory <解压目录>`。脚本在临时目录使用独立的管理端口、WebView2 数据目录和回环连接，检查最小化、快速重开、多次关窗后进程释放、同一条 CONNECT 连接持续收发及托盘退出。测试不启用系统代理或 TUN。

默认编译 WebView2 桌面界面。旧版 egui 源码保留在 `legacy-desktop` 可选功能中，可通过 `cargo check --locked --features legacy-desktop` 检查。

应用内更新使用同一次下载任务内的断点续传。出现短暂网络中断或服务器临时故障时，ZIP 最多自动重试一次，整个文件下载限时五分钟。服务端返回 206 时须精确匹配已收字节数和原文件总长，返回 200 时会从头接收。重试仍校验原始 SHA-256。对下载请求的 403、429、带 `Retry-After` 的错误、校验失败或磁盘错误不会自动重试。关闭客户端后不保留未完成的文件。

用 `cargo test --locked updates::transfer::tests` 在回环环境验证断线、续传、重试上限、哈希不匹配和临时文件清理。加上 `-- --ignored --test-threads=1` 会请求 GitHub 公开版本的末尾 32 KiB，并用正常接口和模拟限流后的备用接口分别下载及核对更新包。联网测试不会运行下载的程序。

在已安装 Playwright 和 Edge 的 Windows 环境中，运行下面的命令。使用 `--large` 将并发回环连接数从 48 增至 240。

```powershell
node verify-performance.cjs clash-meow-windows-x64 --check --snapshot --large --resources --long --compact --retained
node verify-performance.cjs clash-meow-windows-x64 --check --snapshot --large --resources --long --compact --retained --fresh
node verify-ui-load.cjs clash-meow-windows-x64
node verify-ui-load.cjs clash-meow-windows-x64 --large
node verify-ui-load.cjs clash-meow-windows-x64 --rules
```

性能脚本会启动独立的管理器、Meow 和无窗口 Edge，使用临时目录、动态端口、180 个模拟节点和 3,000 条域名规则。它不会启用系统代理或 TUN。对比旧版时，传入旧版解压目录并去掉旧版不支持的接口检查参数。

前两条命令分别测试连续刷新概览和每次直查内核的开销。`--long` 连续刷新 1,000 次，采集管理器与内核的 CPU 时间。正常界面的刷新周期为 2.5 秒，自动刷新只会复用 50 毫秒内的流量计数。手动刷新、连接列表和网络保护期间的查询始终直查内核。

- 每个页面连续采样 15 轮轮询。输出包含每轮请求数、管理器到 WebView 的平均响应正文大小和轮询耗时中位数。实际使用时的刷新周期仍为 2.5 秒。
- 批量测速使用固定响应，仅测量界面更新开销。真实网络延迟和代理吞吐量不在该测试范围内。
- `--resources` 记录连续 200 轮首页轮询期间管理器及其 Meow 子进程的 CPU 时间（加 `--long` 可提高至 1,000 轮），分开列出并计算总和。线程数、专用内存和工作集只统计管理器。浏览器进程不在采样范围内。
- `--compact` 配合 `--snapshot`，将桌面连接快照逐行与公开接口核对，并限制测试样本的传输大小。`--retained` 检查流量变化时图表和连接按钮是否保留。
- `--snapshot` 验证连接列表稳定时只传输计数、流量变化时仍更新总量，以及连接总数不变时能识别不同连接。运行 `node verify-proxy-view.cjs clash-meow-windows-x64 --snapshot` 可检验鉴权、普通版本请求及重启后连接池隔离。
- `--check` 额外验证节点列表不会整表重建、隐藏页面暂停轮询、日志清空后的同步、设置更新和订阅保留。

大列表脚本用 3,000 个模拟节点检查分页、选中项、搜索、自动选择、离屏测速和旧批次取消。它还会检查导入和保存期间的页面跳转、重复提交和内核停止状态。使用 `--baseline` 记录旧版表现。

另跑一次 `--large`，用 12,000 个模拟节点检查国家搜索、连续七次加载更多、选中项回到原位置和键盘操作。脚本在 Edge 中计时到布局完成，单位为毫秒。旧版加上 `--baseline` 可以跳过卡片复用断言。比较两个版本时应使用相同的浏览器和窗口大小，交替运行多轮并取中位数。

`--rules` 用 50,000 条模拟规则分别记录首次搜索、后续筛选和连续加载七页的布局耗时。它会核对原始序号、跨列匹配、无结果和末页不足 200 条的情况，并确认刷新后不再显示旧规则。测试旧包时可以追加 `--baseline`。

使用 `node verify-compat.cjs clash-meow-windows-x64 --faults` 可检查兼容进程意外退出、自动重试、失败提示和恢复。仅结束测试实例启动的兼容进程。加上 `--endurance=200` 可额外检查连续切换期间的进程数、句柄及内存。

## 订阅与链路切换

在 Windows 运行 `node verify-switch.cjs <解压目录>`，脚本会创建 180 个模拟节点和 3,000 条域名规则，分别测试订阅、链式代理、代理模式和应用分流，核对策略组、规则和 Meow 子进程 PID。普通模式切换还会验证已建立的 HTTP CONNECT 回环隧道能继续收发数据。测试旧包时追加 `--baseline`，允许进程重启。脚本使用独立的回环端口，不会开启 TUN。

追加 `--large` 测试 1,500 个节点和 24,000 条域名规则。配置超过约 1.5 MiB 时，Base64 编码的请求可能超过控制器的 2 MiB 上限。内置 Meow 在默认工作目录中可通过临时文件重载最多 16 MiB 的 YAML。临时文件使用随机名称，Windows 在句柄关闭时删除。新版 TUN 服务只接收经过身份校验的配置正文，重新验证并在服务私有目录中生成文件，不接受客户端提供的路径。旧服务、自定义内核、外部配置目录或无法写入临时文件时，大配置沿用重启流程。

完整替换路由会结束旧策略的 TCP 连接。测试在新路由上重新建连并收发数据，同时验证单纯切换代理模式、配置被拒绝或规则未生效时原连接仍能收发。单独切换模式时，管理器仅在磁盘内容与上次写入的规范配置完全一致时复用序列化结果。用 `--large --external-home` 可以验证自定义目录下的回退流程，脚本会监测重载临时文件的创建和清理。

控制器、端口和启动参数兼容时，管理器通过本地 Meow 的 `PUT /configs` 更新运行配置，保留实际 TUN 开关及启动时选定的地址，校验链路和网卡状态后再保存。仅运行时配置带有启用状态，订阅和磁盘上的基础配置不记录临时网卡状态。配置超过接口大小限制、控制器不在本机或监听参数变化时沿用完整重启流程。内核切换规则时可能关闭现有 TCP 连接，Fake-IP 地址池变化时可能重建网卡。

仅切换代理模式、未启用应用分流及代理链时，通过本机控制器的 `PATCH /configs` 应用模式，确认生效后保存。控制器拒绝、实际状态不符或落盘失败时回滚。应用分流使用与订阅切换相同的运行配置更新流程。

界面使用 `PUT /api/core/tun` 并传入 `{"enable":true,"background":true}`。返回的 `pending` 表示目标状态，`enable` 为已确认的状态。通过 `GET /api/core/tun` 查询完成情况。省略 `background` 时仍等待最终结果。运行 `cargo test --locked live_reload` 可用模拟控制器验证网卡状态、写入顺序及驱动等待期间的页面读取。

## 桌面流量统计

从 Meow `0.32.0-clash.2` 起，管理器会在原有控制器上按需请求简要统计。内核使用已通过鉴权的 `GET /version` 响应，并通过请求头 `x-meow-snapshot` 选择 `summary` 或 `connections`。未指定该请求头时，版本和连接接口保持原有行为。

从 `0.32.0-clash.5` 起，桌面连接列表只序列化连接 ID、主机、目的地址与端口、协议、进程、链路和规则。生成列表时同步计算对应的版本和条数，避免复制完整的连接表。第三方客户端仍可从 `/connections` 读取完整信息。

首页只读取累计上传、下载和活动连接数。连接页以连接 ID 序列判断是否需要重传列表，流量变化仍会返回最新总量。内核不支持简要统计时，管理器回退到 `/connections`。本地控制连接池与单次内核进程绑定，停止和重启时一同丢弃。

## 批量测速

在 Windows 上运行 `node verify-batch.cjs <新版解压目录> <0.1.21 解压目录>`，需要 Playwright 与 Edge。旧版目录可省略。脚本让 48 个本地 HTTP 节点各等待 90 毫秒后拒绝 CONNECT，运行三轮并比较整批完成时间，另测中途取消和请求校验。加上 `--live` 会额外向 Cloudflare 的 HTTPS 测速地址建立两条连接，验证失败节点不影响成功结果。测试不会读取用户订阅。

如果系统 DNS 无法解析测速域名，可显式指定本机 HTTP 代理，例如 `node verify-batch.cjs clash-meow-windows-x64 --live --live-proxy=7893`。只有最后两条公网连接会通过该端口转发，耗时包含上游代理的开销。脚本不会更改系统代理或 DNS 设置。

运行 `node verify-batch.cjs <新版解压目录> <0.1.22 解压目录> --tail` 可复测跨批次等待。共 519 个回环节点，前 511 个请求延迟 2 毫秒，最后 8 个延迟 500 毫秒，检查两批能否重叠且并发不超过 8。

管理器每批最多接收 512 个名称，同时最多发起 8 个批量探测。剩余不足 8 项时可提前提交下一批，最多同时打开三个响应流。手动测试仍在队列中的节点时，该节点会退出队列。响应为逐行 JSON 数组，前两项是序号和延迟，超时为 0，其他失败附加第三项 `"failed"`。重启内核或热替换路由时，管理器中止旧流，对仍在等待的单节点测试返回 HTTP 409。批量测速仍使用原有的 HTTPS 目标与 8 秒超时。

运行 `node verify-batch.cjs <新版解压目录> <0.1.24 解压目录> --long-tail` 测试 1,030 个回环节点。第 512 和 1,024 个请求分别等待 1,200 毫秒，最后 6 个请求各等待 800 毫秒。脚本对比三轮中位数，并检查前两批仍在等待时第三批能否使用空闲名额。

## 节点预连接

设置项 `vision-preconnect` 默认开启，管理器通过子进程的 `MEOW_VISION_PRECONNECT` 传递开关。每个活跃节点最多准备一条连接，进程最多四条。从 `0.32.0-clash.7` 起，预连接覆盖 VLESS（含 Vision）和 Trojan 的单层 TLS 传输。手动选中符合条件的节点或成功建立普通 TCP 连接后，内核会在后台准备一次外层握手。握手限时 3 秒，就绪后最多保留 4 秒，过期即释放。仅在实际请求到达后才写入目标和业务数据。内部测速、UDP、代理链、启用多路复用或自定义套接字策略的连接不使用该预连接。

可运行 `node verify-preconnect.cjs clash-meow-windows-x64 <旧版目录>` 与 0.1.20 对照，省略旧版目录则只对比开关状态。脚本用 OpenSSL 生成临时证书，只在回环地址上运行。TLS 首次握手额外等待 60 毫秒，HTTP 响应等待 20 毫秒。每种协议记录 9 次独立 HTTP CONNECT 请求的响应时间中位数，检查测速独立建连、请求前未发送代理头和备用连接关闭后的回退。该测试衡量握手等待，不能推算公网线路延迟。

从 `0.32.0-clash.8` 起，普通直连 TLS 拨号与未完成的预连接并行。如果预连接先就绪，另一条尚未写入代理请求的连接会继续握手，作为下一次访问的备用连接，沿用原有的并发名额和剩余握手时限。已发送代理头或业务数据的连接不会放回备用池。

运行 `node verify-preconnect.cjs <新版目录> <0.1.23 目录> --burst`，分别对 VLESS 和 Trojan 做三轮连续请求，每轮通过 12 条独立的 HTTP CONNECT 隧道访问回环服务，记录整轮时间和新增 TCP 连接数。脚本还阻塞一次备用握手，验证前台拨号不等待它超时。

从 `0.32.0-clash.9` 起，前台握手失败时可继续等待已经开始的备用握手，最多等待 250 毫秒，并受原拨号截止时间约束。若备用连接成功，当前请求只发送一次。

运行 `node verify-preconnect.cjs <新版目录> <0.1.24 目录> --recovery`，测试前台失败、备用握手卡住、重新连接，以及测速服务器明确要求关闭连接时不再发送第二次 HEAD。换用 `--headers` 时，每轮在回环地址完成 96 次统一延迟测试，并发为 8，每次响应带 12 KiB 的测试字段。脚本核对每次测试发送两次 HEAD，统计整轮耗时。两项测试均可省略旧版目录。

## 链式代理

管理器在 `data/proxy-chain.json` 保存开关和按入口到出口排列的节点名。`GET /api/proxy-chain` 返回选择和候选名称、协议，`PUT /api/proxy-chain` 接收 `{"enabled":true,"hops":["A","B"]}`。候选来自本地配置的静态节点。不会在此文件或接口中复制节点凭据。

启动时只向临时运行配置写入选中节点和 Meow 原生 `relay` 组。启用严格解析并核对控制器返回的成员顺序。应用分流的直连规则优先，之后拒绝 UDP，TCP 交给固定链路，末尾追加拒绝规则。停止内核后自动删除临时文件。

在 Windows 执行 `node verify-chain.cjs <解压目录> --ui` 可用本地 HTTP CONNECT 转发器、UDP 接收端及 Edge 验证链路顺序、故障、回滚、分流、重启和界面。去掉 `--ui` 可仅运行网络与 API 测试。脚本使用临时配置和独立回环端口，不启用系统代理或 TUN。

## Windows 游戏分流与延迟测试

从内核 `0.32.0-clash.4` 起，Windows 的 `system` / `mixed` 模式将普通 UDP 报文直接交给原有 UDP 路由、DNS 和会话处理逻辑。TCP、UDP 分片和带扩展头的 IPv6 仍由 lwIP 处理。从 `0.32.0-clash.5` 起，关闭嗅探的非 DNS TCP 连接只读取已经到达的数据，未收到首段时立即开始连接。内核仍会为失去域名映射的 Fake-IP 执行域名恢复。设置中选择 `gvisor` 时 Meow 使用原来的 lwIP 路径。

在 Windows 上，支持原生数据报轮询的连接由同一任务收发包，写入繁忙时仍然处理回包、空闲超时和控制器关闭。基于字节流封装的 UDP 保留独立接收任务，避免取消读取时丢失半帧。

从 `0.32.0-clash.5` 起，Windows 原生 UDP 会话可使用线程内复用的缓冲区组帧，将回包直接写入 Wintun。遇到拥堵时，该会话后续回包也走原有有界队列，以保持顺序。关闭网卡时先收回写入权限。传输期间只更新空闲截止时间，计时器触发后再检查最新截止时间。

从 `0.32.0-clash.11` 起，Windows UDP 快速回写会记录同一网卡最近一次写入的时间。在 Wintun 0.14.1 从轮询转入等待的短暂区间内，回写任务会先让出执行权，降低回包等到下一包才送达的概率。首包、紧邻的突发包和通常的游戏发包间隔无需等待。该措施不修改驱动、不重发业务包，也不注入唤醒包。无间隔压测可能增加 CPU 开销。详见 [Wintun 上游的通知竞态修复](https://git.zx2c4.com/wintun/commit/?id=ec0a6b98456fe1ba52567bb2add4bbf5f64315a1)。

Windows 每个工作线程复用连接表缓冲区，每次新流仍从系统读取最新进程归属。无网卡兼容使用一个进程规则匹配游戏及加速器名单。配置仅修改非活动名单时，管理器不会重载内核。

- `node verify-app-routing.cjs <解压目录> --bench` 通过本地混合端口验证无网卡兼容，记录本机短 TCP 连接和持续 UDP 往返耗时。
- 管理员运行 `node verify-games.cjs <解压目录> --ui` 验证游戏分流、UDP、切换订阅和界面。使用 `--bench` 替换 `--ui` 可测量本机模拟 SOCKS5 出口下 TUN 的服务器先发消息、UDP 首包、持续收发及突发往返耗时。追加 `--paced` 可在各次连续请求之间等待 8 毫秒，追加 `--long` 可将连续采样扩展至 10,000 次。脚本单独统计超过 250 毫秒的回包和突发丢包。用 `--playback` 替换 `--bench` 可按每秒 125 个包的目标速率独立发出 1,500 个数据报并统计往返时间，不等待上一包的回复。使用 `--playback --long` 可按相同节奏发送 10,200 个包，检查丢失和超时。无间隔压力测试保留 250 毫秒阈值，`steadyLost` 统计超时次数，`late` 统计后续收到的超时包，`unreturned` 表示测试结束时仍未收到的包。
- 用 `--bench --stress --resources` 连续收发 80,000 个包，追加 `--long` 可扩展至 500,000 个包。脚本统计临时内核进程的 CPU 时间和每包平均开销。往返时间分位数排除最初的 200 个预热包，超时计数覆盖全部请求。可用 `--playback --long --resources` 复测固定速率。两项均测量本机 TUN 和回环出口，无法反映公网节点的链路延迟。
- 用 `--playback --parallel` 同时运行 8 条 UDP 流，每 8 毫秒分别发送一个 72 至 1,280 字节的数据报。脚本按流核对序号、完整内容和出口计数，并记录重复、串流和超时。
- TUN 测试独占临时虚拟网卡、`192.0.2.0/29` 和有效期两分钟的测试主机路由 `192.0.2.55/32`，退出时清理。请串行运行。不会启用默认路由、系统代理或 DNS 劫持。结果只反映本机转发成本。

## 加速器优先

`PUT /api/core/accelerator` 接收 `{"mode":"off"}`、`{"mode":"auto"}` 或 `{"mode":"always"}`。从 `GET /api/core/tun` 返回的 `accelerator` 读取当前模式、实际避让状态和错误。选择保存在 `data/accelerator.json`，不覆盖原 TUN 偏好。

自动模式在 Windows 上通过 `NotifyRouteChange2` 监听 IPv4 路由变化，用 `GetIpForwardTable2` 和 `GetIfEntry2` 读取路由及接口状态。过滤自身网卡、物理网关、回环、只在本地使用的网段和未连接的网卡。检测到冲突时只暂停本实例的 TUN 和自己接管的系统代理。避让期间每两秒采样一次，连续三次未检测到冲突后恢复。关闭和始终避让模式不轮询路由。

`cargo test --locked accelerator` 覆盖 Windows 路由通知、网络重连、读取失败、状态持久化和延迟恢复。测试脚本不会变更外部网卡和路由。

## Windows 网卡和安装升级回归测试

在管理员 PowerShell 中运行 `node verify-tun-switch.cjs <解压目录>`。脚本使用真实的独立 Wintun 网卡和 198.19.232.1/30，运行前请确认该地址空闲。自动路由、接口探测和 DNS 劫持均关闭。脚本检查跨 Fake-IP 配置切换、模式切换、分流、加速器避让、重启、偏好恢复、关闭后的连接状态和再次开启耗时。已有其他虚拟网卡接管公网路由时，可追加 `--expect-conflict` 强制验证自动检测。对比旧版时追加 `--baseline`。

追加 `--large` 可在 24,000 条规则下复测订阅和分流切换，核对网卡 GUID、直启内核的进程 PID，并检查磁盘上没有遗留重载配置。`--cycles` 会连续开关 20 次，检查运行状态、保存的偏好及每次开关的耗时。直启内核还会在开关前后采样句柄和线程数量。加上 `--background` 可测试界面所用的后台开启接口，分别记录请求受理、启动期间最慢的状态读取和网卡就绪时间。

构建脚本的 `-Test` 会运行不需要管理员权限的 TUN 测试。Windows 收包使用单个读取任务，复用设备的中断事件。更新 `tun-rs` 后，应复测空闲时关闭网卡、连续开关和多路并发收包。

Windows 上的 UDP 快速回写会在驱动即将结束轮询的短暂时段让出执行权，并在提交数据前复查时间。此举缓解了 [Wintun 上游记录的漏唤醒问题](https://git.zx2c4.com/wintun/commit/?id=ec0a6b98456fe1ba52567bb2add4bbf5f64315a1)，没有改动随包的签名驱动，也不会重发已提交的数据。高频、无间隔收发可能增加 CPU 开销。更换驱动时应同时复测固定速率、多流和无间隔压力场景，再评估是否仍需该处理。

运行 `.\verify-installer.ps1 -Directory <解压目录> -Compiler <ISCC.exe 路径>` 可编译独立测试安装程序。它在临时目录创建两个模拟旧版托盘窗口，验证只退出目标实例、保留配置和订阅、替换程序文件。测试不创建快捷方式或卸载项，不启动安装后的客户端。实际跨权限提升需要手动确认。

`node verify-config.cjs <解压目录>` 同时覆盖大于 2 MiB 的配置导入与编辑、换行 Base64、订阅响应头、后台查询乱序、登录页误响应、配置不变、失败回滚和清除链接后的缓存。运行 `node verify-preferences.cjs <解压目录>` 可验证四种语言下的额度、超额、过期和缺失状态。

## 节点旗帜

旗帜图集、区域代码、识别脚本和 MIT 许可文本从 frontend/ 嵌入管理器，打包和应用内更新沿用原文件列表。普通构建无需重新生成图集。要重新生成，可安装 sharp 0.35.6 和 flag-icons 7.5.0 后执行 `node build-flags.cjs`，或把解包后的 flag-icons 目录作为首个参数。来源见 [flag-icons](https://github.com/lipis/flag-icons)。

在 Windows 运行 `node verify-flags.cjs <解压目录>`，使用本机回环端口、临时配置和 Edge 验证旗帜、地区搜索、保留节点原名和链路顺序。可用 MEOW_TEST_MMDB 指定已有 Country.mmdb 进行附加离线测试，可用 MEOW_TEST_SCREENSHOTS 指定截图目录。

## 网络保护回归

从内核 `0.32.0-clash.10` 起，Windows 版先在 HKLM 下保存每张已连接物理网卡各地址族的原始 DNS 配置，再调用系统接口写入回环地址。管理器和内核共用 `tun/dns_recovery.rs`。TUN 服务通信使用 v2 管道，升级后需同步安装或修复服务。

以管理员身份运行 `cargo test --locked --no-run`，将生成的管理器测试程序和随包的 `wintun.dll` 复制到独立目录。在该目录运行测试程序，参数为 `--ignored dns_recovery_on_disposable_adapter --test-threads=1`。测试在新建的无路由 Wintun 网卡上验证自动 DNS、多个静态地址、IPv6、外部修改及子进程终止后的恢复，不需要切换真实网络保护。

运行 `node verify-config.cjs <解压目录> --tls` 可使用 Git for Windows 附带的 OpenSSL（或 OPENSSL 环境变量指定的路径）生成一次性自签证书，检查证书拒绝、订阅重定向与大小限制、代理请求和界面数据脱敏。证书仅存于临时测试目录，不安装到系统。

运行 `cargo test --locked --target x86_64-pc-windows-msvc api::privacy -- --include-ignored`，需管理员权限及已生成的 `release-windows/meow.exe`。专项测试仅在 Windows 过滤平台事务中添加两组过滤器然后回滚，不提交规则。Meow 使用 `-t` 离线验证隔离配置。运行 `node verify-privacy.cjs <解压目录>` 测试节点筛选、DNS 上游检查、同源和确认校验，以及 Edge 中模拟的启动、故障和解除流程。整机断网和实际 DNS 出站验证需在具备本地恢复手段的隔离 Windows 环境完成。

运行 `node verify-dns.cjs <解压目录>` 验证加密 DNS 默认值、地址白名单、配置隔离和重启持久化。加上 `--live` 时，管理器和独立 Meow 内核逐一使用 8 个 DoH 地址查询 example.com，内核分别检查 A 和 AAAA。只监听本机回环，不切换系统 DNS 或 TUN。界面选项、测试按钮及保护确认信息由 `verify-privacy.cjs` 覆盖。

域名兼容性测试使用 `cargo test --locked --target x86_64-pc-windows-msvc api::privacy -- --include-ignored --test-threads=1 --nocapture`。其中 `live_public_doh` 通过默认的阿里云 DoH 实际查询 `example.com` 的 A 与 AAAA 记录。可设置 `MEOW_CHECK_PROFILE` 指向本地配置以逐个离线校验候选节点。该选项使用占位 IP 和临时配置执行 `meow -t`，只打印候选和通过数量，不连接节点。未设置时跳过本地配置检查。

## 加密节点优选与双跳试测

`cargo test --locked --target x86_64-pc-windows-msvc api::preview -- --include-ignored` 使用随包 Meow、两个仅绑定回环的加密监听器和本地 HTTP 204 响应检查双跳、单跳及入口故障。正式试测地址固定为 HTTPS。`node verify-privacy.cjs <解压目录>` 使用模拟耗时检查优选、取消、失败保留原选择、双跳试测与编辑后结果失效。两项测试均不改系统代理或启用整机过滤。

## Windows 服务验证

运行 `cargo test --locked --target x86_64-pc-windows-msvc api::service` 检查 IPC 身份验证、重复连接、请求大小限制、控制器凭据隔离及配置校验。通过设置安装服务后，从普通权限终端运行 `node verify-tun-switch.cjs <解压目录> --service`。测试断言管理器没有管理员权限，使用独立测试网卡，不设置默认路由和 DNS 劫持。测试完成后可在设置中卸载服务。更换内核或驱动时，需同步核对并更新 `src/api/service/windows.rs` 中的文件摘要和 Wintun 校验值。
