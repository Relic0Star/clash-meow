# Windows 打包

先按 [构建说明](BUILD.md) 生成内核。运行 `.\package.bat` 编译管理器并调用 `package-windows.ps1`。如果管理器和内核均已编译，可直接运行 `.\package-windows.ps1`。

## 输出文件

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

输出文件为 `Clash-Meow-0.1.1-windows-x64-Setup.exe`。安装程序只复制清单里的运行文件，从 `defaults/` 读取空白配置和使用说明。默认安装位置为 `%LOCALAPPDATA%\Programs\Clash Meow`。同目录升级和卸载都会保留已有的 `config.yaml` 与 `data/`。
