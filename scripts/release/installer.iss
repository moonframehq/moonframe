; Parameterized Inno Setup 6 installer script for Moonframe and all standalone
; or bundled Moonframe apps. Invoked via scripts/release/make-windows-installer.ps1.
;
; Installs per-user under %LOCALAPPDATA%\Programs\<AppName> by default so no
; UAC prompt is needed and in-place self-updates can run silently with:
;   <setup>.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS

#ifndef AppName
  #error "AppName must be defined"
#endif
#ifndef AppVersion
  #error "AppVersion must be defined"
#endif
#ifndef AppExe
  #error "AppExe must be defined"
#endif
#ifndef AppId
  #error "AppId must be defined"
#endif
#ifndef SourceDir
  #error "SourceDir must be defined"
#endif
#ifndef OutputDir
  #error "OutputDir must be defined"
#endif
#ifndef OutputBaseFilename
  #error "OutputBaseFilename must be defined"
#endif
#ifndef AppPublisher
  #define AppPublisher "Moonframe"
#endif
#ifndef AppURL
  #define AppURL "https://moonframe.dev"
#endif

[Setup]
AppId={#AppId}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
AppUpdatesURL={#AppURL}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2
SolidCompression=yes
; Parallelize LZMA2 across runner cores in a 64-bit helper process so packaging
; does not serialize inside 32-bit ISCC.exe.
LZMAUseSeparateProcess=yes
CompressionThreads=auto
LZMANumBlockThreads=4
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=no
UninstallDisplayIcon={app}\{#AppExe}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
