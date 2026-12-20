$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$dist = Join-Path $PSScriptRoot 'clash-meow-windows-x64'
$release = Join-Path $PSScriptRoot 'release-windows'
$binary = 'target\x86_64-pc-windows-msvc\release\clash-meow.exe'
$driver = 'meow-rs-core\official-release\meow-v0.32.0-x86_64-pc-windows-msvc'
$files = [ordered]@{
  'clash-meow.exe' = $binary
  'meow.exe' = "$release\meow.exe"
  'wintun.dll' = "$driver\wintun.dll"
  'LICENSE.wintun.txt' = "$driver\LICENSE.wintun.txt"
  'LICENSE.meow.txt' = "$driver\LICENSE"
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
$version = ((Get-Content -LiteralPath .\Cargo.toml | Select-String '^version = "([0-9]+\.[0-9]+\.[0-9]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value)
if (!$version) { throw 'Missing release version' }
$artifact = Join-Path $PSScriptRoot "Clash-Meow-$version-windows-x64.zip"
Copy-Item -LiteralPath "$dist.zip" -Destination $artifact -Force
Write-Output "Packaged $artifact"

