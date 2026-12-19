@echo off
setlocal
cd /d "%~dp0"
cargo build --release --locked --target x86_64-pc-windows-msvc
if errorlevel 1 exit /b 1
powershell -NoProfile -File "%~dp0package-windows.ps1"
exit /b %errorlevel%
