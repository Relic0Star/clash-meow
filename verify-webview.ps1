#requires -Version 7.4
# Real packaged desktop, disposable profile and loopback CONNECT server.
# Never send a window command without checking its owner against our own PID.
param([Parameter(Mandatory)][string]$Directory,[switch]$TrayStart)
$ErrorActionPreference='Stop'
$source=(Resolve-Path -LiteralPath $Directory).Path
$work=Join-Path ([IO.Path]::GetTempPath()) ('clash-meow-webview-'+[guid]::NewGuid().ToString('N'))
$null=New-Item -Path $work -ItemType Directory
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MeowWindowCheck {
 [DllImport("user32.dll", CharSet=CharSet.Unicode)]
 static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
 [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out int id);
 [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h,uint msg,IntPtr w,IntPtr l);
 [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
 [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
 public static IntPtr Find(int id, string title) {
   IntPtr h=IntPtr.Zero;
   while((h=FindWindowEx(IntPtr.Zero,h,null,title))!=IntPtr.Zero) {
     int owner;GetWindowThreadProcessId(h,out owner);if(owner==id)return h;
   }
   return IntPtr.Zero;
 }
 public static void Send(int id,IntPtr h,uint msg,int w) {
   int owner;GetWindowThreadProcessId(h,out owner);
   if(owner!=id||!PostMessage(h,msg,(IntPtr)w,IntPtr.Zero))throw new Exception("Window ownership changed");
 }
 public static int Views(IntPtr window) {
   int count=0;IntPtr h=IntPtr.Zero;
   while((h=FindWindowEx(window,h,"WRY_WEBVIEW",null))!=IntPtr.Zero)count++;
   return count;
 }
}
'@
function Wait-MeowCondition([scriptblock]$Test,[string]$Label,[int]$Seconds=15){
 $timer=[Diagnostics.Stopwatch]::StartNew()
 while(!( & $Test )){
  if($app.HasExited){throw "Test app exited before $Label"}
  if($timer.Elapsed.TotalSeconds -gt $Seconds){throw "Timeout waiting for $Label"}
  Start-Sleep -Milliseconds 80
 }
}
function Get-MeowBrowserProcesses {
 # The random test profile is unique to this instance, including subprocesses.
 Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object {$_.CommandLine -and $_.CommandLine.Contains($work)}
}
function Test-MeowConnection([byte]$Value){
 $client.GetStream().WriteByte($Value)
 if($peer.GetStream().ReadByte() -ne $Value){throw 'CONNECT uplink interrupted'}
 $peer.GetStream().WriteByte($Value)
 if($client.GetStream().ReadByte() -ne $Value){throw 'CONNECT downlink interrupted'}
 if($core.HasExited){throw 'Meow PID changed'}
}
$ports=@()
try{
 foreach($name in 'clash-meow.exe','meow.exe','wintun.dll'){Copy-Item -LiteralPath "$source\$name" -Destination $work}
 $null=New-Item -Path "$work\frontend" -ItemType Directory
 foreach($name in 'index.html','meow.js','meow.css','i18n.js','tauri-bridge.js'){Copy-Item -LiteralPath "$source\frontend\$name" -Destination "$work\frontend"}
 # Require the saved theme on first paint and each subsequent tray restore.
 $null=New-Item -Path "$work\data" -ItemType Directory
 [IO.File]::WriteAllText("$work\data\night-mode.json",'true')
 $script=@'
;(()=>{
 const real=window.fetch;
 window.fetch=(url,...args)=>String(url).includes('/api/updates/check')?Promise.resolve(Response.json({available:false})):real(url,...args);
 const check=setInterval(()=>{
  if(window.__MEOW_DESKTOP__ && document.getElementById('stats') && document.getElementById('dot')?.classList.contains('online')){
   clearInterval(check);
   if(getComputedStyle(document.documentElement).colorScheme==='dark' &&
      document.getElementById('nightShortcut')?.getAttribute('aria-pressed')==='true')
    window.__MEOW__.send('/api/language','PUT','zh-CN');
  }
 },100);
})();
'@
 Add-Content -LiteralPath "$work\frontend\meow.js" -Value $script -Encoding utf8
 foreach($i in 0..3){
  $listener=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
  $listener.Start();$ports+=$listener
 }
 $manager,$controller,$mixed,$target=$ports.LocalEndpoint.Port
 $server=$ports[3]
 @{'mixed-port'=$mixed;'external-controller'="127.0.0.1:$controller";mode='rule';tun=@{enable=$false;'auto-route'=$false};proxies=@();rules=@('MATCH,DIRECT')}|ConvertTo-Json -Depth 6|Set-Content -LiteralPath "$work\config.yaml" -Encoding utf8
 $ports[0..2]|ForEach-Object {$_.Stop()}
 $envs=@{LOCALAPPDATA=$work;CLASH_MEOW_RESTORE_PROXY=$null;CLASH_MEOW_OLD_IMAGE=$null;WEBVIEW2_USER_DATA_FOLDER=$null}
 $launch="--api-port $manager"
 if($TrayStart){$launch+=' --tray'}
 $app=Start-Process -WindowStyle Hidden -FilePath "$work\clash-meow.exe" -WorkingDirectory $work -ArgumentList $launch -Environment $envs -PassThru
 $paint="$work\data\language.json"
 if($TrayStart){
  Wait-MeowCondition { [MeowWindowCheck]::Find($app.Id,'ClashMeowTrayWindow') -and [MeowWindowCheck]::Find($app.Id,'Clash Meow') } 'tray launch'
  Wait-MeowCondition { try { (Invoke-RestMethod "http://127.0.0.1:$manager/api/ui/runtime" -NoProxy -TimeoutSec 2).healthy } catch { $false } } 'background core'
  $main=[MeowWindowCheck]::Find($app.Id,'Clash Meow')
  if([MeowWindowCheck]::IsWindowVisible($main) -or [MeowWindowCheck]::Views($main) -or @(Get-MeowBrowserProcesses).Count -or (Test-Path $paint)){throw 'Tray launch loaded the UI'}
  $second=Start-Process -WindowStyle Hidden -FilePath "$work\clash-meow.exe" -WorkingDirectory $work -ArgumentList "--api-port $manager" -Environment $envs -PassThru
  if(!$second.WaitForExit(8000) -or $second.ExitCode -ne 0){throw 'Second launch failed'}
  Wait-MeowCondition { [MeowWindowCheck]::IsWindowVisible($main) } 'second launch restores original'
  'PASS tray-only startup, zero WebViews, active core and shortcut restore'
 }
 Wait-MeowCondition {Test-Path -LiteralPath $paint} 'first WebView render' 25
 $main=[MeowWindowCheck]::Find($app.Id,'Clash Meow')
 $tray=[MeowWindowCheck]::Find($app.Id,'ClashMeowTrayWindow')
 if(!$main -or !$tray){throw 'Missing test windows'}
 $cores=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($app.Id) AND Name='meow.exe'"|Where-Object ExecutablePath -eq "$work\meow.exe")
 if($cores.Count -ne 1){throw 'Expected one private core'}
 $core=Get-Process -Id $cores[0].ProcessId
 $client=[Net.Sockets.TcpClient]::new('127.0.0.1',$mixed)
 $client.ReceiveTimeout=3000
 $request=[Text.Encoding]::ASCII.GetBytes("CONNECT 127.0.0.1:$target HTTP/1.1"+[Environment]::NewLine+"Host: 127.0.0.1:$target"+[Environment]::NewLine+[Environment]::NewLine)
 $client.GetStream().Write($request)
 $response=[IO.StreamReader]::new($client.GetStream())
 if($response.ReadLine() -notmatch '^HTTP/\S+ 200'){throw 'CONNECT failed'}
 while($response.ReadLine()){}
 if(!$server.Pending()){Wait-MeowCondition {$server.Pending()} 'local echo connection'}
 $peer=$server.AcceptTcpClient();$peer.ReceiveTimeout=3000
 Test-MeowConnection 1
 [MeowWindowCheck]::Send($app.Id,$main,0x112,0xF020)
 Wait-MeowCondition {[MeowWindowCheck]::IsIconic($main)} 'ordinary minimize'
 if([MeowWindowCheck]::Views($main) -ne 1){throw 'Minimize unloaded the page'}
 [MeowWindowCheck]::Send($app.Id,$main,0x112,0xF120)
 Wait-MeowCondition {![MeowWindowCheck]::IsIconic($main)} 'restore'
 # Rapid reopen before the old browser process has finished exiting.
 Remove-Item -LiteralPath $paint
 [MeowWindowCheck]::Send($app.Id,$main,0x10,0)
 [MeowWindowCheck]::Send($app.Id,$tray,0x111,1001)
 Wait-MeowCondition {(Test-Path -LiteralPath $paint) -and [MeowWindowCheck]::IsWindowVisible($main)} 'immediate reopen'
 Test-MeowConnection 2
 'PASS immediate close and reopen with saved night mode'
 foreach($i in 1..3){
  $before=@(Get-MeowBrowserProcesses)
  if($before.Count -lt 1 -or [MeowWindowCheck]::Views($main) -ne 1){throw 'Expected one visible WebView and its private processes'}
  $browserIds=@($before.ProcessId)
  $memory=($before|Measure-Object -Property WorkingSetSize -Sum).Sum/1MB
  Remove-Item -LiteralPath $paint
  $elapsed=[Diagnostics.Stopwatch]::StartNew()
  [MeowWindowCheck]::Send($app.Id,$main,0x10,0)
  Wait-MeowCondition {([MeowWindowCheck]::Views($main) -eq 0) -and ![MeowWindowCheck]::IsWindowVisible($main)} 'closed WebView host'
  Test-MeowConnection (10+$i)
  Wait-MeowCondition {@(Get-MeowBrowserProcesses).Count -eq 0} 'WebView2 process cleanup'
  if(Get-Process -Id $browserIds -ErrorAction SilentlyContinue){throw 'An old browser process survived close'}
  $app.Refresh()
  "PASS close $i, WebView2 processes $($before.Count) -> 0, aggregate working set $([math]::Round($memory,1)) MiB, cleanup observed at $($elapsed.ElapsedMilliseconds) ms, manager private $([math]::Round($app.PrivateMemorySize64/1MB,1)) MiB"
  if($i -eq 3){break}
  [MeowWindowCheck]::Send($app.Id,$tray,0x111,1001)
  [MeowWindowCheck]::Send($app.Id,$tray,0x111,1001)
  Wait-MeowCondition {(Test-Path -LiteralPath $paint) -and [MeowWindowCheck]::IsWindowVisible($main)} 'tray reopen'
  Test-MeowConnection (20+$i)
 }
 "PASS minimize, repeated tray reopen, one Meow PID and uninterrupted CONNECT tunnel"
 [MeowWindowCheck]::Send($app.Id,$tray,0x111,1002)
 if(!$app.WaitForExit(10000) -or !$core.WaitForExit(3000)){throw 'Tray quit left a child running'}
 'PASS tray quit while WebView is absent'
}finally{
 foreach($c in $client,$peer){if($c){$c.Dispose()}}
 foreach($l in $ports){$l.Stop()}
 if($app -and !$app.HasExited){
  $owned=[MeowWindowCheck]::Find($app.Id,'ClashMeowTrayWindow')
  if($owned){[MeowWindowCheck]::Send($app.Id,$owned,0x111,1002)}
  if(!$app.WaitForExit(6000)){$app.Kill($true);$app.WaitForExit()}
 }
 if($core -and !$core.HasExited){$core.Kill();$core.WaitForExit()}
 $absolute=(Resolve-Path -LiteralPath $work).Path
 if($absolute -eq $work -and (Split-Path $absolute -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and (Split-Path $absolute -Leaf) -match '^clash-meow-webview-[0-9a-f]{32}$'){
  for($i=0;$i -lt 30 -and @(Get-MeowBrowserProcesses).Count;$i++){Start-Sleep -Milliseconds 160}
  if(!@(Get-MeowBrowserProcesses).Count){Remove-Item -LiteralPath $absolute -Recurse -Force}
 }
}
