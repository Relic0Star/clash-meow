$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$dist = Join-Path $PSScriptRoot 'clash-meow-windows-x64'
$release = Join-Path $PSScriptRoot 'release-windows'
$binary = 'target\x86_64-pc-windows-msvc\release\clash-meow.exe'
$driver = 'meow-rs-core\official-release\meow-v0.32.0-x86_64-pc-windows-msvc'
# A newly linked kernel can have a different digest even at the same version.
# Check the service pins before touching an existing release or portable tree.
$version = ((Get-Content -LiteralPath .\Cargo.toml | Select-String '^version = "([0-9]+\.[0-9]+\.[0-9]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value)
if (!$version -or (Get-Item -LiteralPath $binary).VersionInfo.ProductVersion -ne $version) {
  throw 'The manager version does not match Cargo.toml. Rebuild the release before packaging.'
}
$kernelHash = (Get-FileHash -LiteralPath "$release\meow.exe" -Algorithm SHA256).Hash
$driverHash = (Get-FileHash -LiteralPath "$driver\wintun.dll" -Algorithm SHA256).Hash
$check = Start-Process -FilePath (Resolve-Path -LiteralPath $binary).Path -WindowStyle Hidden -Wait -PassThru -ArgumentList @('--check-tun-bundle', "${kernelHash}:$driverHash")
if ($check.ExitCode -ne 0) {
  throw 'TUN service pin mismatch. Verify meow.exe and wintun.dll against src/api/service/windows.rs and rebuild the manager.'
}
$notices = Join-Path $PSScriptRoot 'target\compat\LICENSE.meow.txt'
$notice = @'
Mihomo v1.19.35, Copyright MetaCubeX and contributors
Unmodified standalone executable from the official Windows amd64 v1 archive.
License: GNU GPL version 3, reproduced below.
Release: https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.35
Corresponding source: https://github.com/MetaCubeX/mihomo/archive/refs/tags/v1.19.35.tar.gz
Build instructions: https://github.com/MetaCubeX/mihomo/tree/v1.19.35
'@
$meow = [IO.File]::ReadAllText((Resolve-Path "$driver\LICENSE").Path)
$gpl = [IO.File]::ReadAllText((Resolve-Path 'third-party\LICENSE.mihomo.txt').Path)
[IO.File]::WriteAllText($notices, ($meow,$notice,$gpl -join "`r`n`r`n"), [Text.UTF8Encoding]::new($false))
$files = [ordered]@{
  'clash-meow.exe' = $binary
  'meow.exe' = "$release\meow.exe"
  'wintun.dll' = "$driver\wintun.dll"
  'LICENSE.wintun.txt' = "$driver\LICENSE.wintun.txt"
  'LICENSE.meow.txt' = $notices
  'config.yaml' = 'defaults\config.yaml'
  'README.md' = 'defaults\README.md'
}
foreach ($name in 'index.html','meow.css','meow.js','i18n.js','tauri-bridge.js') {
  $files["frontend/$name"] = "frontend\$name"
}
foreach ($file in $files.Values) {
  if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file" }
}
foreach ($folder in $dist,$release) {
  New-Item -Path "$folder\frontend" -ItemType Directory -Force | Out-Null
  foreach ($entry in $files.GetEnumerator()) {
    $dest = Join-Path $folder $entry.Key
    if ($folder -eq $release -and $entry.Key -notlike 'frontend/*' -and $entry.Key -ne 'clash-meow.exe') { continue }
    if ($entry.Key -in 'config.yaml','README.md' -and (Test-Path -LiteralPath $dest)) { continue }
    if ((Test-Path -LiteralPath $dest -PathType Leaf) -and
        (Get-FileHash -LiteralPath $entry.Value).Hash -eq (Get-FileHash -LiteralPath $dest).Hash) { continue }
    Copy-Item -LiteralPath $entry.Value -Destination $dest -Force
  }
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$temp = Join-Path $PSScriptRoot ("target\meow-" + [guid]::NewGuid().ToString('N') + '.zip')
$zip = [IO.Compression.ZipFile]::Open($temp, 'Create')
try {
  foreach ($entry in $files.GetEnumerator()) {
    $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,(Resolve-Path -LiteralPath $entry.Value).Path,$entry.Key)
  }
} finally { $zip.Dispose() }
Copy-Item -LiteralPath $temp -Destination "$dist.zip" -Force
Remove-Item -LiteralPath $temp
$artifact = Join-Path $PSScriptRoot "Clash-Meow-$version-windows-x64.zip"
Copy-Item -LiteralPath "$dist.zip" -Destination $artifact -Force
Write-Output "Packaged $artifact"

