; Inno Setup script for the sheys-wot Windows installer (wot-setup-<version>-x86_64.exe).
;
;   iscc /DVersion=0.1.0-beta.2 /DSrc=<dir with wot.exe wotd.exe [wot-desktop.exe]> /DOut=<dir> wot.iss
;
; Per-user install (no admin prompt) into %LOCALAPPDATA%\Programs\Wot, `wot` added to the user
; PATH, Start Menu entry for the desktop app when it is bundled, uninstaller in Settings > Apps.

#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Src
  #error "pass /DSrc=<folder with the .exe files>"
#endif
#ifndef Out
  #define Out "."
#endif
#define HasDesktop FileExists(AddBackslash(Src) + "wot-desktop.exe")
; Numeric x.y.z.0 for the file-version resource ("0.1.0-beta.2" -> "0.1.0.0").
#define NumericVersion Copy(Version, 1, Pos("-", Version + "-") - 1) + ".0"

[Setup]
AppId={{6F1B7C52-3A0E-4D8B-9B64-5E7D2C1A9F30}
AppName=sheys-wot
AppVersion={#Version}
AppPublisher=sheys-wot
AppPublisherURL=https://github.com/muhammad-shameel-ks/sheys-wot
AppSupportURL=https://github.com/muhammad-shameel-ks/sheys-wot/issues
VersionInfoVersion={#NumericVersion}
DefaultDirName={autopf}\Wot
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
OutputDir={#Out}
OutputBaseFilename=wot-setup-{#Version}-x86_64
UninstallDisplayName=sheys-wot
CloseApplications=yes
RestartApplications=no

[Files]
Source: "{#Src}\wot.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Src}\wotd.exe"; DestDir: "{app}"; Flags: ignoreversion
#if HasDesktop
Source: "{#Src}\wot-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif

[Icons]
#if HasDesktop
Name: "{autoprograms}\Wot"; Filename: "{app}\wot-desktop.exe"; AppUserModelID: "dev.sheys.wot.desktop"
#endif

[Run]
; The agent's shell tool needs bash; Git for Windows provides it.
Filename: "{localappdata}\Microsoft\WindowsApps\winget.exe"; \
  Parameters: "install -e --id Git.Git --silent --accept-package-agreements --accept-source-agreements"; \
  StatusMsg: "Installing Git for Windows (the agent shell needs bash)..."; \
  Flags: runhidden waituntilterminated; Check: NeedsGit and WingetExists
#if HasDesktop
Filename: "{app}\wot-desktop.exe"; Description: "Open Wot"; Flags: nowait postinstall skipifsilent
#else
Filename: "{cmd}"; Parameters: "/k ""{app}\wot.exe"" setup"; Description: "Set up wot in a terminal"; Flags: nowait postinstall skipifsilent
#endif

[UninstallRun]
Filename: "{app}\wot.exe"; Parameters: "daemon stop"; Flags: runhidden; RunOnceId: "StopDaemon"

[Code]
const
  EnvKey = 'Environment';

function GitBashExists: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\Git\bin\bash.exe'))
    or FileExists(ExpandConstant('{commonpf32}\Git\bin\bash.exe'))
    or FileExists(ExpandConstant('{localappdata}\Programs\Git\bin\bash.exe'));
end;

function NeedsGit: Boolean;
begin
  Result := not GitBashExists;
end;

function WingetExists: Boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\Microsoft\WindowsApps\winget.exe'));
end;

procedure ChangePath(Add: Boolean);
var
  Paths, App: string;
begin
  App := ExpandConstant('{app}');
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Paths) then
    Paths := '';
  if Add then
  begin
    if Pos(';' + Lowercase(App) + ';', ';' + Lowercase(Paths) + ';') = 0 then
    begin
      if (Paths <> '') and (Paths[Length(Paths)] <> ';') then
        Paths := Paths + ';';
      RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths + App);
    end;
  end
  else
  begin
    StringChangeEx(Paths, ';' + App, '', True);
    StringChangeEx(Paths, App + ';', '', True);
    StringChangeEx(Paths, App, '', True);
    RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Paths);
  end;
end;

// A running daemon holds wotd.exe open; stop it before the files are replaced.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Wot: string;
begin
  Wot := ExpandConstant('{app}\wot.exe');
  if FileExists(Wot) then
    Exec(Wot, 'daemon stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    ChangePath(True);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    ChangePath(False);
end;
