#!/usr/bin/env sh
set -eu
cd "$(dirname "$0")"
env -u PSModulePath powershell.exe -NoProfile -NonInteractive -File ./prepare-compat.ps1
cargo build --release --locked --target x86_64-pc-windows-msvc
