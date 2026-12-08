; Per-user Inno Setup script for the native GPUI Windows client.
; scripts/package-gpui-windows.ps1 passes Version, SourceDir and OutputDir as ISPP defines.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\gpui-app\dist\package"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\gpui-app\dist"
#endif

[Setup]
AppId={{28D3892E-6A12-4581-AFE3-F9681C99E0AE}
AppName=GpuiSVN
AppVersion={#Version}
AppVerName=GpuiSVN {#Version}
AppPublisher=GpuiSVN
DefaultDirName={localappdata}\Programs\GpuiSVN
DefaultGroupName=GpuiSVN
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile={#SourceDir}\LICENSE.txt
OutputDir={#OutputDir}
OutputBaseFilename=GpuiSVN_{#Version}_x64-setup
SetupIconFile=..\..\gpui-app\assets\icons\icon.ico
UninstallDisplayIcon={app}\GpuiSVN.exe
UninstallDisplayName=GpuiSVN {#Version}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; x64compatible needs Inno Setup 6.3 or newer.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#SourceDir}\GpuiSVN.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\GpuiSVN.ico"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\GpuiSVN"; Filename: "{app}\GpuiSVN.exe"; IconFilename: "{app}\GpuiSVN.ico"
Name: "{group}\Uninstall GpuiSVN"; Filename: "{uninstallexe}"
Name: "{autodesktop}\GpuiSVN"; Filename: "{app}\GpuiSVN.exe"; IconFilename: "{app}\GpuiSVN.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\GpuiSVN.exe"; Description: "{cm:LaunchProgram,GpuiSVN}"; Flags: nowait postinstall skipifsilent
