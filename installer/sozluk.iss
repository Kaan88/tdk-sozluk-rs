; Inno Setup script for Sözlük. Per user, no elevation, like Hub's other apps.
; Build: ISCC.exe /DAppVersion=0.10.0 installer\sozluk.iss  (tools\build-installer.ps1 builds the exe first)
; The self-update (src/update.rs) runs this setup as
;   Sozluk-Setup-X.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=... /DIR=<folder of the running exe> /WAITPID=<pid> /RELAUNCH=1
; /WAITPID waits (at most 30 s) for the running app to exit before files are replaced, and /RELAUNCH=1
; starts the app again from /DIR when the setup is done, with --update-failed if it did not finish.
; Without those two (Hub runs it with just /VERYSILENT /SUPPRESSMSGBOXES /NORESTART) nothing differs.
; The AppId below is the uninstall key {4FB1F2BC-2BEF-4862-B431-0EE595F96973}_is1 that Hub's catalog names. Never change it.

#ifndef AppVersion
  #define AppVersion "0.10.0"
#endif
#define Dash Pos("-", AppVersion)
#if Dash > 0
  #define NumVer Copy(AppVersion, 1, Dash - 1)
#else
  #define NumVer AppVersion
#endif
#define AppName "Sözlük"
#define AppExe "sozluk.exe"

[Setup]
AppId={{4FB1F2BC-2BEF-4862-B431-0EE595F96973}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Kaan88
AppPublisherURL=https://github.com/Kaan88/tdk-sozluk-rs
VersionInfoVersion={#NumVer}.0
DefaultDirName={localappdata}\Programs\Sozluk
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\icon.ico
UninstallDisplayName={#AppName}
CloseApplications=yes
RestartApplications=no
OutputDir=..\target\installer
OutputBaseFilename=Sozluk-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Turkish, like the app; English when the setup is started with /LANG=english.
LanguageDetectionMethod=none
ShowLanguageDialog=no

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
turkish.DesktopIcon=Masaüstü kısayolu oluştur
turkish.Shortcuts=Kısayollar:
turkish.StartApp={#AppName} uygulamasını başlat
english.DesktopIcon=Create a desktop shortcut
english.Shortcuts=Shortcuts:
english.StartApp=Start {#AppName}

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:Shortcuts}"; Flags: unchecked

[Files]
Source: "..\target\release\sozluk.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\icon.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:StartApp}"; Flags: nowait postinstall skipifsilent

[Code]
// The two parameters only the app's self-update passes; see the header of this file.
const
  SYNCHRONIZE = $00100000;
  WAIT_MS = 30000;

function OpenProcess(DesiredAccess: Cardinal; InheritHandle: Integer; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

var
  Installed: Boolean;

// The app that started this setup is still closing: wait for it, so that its exe can be replaced.
// Always True: a process that is gone, or does not end in time, must not stop the setup (the
// Restart Manager of CloseApplications=yes is still there for it).
function InitializeSetup(): Boolean;
var
  Pid: Integer;
  Process: THandle;
begin
  Result := True;
  Pid := StrToIntDef(ExpandConstant('{param:WAITPID|0}'), 0);
  if Pid > 0 then
  begin
    Process := OpenProcess(SYNCHRONIZE, 0, Pid);
    if Process <> 0 then
    begin
      Log(Format('Waiting for process %d to end', [Pid]));
      if WaitForSingleObject(Process, WAIT_MS) <> 0 then
        Log('It is still running; going on');
      CloseHandle(Process);
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

// After a self-update: start the app again from where it was, as the user (not as the setup).
procedure DeinitializeSetup();
var
  Dir, Params: String;
  Code: Integer;
begin
  if ExpandConstant('{param:RELAUNCH|0}') <> '1' then
    Exit;
  Dir := RemoveBackslash(ExpandConstant('{param:DIR|}'));
  if (Dir = '') or not FileExists(Dir + '\{#AppExe}') then
    Exit;
  if Installed then
    Params := ''
  else
    Params := '--update-failed';
  Log(Format('Starting %s\{#AppExe} %s', [Dir, Params]));
  ExecAsOriginalUser(Dir + '\{#AppExe}', Params, Dir, SW_SHOWNORMAL, ewNoWait, Code);
end;
