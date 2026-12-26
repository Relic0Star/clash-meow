#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")"
sh ./build.sh
env -u PSModulePath powershell.exe -NoProfile -NonInteractive -File ./package-windows.ps1
