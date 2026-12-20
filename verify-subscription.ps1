# The shared integration fixture uses dynamic loopback ports and a temporary profile.
# It never imports into the desktop instance on port 9090.
[CmdletBinding()]
param([string]$Directory = (Join-Path $PSScriptRoot 'clash-meow-windows-x64'))
$ErrorActionPreference = 'Stop'
foreach ($name in 'clash-meow.exe','meow.exe') {
    if (!(Test-Path -LiteralPath (Join-Path $Directory $name) -PathType Leaf)) {
        throw "Missing $name. Pass a packaged directory with -Directory."
    }
}
& node (Join-Path $PSScriptRoot 'verify-config.cjs') $Directory
if ($LASTEXITCODE) { throw "Subscription and configuration tests failed ($LASTEXITCODE)" }
