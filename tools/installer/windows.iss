; The Windows installer (docs/desktop-installer.md), for Inno Setup 6.3 or later:
;
;   iscc /DStage=FOLDER /DVersion=0.1.0 /OOUT windows.iss
;
; FOLDER holds Oscairn\ (the app's folder) and, once Windows builds make them (RFC 0041), DAW Plugins\ with Oscairn.clap
; and Oscairn.vst3; a format that is not there is no component. Signed, with its uninstaller, when given a sign tool:
;   /DSign "/Soscairn=signtool.exe sign ... $f"
#ifndef Stage
  #error Give the folder to install from: /DStage=FOLDER
#endif
#ifndef Version
  #error Give the version: /DVersion=0.1.0
#endif
#define Clap Stage + "\DAW Plugins\Oscairn.clap"
#define Vst3 Stage + "\DAW Plugins\Oscairn.vst3"

[Setup]
; Never change the AppId: an update finds the installed copy, and the formats chosen for it, by this.
AppId={{6C0B1C52-9E0D-4C0C-8E57-2B7C5B0E7A31}
AppName=Oscairn
AppVersion={#Version}
AppPublisher=Oscairn
AppPublisherURL=https://github.com/oscairn/oscairn
DefaultDirName={autopf}\Oscairn
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=Oscairn-{#Version}-windows-x86_64-setup
UninstallDisplayIcon={app}\oscairn-ui.exe
#ifdef Sign
SignTool=oscairn
#endif

[Types]
Name: "full"; Description: "Oscairn and every DAW plugin format"
Name: "custom"; Description: "Choose the DAW plugin formats"; Flags: iscustom

[Components]
Name: "app"; Description: "Oscairn (always installed)"; Types: full custom; Flags: fixed
#if FileExists(Clap)
Name: "clap"; Description: "CLAP plugin"; Types: full
#endif
#if FileExists(Vst3)
Name: "vst3"; Description: "VST3 plugin"; Types: full
#endif

[InstallDelete]
; Setup run again without a format removes it; Inno Setup alone would leave it.
#if FileExists(Clap)
Type: files; Name: "{commoncf64}\CLAP\Oscairn.clap"; Components: not clap
#endif
#if FileExists(Vst3)
Type: files; Name: "{commoncf64}\VST3\Oscairn.vst3"; Components: not vst3
#endif

[Files]
Source: "{#Stage}\Oscairn\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Components: app
; shortcut: one file per format, change to a folder if the Windows build makes Oscairn.vst3 a bundle (RFC 0041).
#if FileExists(Clap)
Source: "{#Clap}"; DestDir: "{commoncf64}\CLAP"; Flags: ignoreversion; Components: clap
#endif
#if FileExists(Vst3)
Source: "{#Vst3}"; DestDir: "{commoncf64}\VST3"; Flags: ignoreversion; Components: vst3
#endif

[Icons]
Name: "{autoprograms}\Oscairn"; Filename: "{app}\oscairn-ui.exe"
