param([switch]$Offline)
$ErrorActionPreference = 'Stop'
$folder = Join-Path $PSScriptRoot 'target\compat'
$name = 'mihomo-windows-amd64-v1-v1.19.35.zip'
$archive = Join-Path $folder $name
$expected = '41C6BB95874D4975A4438E7AFBEBBB148CFC3167BF81D421A7243CEB9A338962'
if (Test-Path -LiteralPath $archive) {
    if ((Get-FileHash -LiteralPath $archive).Hash -eq $expected) { return }
    throw "Unexpected compatibility archive checksum: $archive"
}
if ($Offline) { throw "Offline build needs $archive. Run .\prepare-compat.ps1 once online." }
New-Item -ItemType Directory -Force -Path $folder | Out-Null
$tmp = Join-Path $folder ([guid]::NewGuid().ToString('N') + '.tmp')
try {
    Invoke-WebRequest -UseBasicParsing -Uri "https://github.com/MetaCubeX/mihomo/releases/download/v1.19.35/$name" -OutFile $tmp
    if ((Get-FileHash -LiteralPath $tmp).Hash -ne $expected) { throw 'Unexpected compatibility archive checksum' }
    Move-Item -LiteralPath $tmp -Destination $archive
} finally {
    if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp }
}
