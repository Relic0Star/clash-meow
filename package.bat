@echo off
setlocal
set "PSModulePath="
cd /d "%~dp0"
call "%~dp0build.bat"
if errorlevel 1 exit /b 1
powershell -NoProfile -File "%~dp0package-windows.ps1"
exit /b %errorlevel%
