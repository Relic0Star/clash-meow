param([Parameter(Mandatory=$true)][string]$Directory,[Parameter(Mandatory=$true)][string]$Compiler)
$ErrorActionPreference='Stop'
$root=$PSScriptRoot
$source=(Resolve-Path -LiteralPath $Directory).Path
$work=Join-Path ([IO.Path]::GetTempPath()) ('clash-meow-upgrade-'+[guid]::NewGuid().ToString('N'))
$target=Join-Path $work 'Clash Meow'
$other=Join-Path $work 'Unrelated'
$old=$null
$peer=$null
try {
 New-Item -ItemType Directory -Path "$target\data",$other | Out-Null
 # A hidden window that only honors the tray Quit command, like the old client.
 $stub=@'
using System;
using System.IO;
using System.Runtime.InteropServices;
class Tray {
 delegate IntPtr Proc(IntPtr h, uint msg, IntPtr w, IntPtr l);
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]
 struct Wnd { public uint style; public Proc proc; public int a,b; public IntPtr instance,icon,cursor,brush,menu; public string name; }
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern ushort RegisterClass(ref Wnd c);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr CreateWindowEx(uint ex,string cls,string title,uint style,int x,int y,int w,int h,IntPtr parent,IntPtr menu,IntPtr instance,IntPtr param);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr DefWindowProc(IntPtr h,uint msg,IntPtr w,IntPtr l);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetMessage(IntPtr msg,IntPtr h,uint a,uint b);
 [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr DispatchMessage(IntPtr msg);
 [DllImport("user32.dll")] static extern void PostQuitMessage(int n);
 static Proc handler = Handle;
 static IntPtr Handle(IntPtr h,uint msg,IntPtr w,IntPtr l) {
   if(msg==0x111 && w.ToInt64()==1002){ File.WriteAllText("quit.flag","1002"); PostQuitMessage(0); return IntPtr.Zero; }
   if(msg==16)return IntPtr.Zero;
   return DefWindowProc(h,msg,w,l);
 }
 static int Main(){
   Wnd c=new Wnd(); c.name="ClashMeowTrayWindow";c.proc=handler;c.instance=Marshal.GetHINSTANCE(typeof(Tray).Module);
   if(RegisterClass(ref c)==0)return 1;
   if(CreateWindowEx(128,c.name,c.name,0x80000000,0,0,0,0,IntPtr.Zero,IntPtr.Zero,c.instance,IntPtr.Zero)==IntPtr.Zero)return 2;
   File.WriteAllText("ready.flag","yes");
   IntPtr buf=Marshal.AllocHGlobal(128);
   while(GetMessage(buf,IntPtr.Zero,0,0)>0) DispatchMessage(buf);
   return 0;
 }
}
'@
 [IO.File]::WriteAllText("$work\stub.cs",$stub)
 & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$target\clash-meow.exe" "$work\stub.cs"
 if($LASTEXITCODE){throw 'Stub build failed'}
 Copy-Item -LiteralPath "$target\clash-meow.exe" -Destination $other
 $iss=[IO.File]::ReadAllText("$root\setup.iss").Replace('#define PackageDir "clash-meow-windows-x64"',('#define PackageDir "'+$source+'"')).Replace('SetupIconFile=icon.ico',('SetupIconFile='+$root+'\icon.ico')).Replace('Source: "defaults\',('Source: "'+$root+'\defaults\'))
 $iss=$iss -replace '(?ms)^\[Icons\].*?^\[Code\]', '[Code]'
 $iss=$iss -replace '(?m)^AppId=.*$',("AppId={{"+[guid]::NewGuid().ToString()+"}"+[Environment]::NewLine+'UsePreviousAppDir=no'+[Environment]::NewLine+'Uninstallable=no'+[Environment]::NewLine+'CreateUninstallRegKey=no')
 $iss=$iss -replace '(?m)^DefaultDirName=.*$',("DefaultDirName="+$target)
 if($iss.Contains('[Icons]') -or $iss.Contains('[Run]') -or !$iss.Contains('Uninstallable=no') -or !$iss.Contains('DefaultDirName='+$target)){throw 'Fixture isolation failed'}
 [IO.File]::WriteAllText("$work\fixture.iss",$iss,[Text.UTF8Encoding]::new($true))
 & $Compiler '/Q' "/O$work" '/FUpgrade' "$work\fixture.iss"
 if($LASTEXITCODE){throw 'Fixture setup build failed'}
 [IO.File]::WriteAllText("$target\config.yaml",'# preserved')
 [IO.File]::WriteAllText("$target\data\profiles.json",'{"preserved":true}')
 $old=Start-Process -FilePath "$target\clash-meow.exe" -WorkingDirectory $target -WindowStyle Hidden -PassThru
 $peer=Start-Process -FilePath "$other\clash-meow.exe" -WorkingDirectory $other -WindowStyle Hidden -PassThru
 foreach($dir in $target,$other){
   for($i=0;$i -lt 60 -and !(Test-Path -LiteralPath "$dir\ready.flag");$i++){Start-Sleep -Milliseconds 100}
   if(!(Test-Path -LiteralPath "$dir\ready.flag")){throw 'Stub failed to create tray window'}
 }
 $setup=Start-Process -FilePath "$work\Upgrade.exe" -WorkingDirectory $work -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=""$target"" /LOG=""$work\test.log""" -WindowStyle Hidden -PassThru -Wait
 if($setup.ExitCode){Get-Content "$work\test.log" -Tail 24;throw "Setup failed $($setup.ExitCode)"}
 if(!$old.HasExited -or $peer.HasExited -or !(Test-Path -LiteralPath "$target\quit.flag")){throw 'Wrong process shutdown behavior'}
 if([IO.File]::ReadAllText("$target\config.yaml") -ne '# preserved' -or [IO.File]::ReadAllText("$target\data\profiles.json") -ne '{"preserved":true}'){throw 'Settings lost'}
 foreach($name in 'clash-meow.exe','meow.exe','wintun.dll','frontend\meow.js'){
   if((Get-FileHash "$target\$name").Hash -ne (Get-FileHash "$source\$name").Hash){throw "Incorrect upgrade file $name"}
 }
 $kernelHash=(Get-FileHash -LiteralPath "$target\meow.exe" -Algorithm SHA256).Hash
 $driverHash=(Get-FileHash -LiteralPath "$target\wintun.dll" -Algorithm SHA256).Hash
 foreach($check in @(
   @{Pair="${kernelHash}:$driverHash";Code=0},
   @{Pair="${driverHash}:$driverHash";Code=1},
   @{Pair="${kernelHash}:$kernelHash";Code=1}
 )){
   $verify=Start-Process -FilePath "$target\clash-meow.exe" -WorkingDirectory $target -ArgumentList @('--check-tun-bundle',$check.Pair) -WindowStyle Hidden -PassThru -Wait
   if($verify.ExitCode -ne $check.Code){throw 'Installed manager did not enforce its compiled kernel and driver pins'}
 }
 if([IO.File]::ReadAllText("$target\config.yaml") -ne '# preserved' -or [IO.File]::ReadAllText("$target\data\profiles.json") -ne '{"preserved":true}'){throw 'Bundle checks loaded or changed user settings'}
 'PASS installed manager accepted the shipped pins and rejected mismatched kernel and driver without loading a profile.'
 'PASS Setup quit the target via WM_COMMAND 1002, preserved existing data, installed new files and left the other instance running.'
 # A still-locked core must abort before Setup overwrites even the first file.
 [IO.File]::WriteAllText("$target\clash-meow.exe",'preserve-while-busy')
 $locked=[IO.File]::Open("$target\meow.exe",[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::None)
 try {
   $busy=Start-Process -FilePath "$work\Upgrade.exe" -WorkingDirectory $work -ArgumentList "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=""$target"" /LOG=""$work\busy.log""" -WindowStyle Hidden -PassThru -Wait
   if(!$busy.ExitCode -or [IO.File]::ReadAllText("$target\clash-meow.exe") -ne 'preserve-while-busy' -or $peer.HasExited){throw 'Setup did not abort before overwriting a busy installation'}
   'PASS Setup blocked copying while the core was locked.'
 } finally { $locked.Dispose() }
}finally{
 foreach($stubProcess in $old,$peer){if($stubProcess -and !$stubProcess.HasExited){$stubProcess.Kill();$stubProcess.WaitForExit()}}
 if((Resolve-Path -LiteralPath $work).Path -eq $work -and (Split-Path $work -Leaf) -match '^clash-meow-upgrade-[0-9a-f]{32}$' -and (Split-Path $work -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\')){
   Remove-Item -LiteralPath $work -Recurse -Force
 }
}
