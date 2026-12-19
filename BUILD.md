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

以下测试使用独立临时配置。桌面客户端占用 9090 时，可将前两个测试的环境变量 `MEOW_TEST_PORT` 设为其他空闲本机端口。订阅测试需要 9090 空闲。

```powershell
node verify-proxy-view.cjs
node verify-app-routing.cjs
.\verify-subscription.ps1
```

安装好 Node.js 的 Playwright 模块和 Microsoft Edge 后，可运行 `node verify-preferences.cjs`。该脚本使用独立的本机管理端口，检查四种语言、偏好持久化、启动检查和更新提示。添加 `--live` 时请显式传入程序目录，例如 `node verify-preferences.cjs clash-meow-windows-x64 --live`，以同时验证 GitHub 发布接口。

## Vision 预连接

设置项 `vision-preconnect` 默认开启，管理器通过子进程的 `MEOW_VISION_PRECONNECT` 传递开关。每个活跃节点最多准备一条连接，进程最多四条。空闲连接在 1.8 秒后释放。内部测速、UDP 和代理链不使用该预连接。
