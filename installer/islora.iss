; The per-user installer. scripts/release.ps1 passes AppVersion, SourceExe and
; the output folder, for example:
;   ISCC /DAppVersion=1.2.3 /DSourceExe=C:\path\islora.exe /OC:\out islora.iss
; It installs the same islora.exe that is offered on its own, so an installed
; copy keeps updating itself from inside the app.
;
; For silent runs: /MOVEOLDCOPY=1 (setup) puts the exe used so far in the
; Recycle Bin, /DELETESETTINGS (uninstall) removes the settings too.

#ifndef AppVersion
  #error Pass /DAppVersion=1.2.3
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=path\to\islora.exe
#endif

[Setup]
; Never change this: it is how a later setup, and the app itself, find the
; installed copy. install_record.rs holds the same value.
AppId={{AE535796-F903-4877-8D05-D3931D46433F}
AppName=Islora
AppVersion={#AppVersion}
AppPublisher=Islora
AppPublisherURL=https://github.com/ucanalgan/islora
AppSupportURL=https://github.com/ucanalgan/islora/issues
AppUpdatesURL=https://github.com/ucanalgan/islora/releases/latest
UninstallDisplayName=Islora
UninstallDisplayIcon={app}\islora.exe
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Islora
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
; StopIslora below closes a running copy the way its own Quit does.
CloseApplications=no
RestartApplications=no
SetupMutex=Local\IsloraSetup
OutputBaseFilename=islora-setup
SetupIconFile=..\assets\app.ico
WizardStyle=modern dynamic
; Both also fit the dark look.
WizardImageFile=..\assets\setup-side.png
WizardSmallImageFile=..\assets\setup-small.png
; release.ps1 also builds an uncompressed twin, only to search it for personal
; strings that compression would hide.
#ifdef Uncompressed
Compression=none
#else
Compression=lzma2
SolidCompression=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[Messages]
en.FinishedLabel=Islora is installed. You can also start it from the Start menu.
; The Turkish file is formal, and its ready page names the wrong button.
tr.ExitSetupMessage=Kurulum tamamlanmadı. Şimdi çıkarsan Islora kurulmayacak.%n%nKurulumu daha sonra yeniden çalıştırabilirsin.%n%nÇıkılsın mı?
tr.ReadyLabel1=Islora bilgisayarına kurulmaya hazır.
tr.ReadyLabel2b=Başlamak için Kur'a tıkla.
tr.PreparingDesc=Islora bilgisayarına kurulmaya hazırlanıyor.
tr.CannotContinue=Kurulum yapılamadı. Çıkmak için İptal'e tıkla.
tr.InstallingLabel=Islora bilgisayarına kuruluyor, lütfen bekle.
tr.FinishedHeadingLabel=Islora kuruldu
tr.FinishedLabel=Islora'yı Başlat menüsünden de açabilirsin.
tr.ClickFinish=Kurulumdan çıkmak için Bitti'ye tıkla.
tr.ConfirmUninstall=%1 bilgisayarından kaldırılsın mı?
tr.UninstallStatusLabel=%1 bilgisayarından kaldırılıyor, lütfen bekle.
tr.UninstalledAll=%1 bilgisayarından kaldırıldı.
tr.UninstalledMost=%1 kaldırıldı.%n%nBazı dosyalar kaldırılamadı. Bunları kendin silebilirsin.

[CustomMessages]
en.StillRunning=Islora is still running and did not close. Quit it from its icon in the notification area, then try again.
tr.StillRunning=Islora hâlâ çalışıyor ve kapanmadı. Bildirim alanındaki simgesinden çıkış yapıp yeniden dene.
en.NewerInstalled=Islora %1 is already installed, which is newer than this setup (%2). Nothing was changed.
tr.NewerInstalled=Islora %1 zaten kurulu ve bu kurulumdan (%2) daha yeni. Hiçbir şey değiştirilmedi.
en.OldCopyTitle=Your current copy
tr.OldCopyTitle=Şu anki kopyan
en.OldCopyDescription=You already use Islora without the installer.
tr.OldCopyDescription=Islora'yı zaten kurulumsuz kullanıyorsun.
en.OldCopyText=Your settings are kept. With the old file gone, you will not start the wrong copy by mistake. The ticked file goes to the Recycle Bin.
tr.OldCopyText=Ayarların korunur. Eski dosya kalkarsa yanlışlıkla onu açmazsın. İşaretli dosya Geri Dönüşüm Kutusu'na taşınır.
en.OldCopyKept=The old copy could not be moved to the Recycle Bin. You can delete it yourself:%n%n%1
tr.OldCopyKept=Eski kopya Geri Dönüşüm Kutusu'na taşınamadı. Kendin silebilirsin:%n%n%1
en.DeleteSettings=Delete your Islora settings too?%n%nThis includes the calendar address and the backups of the settings. Choose No to keep them for a later install.
tr.DeleteSettings=Islora ayarların da silinsin mi?%n%nTakvim adresin ve ayar yedekleri de silinir. İleride yeniden kurarsan ayarların kalsın istiyorsan Hayır'ı seç.

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "islora.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Islora"; Filename: "{app}\islora.exe"

[Run]
Filename: "{app}\islora.exe"; Description: "{cm:LaunchProgram,Islora}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\islora.exe"; Flags: nowait skipifnotsilent; Check: WasRunning

[UninstallDelete]
; What an update from inside the app may leave behind.
Type: files; Name: "{app}\islora.exe.old"
Type: files; Name: "{app}\islora.exe.new"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  ApprovedKey = 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{AE535796-F903-4877-8D05-D3931D46433F}_is1';
  IslandClass = 'IsloraWindow';
  InstanceMutex = 'Local\Islora';
  WM_CLOSE = $0010;
  { An update being put in place may hold the app for ten seconds. }
  CloseWaitMs = 15000;
  PROCESS_QUERY_LIMITED_INFORMATION = $1000;
  DRIVE_FIXED = 3;
  FO_DELETE = 3;
  { ALLOWUNDO, NOCONFIRMATION, SILENT, NOERRORUI and WANTNUKEWARNING: Windows
    asks before it deletes a file that the Recycle Bin does not take. }
  RecycleFlags = $4454;
  OPEN_EXISTING = 3;
  SHARE_ALL = 7;

type
  TFileOperation = record
    Wnd: HWND;
    Func: UINT;
    From: String;
    Target: String;
    Flags: Word;
    Aborted: BOOL;
    NameMappings: LongInt;
    ProgressTitle: String;
  end;

function GetWindowThreadProcessId(Wnd: HWND; var ProcessId: DWORD): DWORD;
  external 'GetWindowThreadProcessId@user32.dll stdcall setuponly';
function OpenProcess(Access: DWORD; Inherit: BOOL; ProcessId: DWORD): THandle;
  external 'OpenProcess@kernel32.dll stdcall setuponly';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall setuponly';
function QueryFullProcessImageName(Process: THandle; Flags: DWORD; Name: String; var Size: DWORD): BOOL;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall setuponly';
function CreateFile(Name: String; Access, Share: DWORD; Security: LongInt; Creation, Flags: DWORD; Template: LongInt): THandle;
  external 'CreateFileW@kernel32.dll stdcall setuponly';
function GetFinalPathNameByHandle(Handle: THandle; Path: String; Size, Flags: DWORD): DWORD;
  external 'GetFinalPathNameByHandleW@kernel32.dll stdcall setuponly';
function GetDriveType(Root: String): UINT;
  external 'GetDriveTypeW@kernel32.dll stdcall setuponly';
function SHFileOperation(var Operation: TFileOperation): Integer;
  external 'SHFileOperationW@shell32.dll stdcall setuponly';

var
  OldCopies: TStringList;
  OldCopyPage: TInputOptionWizardPage;
  RunningAtStart: Boolean;

function IsRunning: Boolean;
begin
  Result := (FindWindowByClassName(IslandClass) <> 0) or CheckForMutexes(InstanceMutex);
end;

{ Asks every running copy to close, as Quit does, and waits. Never ends a
  process: an update could be between its two renames. }
function StopIslora: Boolean;
var
  Waited: Integer;
  Island: HWND;
begin
  while IsRunning do begin
    Waited := 0;
    while IsRunning and (Waited < CloseWaitMs) do begin
      Island := FindWindowByClassName(IslandClass);
      if Island <> 0 then
        PostMessage(Island, WM_CLOSE, 0, 0);
      Sleep(200);
      Waited := Waited + 200;
    end;
    if IsRunning and
       (SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY) then
      break;
  end;
  Result := not IsRunning;
end;

{ The program in a command line like "C:\folder\islora.exe" --flag. }
function ProgramOf(Command: String): String;
var
  Rest: String;
begin
  Result := Trim(Command);
  if Copy(Result, 1, 1) = '"' then begin
    Rest := Copy(Result, 2, Length(Result));
    if Pos('"', Rest) > 0 then
      Result := Copy(Rest, 1, Pos('"', Rest) - 1)
    else
      Result := Rest;
  end;
end;

function StartsProgram(Path: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, RunKey, 'Islora', Command) and
    (CompareText(ProgramOf(Command), Path) = 0);
end;

function RunningProgram: String;
var
  Island: HWND;
  ProcessId, Size: DWORD;
  Process: THandle;
begin
  Result := '';
  Island := FindWindowByClassName(IslandClass);
  if Island = 0 then
    exit;
  ProcessId := 0;
  GetWindowThreadProcessId(Island, ProcessId);
  Process := OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, ProcessId);
  if Process = 0 then
    exit;
  Size := 1024;
  SetLength(Result, Size);
  if QueryFullProcessImageName(Process, 0, Result, Size) then
    SetLength(Result, Size)
  else
    Result := '';
  CloseHandle(Process);
end;

{ Where a file really is, past links and short names; empty if unknown. }
function FinalPath(Path: String): String;
var
  Handle: THandle;
  Size: DWORD;
begin
  Result := '';
  Handle := CreateFile(Path, 0, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
  { On a handle that could not be opened this gives 0, and so an empty path. }
  SetLength(Result, 1024);
  Size := GetFinalPathNameByHandle(Handle, Result, 1024, 0);
  CloseHandle(Handle);
  if Size < 1024 then
    SetLength(Result, Size)
  else
    Result := '';
end;

{ Unknown counts as the same, so that a file in doubt is left alone. }
function MayBeSameFile(Path, Other: String): Boolean;
var
  Real: String;
begin
  Real := FinalPath(Path);
  Result := (Real = '') or (CompareText(Real, FinalPath(Other)) = 0);
end;

{ Only a plain file on a local disk, where the Recycle Bin works. }
procedure AddOldCopy(Path: String);
var
  Index: Integer;
begin
  if (Path = '') or (CompareText(ExtractFileExt(Path), '.exe') <> 0) or not FileExists(Path) then
    exit;
  Path := ExpandFileName(Path);
  if MayBeSameFile(Path, AddBackslash(WizardDirValue) + 'islora.exe') then
    exit;
  if GetDriveType(AddBackslash(ExtractFileDrive(Path))) <> DRIVE_FIXED then
    exit;
  for Index := 0 to OldCopies.Count - 1 do
    if CompareText(OldCopies[Index], Path) = 0 then
      exit;
  OldCopies.Add(Path);
end;

{ The message to show if a newer version is installed, else empty. An app that
  updated itself is newer than the setup it came with. }
function NewerInstalled: String;
var
  Installed, Folder: String;
  InstalledVersion, ThisVersion: Int64;
begin
  Result := '';
  if RegQueryStringValue(HKCU, UninstallKey, 'DisplayVersion', Installed) and
     RegQueryStringValue(HKCU, UninstallKey, 'InstallLocation', Folder) and
     FileExists(AddBackslash(Folder) + 'islora.exe') and
     StrToVersion(Installed, InstalledVersion) and
     StrToVersion('{#AppVersion}', ThisVersion) and
     (ComparePackedVersion(InstalledVersion, ThisVersion) > 0) then
    Result := FmtMessage(CustomMessage('NewerInstalled'), [Installed, '{#AppVersion}']);
end;

function InitializeSetup: Boolean;
var
  Problem: String;
begin
  Problem := NewerInstalled;
  Result := Problem = '';
  if not Result then
    SuppressibleMsgBox(Problem, mbInformation, MB_OK, IDOK);
end;

procedure InitializeWizard;
var
  Command: String;
  Index: Integer;
begin
  RunningAtStart := FindWindowByClassName(IslandClass) <> 0;
  OldCopies := TStringList.Create;
  AddOldCopy(RunningProgram);
  if RegQueryStringValue(HKCU, RunKey, 'Islora', Command) then
    AddOldCopy(ProgramOf(Command));
  if OldCopies.Count = 0 then
    exit;
  OldCopyPage := CreateInputOptionPage(wpWelcome, CustomMessage('OldCopyTitle'),
    CustomMessage('OldCopyDescription'), CustomMessage('OldCopyText'), False, False);
  for Index := 0 to OldCopies.Count - 1 do begin
    OldCopyPage.Add(OldCopies[Index]);
    { Nobody sees the question in a silent run, so it has to be asked for. }
    OldCopyPage.Values[Index] := not WizardSilent or (ExpandConstant('{param:MOVEOLDCOPY|0}') = '1');
  end;
end;

function WasRunning: Boolean;
begin
  Result := RunningAtStart;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  { The app may have updated itself since the setup was opened. }
  Result := NewerInstalled;
  if (Result = '') and not StopIslora then
    Result := CustomMessage('StillRunning');
end;

{ Whether the kept settings say that Islora starts with Windows. }
function SettingsWantAutostart: Boolean;
var
  Lines: TArrayOfString;
  Index, Equals: Integer;
  Value: String;
begin
  Result := False;
  { The app brings the backup back when the main file is missing. }
  if not LoadStringsFromFile(ExpandConstant('{userappdata}\Islora\config.toml'), Lines) and
     not LoadStringsFromFile(ExpandConstant('{userappdata}\Islora\config.toml.bak'), Lines) then
    exit;
  for Index := 0 to GetArrayLength(Lines) - 1 do begin
    Equals := Pos('=', Lines[Index]);
    if (Equals > 0) and (Trim(Copy(Lines[Index], 1, Equals - 1)) = 'autostart') then begin
      Value := Copy(Lines[Index], Equals + 1, Length(Lines[Index]));
      if Pos('#', Value) > 0 then
        Value := Copy(Value, 1, Pos('#', Value) - 1);
      Result := RemoveQuotes(Trim(Value)) = 'on';
      exit;
    end;
  end;
end;

{ A new user gets the entry from the app on its first start. Here it only
  moves from an older copy, or comes back after an uninstall. False if it
  still points elsewhere. }
function PointAutostartHere: Boolean;
begin
  Result := True;
  if RegValueExists(HKCU, RunKey, 'Islora') or SettingsWantAutostart then begin
    RegWriteStringValue(HKCU, RunKey, 'Islora', '"' + ExpandConstant('{app}\islora.exe') + '"');
    Result := StartsProgram(ExpandConstant('{app}\islora.exe'));
  end;
end;

function MoveToRecycleBin(Path: String): Boolean;
var
  Operation: TFileOperation;
begin
  Operation.Wnd := 0;
  Operation.Func := FO_DELETE;
  { The list of files ends with an empty one. }
  Operation.From := Path + #0#0;
  Operation.Target := #0;
  Operation.Flags := RecycleFlags;
  Operation.Aborted := False;
  Operation.NameMappings := 0;
  Operation.ProgressTitle := '';
  Result := (SHFileOperation(Operation) = 0) and not FileExists(Path);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Index: Integer;
  Moved: Boolean;
begin
  if CurStep <> ssPostInstall then
    exit;
  Moved := PointAutostartHere;
  if not Moved then
    Log('The startup entry could not be written, so an old copy stays.');
  for Index := 0 to OldCopies.Count - 1 do
    if OldCopyPage.Values[Index] and
       (not Moved or MayBeSameFile(OldCopies[Index], ExpandConstant('{app}\islora.exe')) or
        not MoveToRecycleBin(OldCopies[Index])) then
      SuppressibleMsgBox(FmtMessage(CustomMessage('OldCopyKept'), [OldCopies[Index]]),
        mbInformation, MB_OK, IDOK);
end;

function HasParameter(Name: String): Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if CompareText(ParamStr(Index), Name) = 0 then
      Result := True;
end;

{ Only the app's own files: people may keep others, even an exe, beside them. }
procedure DeleteSettingsFiles;
var
  Roaming, Local: String;
begin
  Roaming := ExpandConstant('{userappdata}\Islora');
  Local := ExpandConstant('{localappdata}\Islora');
  DelTree(Roaming + '\config.*', False, True, False);
  DeleteFile(Local + '\settings_window.txt');
  DeleteFile(Local + '\crash.log');
  RemoveDir(Roaming);
  RemoveDir(Local);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DeleteSettings: Boolean;
begin
  if CurUninstallStep = usUninstall then begin
    if not StopIslora then
      Abort;
    { An entry for another copy is not ours to remove. }
    if StartsProgram(ExpandConstant('{app}\islora.exe')) then
      RegDeleteValue(HKCU, RunKey, 'Islora');
  end
  else if CurUninstallStep = usPostUninstall then begin
    if UninstallSilent then
      DeleteSettings := HasParameter('/DELETESETTINGS')
    else
      DeleteSettings := MsgBox(CustomMessage('DeleteSettings'), mbConfirmation,
        MB_YESNO or MB_DEFBUTTON2) = IDYES;
    if DeleteSettings then begin
      DeleteSettingsFiles;
      { Whether Task Manager lets the entry start; kept with the settings. }
      if not RegValueExists(HKCU, RunKey, 'Islora') then
        RegDeleteValue(HKCU, ApprovedKey, 'Islora');
    end;
  end;
end;
