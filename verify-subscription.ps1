$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$temp = Join-Path $env:TEMP ('cm-sub-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $temp | Out-Null
Copy-Item (Join-Path $root 'target\x86_64-pc-windows-msvc\release\clash-meow.exe') (Join-Path $temp 'clash-meow.exe')
$fixtureScript = Join-Path $temp 'fixture.ps1'
$fixtureSource = @'
$listener = [Net.HttpListener]::new()
$listener.Prefixes.Add('http://127.0.0.1:19191/')
$listener.Start()
while ($listener.IsListening) {
  try {
    $context = $listener.GetContext()
    $body = "mixed-port: 17890`nmode: rule`nproxies: []`nproxy-groups: []`nrules:`n  - MATCH,DIRECT`n"
    $bytes = [Text.Encoding]::UTF8.GetBytes($body)
    $context.Response.StatusCode = 200
    $context.Response.ContentLength64 = $bytes.Length
    $context.Response.OutputStream.Write($bytes, 0, $bytes.Length)
    $context.Response.Close()
  } catch { break }
}
'@
Set-Content -LiteralPath $fixtureScript -Value $fixtureSource -Encoding UTF8
$ps = (Get-Process -Id $PID).Path
$fixture = Start-Process -FilePath $ps -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File',('"' + $fixtureScript + '"')) -PassThru -WindowStyle Hidden
$config = @'
mixed-port: 17890
mode: rule
proxies: []
proxy-groups: []
rules:
  - MATCH,DIRECT
external-controller: 127.0.0.1:19192
'@
Set-Content -LiteralPath (Join-Path $temp 'config.yaml') -Value $config -Encoding ASCII
$app = Start-Process -FilePath (Join-Path $temp 'clash-meow.exe') -ArgumentList @('--headless','--config',('"' + (Join-Path $temp 'config.yaml') + '"')) -WorkingDirectory $temp -PassThru -WindowStyle Hidden
try {
  $ready = $false
  for ($i=0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 250
    try { $null = Invoke-RestMethod 'http://127.0.0.1:9090/health' -TimeoutSec 1; $ready = $true; break } catch { }
  }
  if (-not $ready) { throw 'Manager API failed to start' }
  $payload = @{ url='http://127.0.0.1:19191/sub'; name='Local fixture'; option=@{ with_proxy=$false; self_proxy=$false; user_agent='fixture-agent'; timeout_seconds=5 } } | ConvertTo-Json -Depth 5
  $import = Invoke-RestMethod 'http://127.0.0.1:9090/api/profiles' -Method Post -ContentType 'application/json' -Body $payload -TimeoutSec 10
  $profile = (Invoke-RestMethod 'http://127.0.0.1:9090/api/profiles').items | Where-Object uid -eq $import.id.id | Select-Object -First 1
  if ($profile.type -ne 'remote' -or $profile.url -ne 'http://127.0.0.1:19191/sub' -or $profile.option.user_agent -ne 'fixture-agent') { throw ('Profile URL/options were not persisted: ' + ($profile | ConvertTo-Json -Depth 8 -Compress)) }
  $update = Invoke-RestMethod ("http://127.0.0.1:9090/api/profiles/{0}/update" -f $import.id.id) -Method Post -ContentType 'application/json' -Body '{"option":{}}' -TimeoutSec 10
  $content = (Invoke-WebRequest -UseBasicParsing ("http://127.0.0.1:9090/api/profiles/{0}/content" -f $import.id.id) -TimeoutSec 5).Content
  if (-not $content.Contains('MATCH,DIRECT')) { throw 'Updated subscription YAML is missing' }
  $null = Invoke-WebRequest -UseBasicParsing ("http://127.0.0.1:9090/api/profiles/{0}" -f $import.id.id) -Method Patch -ContentType 'application/json' -Body '{"url":""}' -TimeoutSec 5
  $afterPatch = Invoke-RestMethod 'http://127.0.0.1:9090/api/profiles'
  $cleared = $afterPatch.items | Where-Object uid -eq $import.id.id
  [pscustomobject]@{ Imported=$import.status; ProfileType=$profile.type; UrlAndOptionsPersisted=($profile.url -eq 'http://127.0.0.1:19191/sub' -and $profile.option.user_agent -eq 'fixture-agent'); Update=$update.status; UpdatedYaml=$content.Contains('MATCH,DIRECT'); ClearedProfile=($cleared | ConvertTo-Json -Depth 6 -Compress); ClearUrl=($cleared.type -eq 'local' -and -not $cleared.url) } | ConvertTo-Json -Compress
} finally {
  if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue }
  if ($fixture -and -not $fixture.HasExited) { Stop-Process -Id $fixture.Id -Force -ErrorAction SilentlyContinue }
  Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'meow.exe' -and $_.CommandLine -like "*$temp*" } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
  Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue
}
