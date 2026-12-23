# Rebuild the pinned full-featured Meow kernel and stage it for package-windows.ps1.
[CmdletBinding()]
param(
    [string]$TargetDirectory = (Join-Path $PSScriptRoot 'target\meow-core'),
    [switch]$Offline,
    [switch]$Test,
    [switch]$NoInstall
)
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'
$manifest = Join-Path $PSScriptRoot 'meow-rs-core\meow-app-0.32.0\Cargo.toml'
$proxy = Join-Path $PSScriptRoot 'meow-rs-core\meow-proxy-0.32.0\Cargo.toml'
$release = Join-Path $PSScriptRoot 'release-windows'
$driver = Join-Path $PSScriptRoot 'meow-rs-core\official-release\meow-v0.32.0-x86_64-pc-windows-msvc\wintun.dll'
$dllHash = 'E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE'
if (!(Test-Path -LiteralPath $driver -PathType Leaf)) {
    if ($Offline) { throw "Offline build needs Wintun 0.14.1 amd64 at $driver" }
    $archive = Join-Path ([IO.Path]::GetTempPath()) ("wintun-" + [guid]::NewGuid().ToString('N') + '.zip')
    try {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://www.wintun.net/builds/wintun-0.14.1.zip' -OutFile $archive -TimeoutSec 90
        if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne '07C256185D6EE3652E09FA55C0B673E2624B565E02C4B9091C79CA7D2F24EF51') {
            throw 'Wintun archive checksum mismatch'
        }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip = [IO.Compression.ZipFile]::OpenRead($archive)
        try {
            $entry = $zip.GetEntry('wintun/bin/amd64/wintun.dll')
            if (!$entry) { throw 'Wintun amd64 DLL missing from archive' }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $driver, $false)
        } finally { $zip.Dispose() }
    } finally {
        if (Test-Path -LiteralPath $archive -PathType Leaf) { Remove-Item -LiteralPath $archive -Force }
    }
}
if ((Get-FileHash -LiteralPath $driver -Algorithm SHA256).Hash -ne $dllHash) {
    throw 'Wintun DLL checksum mismatch. Expected the official 0.14.1 amd64 binary.'
}
$saved = @{}
foreach ($key in 'PATH','LIBCLANG_PATH','CARGO_TARGET_DIR','MEOW_VERSION_SUFFIX','MEOW_WINTUN_DLL','CMAKE_BUILD_PARALLEL_LEVEL','CARGO_BUILD_JOBS') {
    $saved[$key] = [Environment]::GetEnvironmentVariable($key)
}
try {
    $env:MEOW_WINTUN_DLL = (Resolve-Path -LiteralPath $driver).Path
    $env:MEOW_VERSION_SUFFIX = '-clash.10'
    $env:CARGO_TARGET_DIR = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDirectory)
    if (!$env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = '6' }
    if (!$env:CMAKE_BUILD_PARALLEL_LEVEL) { $env:CMAKE_BUILD_PARALLEL_LEVEL = $env:CARGO_BUILD_JOBS }
    if (!$env:LIBCLANG_PATH) { $env:LIBCLANG_PATH = Join-Path $env:ProgramFiles 'LLVM\bin' }
    $env:PATH = "$env:ProgramFiles\NASM;$env:ProgramFiles\Git\usr\bin;$env:LIBCLANG_PATH;$env:PATH"
    $flags = @('--release','--locked','--target',$target)
    if ($Offline) { $flags += '--offline' }
    if ($Test) {
        $listener = Join-Path $PSScriptRoot 'meow-rs-core\meow-listener-0.32.0\Cargo.toml'
        & cargo test --manifest-path $listener --features listener-tun --lib @flags -- 'tun::dns::' --test-threads=1
        if ($LASTEXITCODE) { throw "Meow DNS recovery tests failed ($LASTEXITCODE)" }
        $common = Join-Path $PSScriptRoot 'meow-rs-core\meow-common-0.32.0\Cargo.toml'
        & cargo test --manifest-path $common --lib @flags -- 'process_lookup::' --test-threads=1
        if ($LASTEXITCODE) { throw "Meow process lookup tests failed ($LASTEXITCODE)" }
        & cargo test --manifest-path $proxy --lib @flags -- 'vless_adapter::' 'preconnect::' 'trojan::' 'health::tests::' 'group::selector::' 'group::urltest::' 'group::fallback::' --test-threads=1
        if ($LASTEXITCODE) { throw "Meow adapter tests failed ($LASTEXITCODE)" }
        & cargo test --manifest-path $proxy --features trusttunnel-h3 --lib @flags -- 'trusttunnel::' --test-threads=2
        if ($LASTEXITCODE) { throw "TrustTunnel adapter tests failed ($LASTEXITCODE)" }
        & cargo test --manifest-path $proxy --features trusttunnel-h3 --test trusttunnel_integration @flags -- --test-threads=1
        if ($LASTEXITCODE) { throw "TrustTunnel loopback tests failed ($LASTEXITCODE)" }
    }
    & cargo build --manifest-path $manifest --bin meow --features trusttunnel-h3 @flags
    if ($LASTEXITCODE) { throw "Meow kernel build failed ($LASTEXITCODE)" }
    $binary = Join-Path $env:CARGO_TARGET_DIR "$target\release\meow.exe"
    & $binary --version
    if ($LASTEXITCODE) { throw 'Meow did not start' }
    if (!$NoInstall) {
        New-Item -ItemType Directory -Force -Path $release | Out-Null
        Copy-Item -LiteralPath $binary -Destination (Join-Path $release 'meow.exe') -Force
    }
} finally {
    foreach ($key in $saved.Keys) { [Environment]::SetEnvironmentVariable($key, $saved[$key]) }
}
