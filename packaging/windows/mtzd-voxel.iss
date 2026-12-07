; Windows installer (Inno Setup 6). Built by CI:
;   iscc /DAppVersion=0.1.0 /DBuild=abc1234 /DExe=path\to\mtzd-voxel.exe
;        /DOutput=mtzd-voxel-abc1234-windows-x86_64-setup packaging\windows\mtzd-voxel.iss
;
; Installs per user (no admin prompt) into %LOCALAPPDATA%\Programs\mtzdVoxel
; and makes mtzdVoxel the default app for .mvox.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Build
  #define Build "local"
#endif
#ifndef Exe
  #define Exe "..\..\target\release\mtzd-voxel.exe"
#endif
#ifndef Output
  #define Output "mtzd-voxel-setup"
#endif
#define ProgId "mtzdVoxel.Document"
#define ExeName "mtzd-voxel.exe"

[Setup]
; Never change: it identifies the installation for upgrades and uninstall.
AppId={{7DF967EA-6FFF-40A3-9C4B-FAA24FCF3ED3}
AppName=mtzdVoxel
AppVersion={#AppVersion} ({#Build})
AppVerName=mtzdVoxel
AppPublisher=mtzd
AppPublisherURL=https://github.com/MT-ZD/mtzdVoxel
AppUpdatesURL=https://github.com/MT-ZD/mtzdVoxel/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\mtzdVoxel
DefaultGroupName=mtzdVoxel
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
SetupIconFile=mtzd-voxel.ico
UninstallDisplayIcon={app}\{#ExeName}
UninstallDisplayName=mtzdVoxel
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=.
OutputBaseFilename={#Output}

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; Left by the auto-updater's exe swap.
Type: files; Name: "{app}\{#ExeName}.old"
Type: files; Name: "{app}\{#ExeName}.new"

[UninstallDelete]
Type: files; Name: "{app}\{#ExeName}.old"
Type: files; Name: "{app}\{#ExeName}.new"

[Icons]
Name: "{autoprograms}\mtzdVoxel"; Filename: "{app}\{#ExeName}"
Name: "{autodesktop}\mtzdVoxel"; Filename: "{app}\{#ExeName}"; Tasks: desktopicon

[Registry]
; .mvox documents open in mtzdVoxel.
Root: HKA; Subkey: "Software\Classes\.mvox"; ValueType: string; ValueName: ""; ValueData: "{#ProgId}"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mvox"; ValueType: string; ValueName: "Content Type"; ValueData: "application/x-mtzdvoxel"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mvox\OpenWithProgids"; ValueType: string; ValueName: "{#ProgId}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\{#ProgId}"; ValueType: string; ValueName: ""; ValueData: "mtzdVoxel document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#ProgId}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#ExeName}"",0"
Root: HKA; Subkey: "Software\Classes\{#ProgId}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#ExeName}"" ""%1"""
; Listed under "Open with" by its name and icon.
Root: HKA; Subkey: "Software\Classes\Applications\{#ExeName}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "mtzdVoxel"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#ExeName}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#ExeName}"",0"
Root: HKA; Subkey: "Software\Classes\Applications\{#ExeName}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#ExeName}"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\{#ExeName}\SupportedTypes"; ValueType: string; ValueName: ".mvox"; ValueData: ""

[Run]
Filename: "{app}\{#ExeName}"; Description: "{cm:LaunchProgram,mtzdVoxel}"; Flags: nowait postinstall skipifsilent
