# Windows 打包

先按 [构建说明](BUILD.md) 生成内核。运行 `.\package.bat` 编译管理器并调用 `package-windows.ps1`。如果管理器和内核均已编译，可直接运行 `.\package-windows.ps1`。

## 输出文件

管理器内嵌未修改的 Mihomo v1.19.35 发行压缩包，兼容组件以独立进程运行。`LICENSE.meow.txt` 同时包含 Meow 许可、Mihomo 版本、上游地址和 GPLv3 全文。分发时请保留这些说明，并为接收者提供[对应版本源码](https://github.com/MetaCubeX/mihomo/archive/refs/tags/v1.19.35.tar.gz)及构建说明。

- `clash-meow-windows-x64/` 可直接运行。升级时，脚本保留此目录已有的配置和用户数据。
- `clash-meow-windows-x64.zip` 从清单单独生成，仅包含管理器、内核、Wintun、相应许可、前端、使用说明和 `defaults/config.yaml`。

发布前可执行以下命令核对版本、校验值和压缩包内容。

```powershell
.\release-windows\meow.exe --version
Get-FileHash .\clash-meow-windows-x64.zip -Algorithm SHA256
tar -tf .\clash-meow-windows-x64.zip
```

不要直接上传本机运行目录、`data/`、运行日志或正在使用的 `config.yaml`。

## 生成安装程序

运行 `.\package.bat` 后，使用带简体中文、繁體中文和日语语言文件的 Inno Setup 7 编译安装脚本。将编译器目录加入当前终端的 PATH 后执行以下命令。

```powershell
ISCC.exe .\setup.iss
```

输出文件为 `Clash-Meow-0.1.32-windows-x64-Setup.exe`。安装程序只复制清单里的运行文件，从 `defaults/` 读取空白配置和使用说明。默认安装位置为 `%LOCALAPPDATA%\Programs\Clash Meow`。同目录升级和卸载都会保留已有的 `config.yaml` 与 `data/`。


## 应用内更新

发布时将版本号同步到 Cargo.toml、clash-meow.rc 和 setup.iss。正式 GitHub Release 的标签使用 v 加版本号，例如 `v0.1.32`。上传同版本的 `Clash-Meow-0.1.32-windows-x64.zip` 和安装程序。两个客户端都从正式版读取绿色包，文件名和大小写须与版本匹配。保持压缩包根目录的文件结构，避免多套一层文件夹。

每次发布请同时上传 SHA256SUMS.txt，按每行「64 位十六进制 SHA-256、两个空格、完整文件名」列出绿色版和安装版。GitHub API 限流时，客户端从同一仓库最新正式发布的校验文件读取绿色版摘要，下载时核对文件长度和 SHA-256。只替换程序、驱动、许可和前端文件。更新包缺失或缺少摘要时，界面提供发布页入口。

运行 `cargo test --locked verify_live_github_package -- --ignored --nocapture` 可实际下载、验证和解压最新正式版，不执行下载的程序。运行 `node verify-preferences.cjs clash-meow-windows-x64 --live` 可核对发布接口，并用模拟响应检查下载进度、重试和重启确认。
