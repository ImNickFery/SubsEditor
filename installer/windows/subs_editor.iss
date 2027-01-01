; Subs Editor — Single-File Windows Installer (Inno Setup 6)
; Bundles SubsEditor.exe + FFmpeg (ffmpeg.exe), Start Menu / Desktop shortcuts,
; proper Apps & Features uninstaller, and Windows Explorer subtitle file associations.

#ifndef MyAppVersion
  #define MyAppVersion "0.2.3"
#endif
#ifndef MyAppTag
  #define MyAppTag "V0.2.3"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\x86_64-pc-windows-msvc\release\subs-editor.exe"
#endif
#ifndef SourceFfmpeg
  #define SourceFfmpeg "..\..\win-ffmpeg\ffmpeg.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\.."
#endif
#ifndef OutputBaseName
  #define OutputBaseName "SubsEditor-V0.2.3-windows-x86_64-setup"
#endif

[Setup]
AppId={{A7C9F312-4D58-4B8F-9E2D-6C8A1B4E9021}
AppName=Subs Editor
AppVersion={#MyAppTag}
AppVerName=Subs Editor {#MyAppTag}
AppPublisher=ImNickFery
AppPublisherURL=https://github.com/ImNickFery/SubsEditor
AppSupportURL=https://github.com/ImNickFery/SubsEditor/issues
AppUpdatesURL=https://github.com/ImNickFery/SubsEditor/releases
DefaultDirName={autopf}\Subs Editor
DefaultGroupName=Subs Editor
AllowNoIcons=yes
LicenseFile=..\..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseName}
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\SubsEditor.exe
UninstallDisplayName=Subs Editor {#MyAppTag}
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductName=Subs Editor
VersionInfoProductVersion={#MyAppVersion}.0
VersionInfoProductTextVersion={#MyAppTag}
VersionInfoDescription=Subs Editor Installer (with bundled FFmpeg)

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "assoc_subs"; Description: "Register ""Open with Subs Editor"" for subtitle files (.srt, .ass, .ssa, .vtt, .sbv, .ttml, .sub, .stl, .pac)"; GroupDescription: "File Associations:"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "SubsEditor.exe"; Flags: ignoreversion
Source: "{#SourceFfmpeg}"; DestDir: "{app}"; DestName: "ffmpeg.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\Subs Editor"; Filename: "{app}\SubsEditor.exe"; Comment: "Cross-platform Subtitle Studio"
Name: "{group}\Uninstall Subs Editor"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Subs Editor"; Filename: "{app}\SubsEditor.exe"; Tasks: desktopicon; Comment: "Cross-platform Subtitle Studio"

[Registry]
; Register SubsEditor.exe in Windows App Paths & Open With list
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\SubsEditor.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\SubsEditor.exe"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\SubsEditor.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

; ProgID for Subs Editor subtitle documents
Root: HKA; Subkey: "Software\Classes\SubsEditor.Subtitle"; ValueType: string; ValueName: ""; ValueData: "Subtitle Document (Subs Editor)"; Tasks: assoc_subs; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\SubsEditor.Subtitle\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\SubsEditor.exe"",0"; Tasks: assoc_subs
Root: HKA; Subkey: "Software\Classes\SubsEditor.Subtitle\shell\open"; ValueType: string; ValueName: ""; ValueData: "Open with Subs Editor"; Tasks: assoc_subs
Root: HKA; Subkey: "Software\Classes\SubsEditor.Subtitle\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\SubsEditor.exe"" ""%1"""; Tasks: assoc_subs

; Register in Applications\SubsEditor.exe for Windows 10/11 Open With menu
Root: HKA; Subkey: "Software\Classes\Applications\SubsEditor.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Subs Editor"; Tasks: assoc_subs; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\SubsEditor.exe\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\SubsEditor.exe"",0"; Tasks: assoc_subs
Root: HKA; Subkey: "Software\Classes\Applications\SubsEditor.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\SubsEditor.exe"" ""%1"""; Tasks: assoc_subs

; Register OpenWithProgids for all major subtitle formats (safe & non-destructive)
Root: HKA; Subkey: "Software\Classes\.srt\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ass\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ssa\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.vtt\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.sbv\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ttml\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.sub\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.stl\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.pac\OpenWithProgids"; ValueType: string; ValueName: "SubsEditor.Subtitle"; ValueData: ""; Tasks: assoc_subs; Flags: uninsdeletevalue

[Run]
Filename: "{app}\SubsEditor.exe"; Description: "{cm:LaunchProgram,Subs Editor}"; Flags: nowait postinstall skipifsilent
