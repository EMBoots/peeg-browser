; Peeg Browser installer (Inno Setup 6). Built by .github/workflows/release.yml:
;   iscc /DAppVersion=0.1.0 installer\peeg.iss
;
; Installs per user (no admin prompt) to %LOCALAPPDATA%\Programs\Peeg Browser, downloads the
; Firefox engine from Mozilla on first install, adds Start menu / desktop shortcuts with the Peeg
; icon, registers Peeg as a browser in Windows' Default apps, and adds an uninstaller.
; Updates run this same installer silently (/VERYSILENT), so it must keep user data and the engine.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#define AppName "Peeg Browser"
#define AppId "EMBoots.PeegBrowser"

[Setup]
AppId={{05F434BB-E97D-4E94-A7EC-AB86B23AB644}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=EMBoots
AppPublisherURL=https://github.com/EMBoots/peeg-browser
AppSupportURL=https://github.com/EMBoots/peeg-browser/issues
AppUpdatesURL=https://github.com/EMBoots/peeg-browser/releases
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=Output
OutputBaseFilename=PeegBrowser-{#AppVersion}-setup
SetupIconFile=..\assets\peeg.ico
UninstallDisplayIcon={app}\Peeg Browser.exe
UninstallDisplayName={#AppName}
WizardStyle=modern
WizardSmallImageFile=..\assets\installer-small.bmp,..\assets\installer-small-2x.bmp
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=yes
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#BinDir}\peeg.exe"; DestDir: "{app}"; DestName: "Peeg Browser.exe"; Flags: ignoreversion
Source: "{#BinDir}\peeg-tool.exe"; DestDir: "{app}"; DestName: "Peeg Tool.exe"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\Peeg Browser.exe"; AppUserModelID: "{#AppId}"; Comment: "Browse the web"
Name: "{autoprograms}\Peeg Tool"; Filename: "{app}\Peeg Tool.exe"; Comment: "Updates, import from Firefox, profiles"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\Peeg Browser.exe"; AppUserModelID: "{#AppId}"; Tasks: desktopicon

[Registry]
; The engine reads its taskbar ID from here, so its windows group under the Peeg shortcut and icon.
Root: HKA; Subkey: "Software\Mozilla\Firefox\TaskBarIDs"; ValueType: string; ValueName: "{app}\engine"; ValueData: "{#AppId}"; Flags: uninsdeletevalue

; Register as a browser (appears in Settings > Apps > Default apps).
Root: HKA; Subkey: "Software\Classes\PeegBrowserHTML"; ValueType: string; ValueName: ""; ValueData: "Peeg Browser HTML Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\PeegBrowserHTML\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Peeg Browser.exe,0"
Root: HKA; Subkey: "Software\Classes\PeegBrowserHTML\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Peeg Browser.exe"" -osint -url ""%1"""
Root: HKA; Subkey: "Software\Classes\PeegBrowserURL"; ValueType: string; ValueName: ""; ValueData: "Peeg Browser URL"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\PeegBrowserURL"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\PeegBrowserURL\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Peeg Browser.exe,0"
Root: HKA; Subkey: "Software\Classes\PeegBrowserURL\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Peeg Browser.exe"" -osint -url ""%1"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser"; ValueType: string; ValueName: ""; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\Peeg Browser.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\Peeg Browser.exe"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\Peeg Browser.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "A lean, Peeg-styled browser built on Firefox"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "PeegBrowserHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "PeegBrowserHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "PeegBrowserHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "PeegBrowserURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "PeegBrowserURL"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities\StartMenu"; ValueType: string; ValueName: "StartMenuInternet"; ValueData: "PeegBrowser"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Peeg Browser"; ValueData: "Software\Clients\StartMenuInternet\PeegBrowser\Capabilities"; Flags: uninsdeletevalue

[Run]
; First install: unpack the Firefox engine downloaded on the "Downloading" page (checked: signed by Mozilla).
Filename: "{app}\Peeg Tool.exe"; Parameters: "engine install ""{tmp}\firefox-setup.exe"" --quiet"; StatusMsg: "Setting up the browser engine..."; Flags: runhidden waituntilterminated; Check: EngineDownloaded
; Every install and update: put the new Peeg config and theme into the engine.
Filename: "{app}\Peeg Tool.exe"; Parameters: "repair --quiet"; StatusMsg: "Applying Peeg's settings..."; Flags: runhidden waituntilterminated; Check: EngineInstalled
Filename: "{app}\Peeg Browser.exe"; Description: "Start Peeg Browser"; Flags: nowait postinstall skipifsilent
; Updates (silent): start Peeg again when the Update button asked for a restart.
Filename: "{app}\Peeg Browser.exe"; Flags: nowait; Check: RestartAfterUpdate

[UninstallDelete]
Type: filesandordirs; Name: "{app}\engine"
Type: filesandordirs; Name: "{app}\engine.new"
Type: filesandordirs; Name: "{app}\engine.old"
Type: filesandordirs; Name: "{app}\engine.extract"
Type: filesandordirs; Name: "{app}\peeg"

[Code]
var
  DownloadPage: TDownloadWizardPage;

function EngineInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\engine\firefox.exe'));
end;

function RestartAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:PEEGRESTART|0}') = '1');
end;

function EngineDownloaded: Boolean;
begin
  Result := FileExists(ExpandConstant('{tmp}\firefox-setup.exe'));
end;

procedure InitializeWizard;
begin
  DownloadPage := CreateDownloadPage('Downloading the browser engine',
    'Peeg Browser runs on Firefox''s engine, downloaded from Mozilla. This happens once; after that Peeg keeps it up to date.', nil);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpReady) and not EngineInstalled then begin
    DownloadPage.Clear;
    DownloadPage.Add('https://download.mozilla.org/?product=firefox-latest-ssl&os=win64&lang=en-US', 'firefox-setup.exe', '');
    DownloadPage.Show;
    try
      try
        DownloadPage.Download;
      except
        if not DownloadPage.AbortedByUser then
          SuppressibleMsgBox('The engine download failed: ' + GetExceptionMessage + #13#10#13#10 +
            'Peeg Browser will try again the first time you start it.', mbError, MB_OK, IDOK);
      end;
    finally
      DownloadPage.Hide;
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    if SuppressibleMsgBox('Also delete your Peeg Browser data (bookmarks, history, passwords saved in Peeg, open tabs)?' + #13#10#13#10 +
         ExpandConstant('{userappdata}\Peeg Browser'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(ExpandConstant('{userappdata}\Peeg Browser'), True, True, True);
end;
