#define MyAppName "Clash Meow"
#define MyAppVersion "0.1.31"
#define MyAppExeName "clash-meow.exe"
#define RepoURL "https://github.com/Relic0Star/clash-meow"
#define PackageDir "clash-meow-windows-x64"

[Setup]
AppId={{5F7585D3-1B8F-43F2-98AD-2C7967F25177}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=Relic0Star
AppPublisherURL={#RepoURL}
AppSupportURL={#RepoURL}/issues
AppUpdatesURL={#RepoURL}/releases
VersionInfoVersion={#MyAppVersion}.0
VersionInfoDescription=Clash Meow for Windows x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; The manager saves config.yaml and data beside the executable.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableDirPage=no
AllowNoIcons=yes
WizardStyle=modern
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
OutputDir=.
OutputBaseFilename=Clash-Meow-{#MyAppVersion}-windows-x64-Setup
Compression=lzma2
SolidCompression=yes
RestartApplications=no
CloseApplications=no

[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "chinesetraditional"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
chinesesimplified.QuitFailed=旧版 Clash Meow 未能退出。请从通知区域右键选择“退出 Clash Meow”，等待内核结束后重试。
chinesetraditional.QuitFailed=舊版 Clash Meow 無法結束。請從系統匣選擇「結束 Clash Meow」，等候核心結束後重試。
english.QuitFailed=Clash Meow is still running. Choose Quit Clash Meow from its tray menu, wait for the core to exit, and retry.
japanese.QuitFailed=Clash Meow を終了できません。トレイから終了し、コアの停止後に再試行してください。

chinesesimplified.TunService=安装 TUN 服务，允许普通权限开启 TUN 和网络保护（需管理员授权）
chinesetraditional.TunService=安裝 TUN 服務，允許一般權限啟用 TUN 和網路保護（需要系統管理員授權）
english.TunService=Install the TUN service for TUN and network protection without running the app as administrator (requires approval)
japanese.TunService=一般ユーザーで TUN とネットワーク保護を利用するためのサービスをインストール（管理者の承認が必要）
chinesesimplified.ServiceFailed=TUN 服务未安装。稍后可在「设置」中安装或修复。
chinesetraditional.ServiceFailed=TUN 服務未安裝。稍後可在「設定」中安裝或修復。
english.ServiceFailed=The TUN service was not installed. You can install or repair it in Settings.
japanese.ServiceFailed=TUN サービスをインストールできませんでした。設定からインストールまたは修復できます。

chinesesimplified.RemoveTun=是否同时卸载 TUN 服务？其他使用该服务的 Clash Meow 副本也将失去普通权限支持。
chinesetraditional.RemoveTun=是否同時移除 TUN 服務？其他使用該服務的 Clash Meow 副本也將失去一般權限支援。
english.RemoveTun=Also remove the TUN service? Other copies of Clash Meow will lose standard-user TUN support.
japanese.RemoveTun=TUN サービスも削除しますか？ ほかの Clash Meow でも一般権限で TUN が使えなくなります。

[Tasks]
Name: "tunservice"; Description: "{cm:TunService}"; Flags: unchecked
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Only publish the known runtime files. The working directory may contain private profiles.
Source: "{#PackageDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\meow.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\wintun.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\LICENSE.wintun.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\LICENSE.meow.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\frontend\index.html"; DestDir: "{app}\frontend"; Flags: ignoreversion
Source: "{#PackageDir}\frontend\meow.js"; DestDir: "{app}\frontend"; Flags: ignoreversion
Source: "{#PackageDir}\frontend\i18n.js"; DestDir: "{app}\frontend"; Flags: ignoreversion
Source: "{#PackageDir}\frontend\meow.css"; DestDir: "{app}\frontend"; Flags: ignoreversion
Source: "{#PackageDir}\frontend\tauri-bridge.js"; DestDir: "{app}\frontend"; Flags: ignoreversion
Source: "defaults\config.yaml"; DestDir: "{app}"; Flags: onlyifdoesntexist uninsneveruninstall
Source: "defaults\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent


[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Helper, Params: String;
  Code: Integer;
begin
  Result := '';
  if not FileExists(ExpandConstant('{app}\{#MyAppExeName}')) then Exit;
  Helper := ExpandConstant('{tmp}\{#MyAppExeName}');
  if not FileExists(Helper) then ExtractTemporaryFile('{#MyAppExeName}');
  Params := '--quit-for-install "' + ExpandConstant('{app}') + '"';
  if not Exec(Helper, Params, ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Code) then
  begin
    Result := CustomMessage('QuitFailed');
    Exit;
  end;
  { A non-elevated installer cannot send WM_COMMAND to an elevated TUN client. }
  if (Code = 5) and not IsAdmin then
    if not ShellExec('runas', Helper, Params, ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, Code) then
    begin
      Result := CustomMessage('QuitFailed');
      Exit;
    end;
  if Code <> 0 then Result := CustomMessage('QuitFailed');
end;

const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ServiceCode: Integer;
  Startup: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  if RegQueryStringValue(HKCU, RunKey, '{#MyAppName}', Startup) and
     (CompareText(Startup, '"' + ExpandConstant('{app}\{#MyAppExeName}') + '" --tray') = 0) then
    RegDeleteValue(HKCU, RunKey, '{#MyAppName}');
  if UninstallSilent then Exit;
  if not RegKeyExists(HKLM64, 'SYSTEM\CurrentControlSet\Services\ClashMeowTun') then Exit;
  if MsgBox(CustomMessage('RemoveTun'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    Exec(ExpandConstant('{app}\{#MyAppExeName}'), '--service-action remove', ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ServiceCode);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  FileName, Locale: String;
  ServiceCode: Integer;
begin
  if CurStep <> ssPostInstall then Exit;
  if not WizardSilent and WizardIsTaskSelected('tunservice') then
  begin
    if not Exec(ExpandConstant('{app}\{#MyAppExeName}'), '--service-action install', ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ServiceCode)
      or (ServiceCode <> 0) then
      MsgBox(CustomMessage('ServiceFailed'), mbInformation, MB_OK);
  end;
  FileName := ExpandConstant('{app}\data\language.json');
  if FileExists(FileName) then Exit;
  if ActiveLanguage = 'english' then Locale := 'en'
  else if ActiveLanguage = 'japanese' then Locale := 'ja'
  else if ActiveLanguage = 'chinesetraditional' then Locale := 'zh-TW'
  else Locale := 'zh-CN';
  if ForceDirectories(ExtractFileDir(FileName)) then
    SaveStringToFile(FileName, '"' + Locale + '"', False);
end;
