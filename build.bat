@echo off
setlocal
rem Let Windows PowerShell load its own modules when called from pwsh.
set "PSModulePath="
cd /d "%~dp0"
powershell.exe -NoProfile -NonInteractive -File "%~dp0prepare-compat.ps1"
if errorlevel 1 exit /b 1
cargo build --release --locked --target x86_64-pc-windows-msvc
exit /b %errorlevel%
