; Rendered by scripts/make-windows-installer.ps1 with __VERSION__, __VERSION4__,
; __SOURCE_DIR__, __OUT_DIR__, __ICON__ and __SIGNING__ substituted.

[Setup]
AppId={{FED2043B-C015-417D-94E9-C6415B8E1AF1}
AppName=Tenca
AppVersion=__VERSION__
AppVerName=Tenca __VERSION__
AppPublisher=Marmanvii
AppPublisherURL=https://github.com/Marmanvii/tenca
AppSupportURL=https://github.com/Marmanvii/tenca/issues
AppUpdatesURL=https://github.com/Marmanvii/tenca/releases
AppCopyright=Copyright 2026 Marmanvii
DefaultDirName={localappdata}\Programs\Tenca
DefaultGroupName=Tenca
DisableDirPage=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=__OUT_DIR__
OutputBaseFilename=Tenca-windows-x86_64-setup
SetupIconFile=__ICON__
UninstallDisplayIcon={app}\tenca.exe
UninstallDisplayName=Tenca
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=no
CloseApplications=yes
RestartApplications=no
VersionInfoDescription=Tenca installer
VersionInfoCompany=Marmanvii
VersionInfoProductName=Tenca
VersionInfoVersion=__VERSION4__
VersionInfoProductVersion=__VERSION4__
__SIGNING__

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "__SOURCE_DIR__\tenca.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "__SOURCE_DIR__\uv.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tenca"; Filename: "{app}\tenca.exe"
Name: "{autodesktop}\Tenca"; Filename: "{app}\tenca.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\tenca.exe"; Description: "{cm:LaunchProgram,Tenca}"; Flags: nowait postinstall skipifsilent
