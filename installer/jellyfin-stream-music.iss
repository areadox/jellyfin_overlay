; Inno-Setup-Skript für Jellyfin Stream Music
; Wird von GitHub Actions gebaut:  iscc /DMyAppVersion=0.0.9 installer\jellyfin-stream-music.iss
; Erwartet das Programm unter target\release\jellyfin_overlay.exe, Ergebnis in dist\.
;
; Installation pro Benutzer (keine Admin-Rechte nötig) nach %LOCALAPPDATA%\Programs\Jellyfin Stream Music.
; Dort liegt auch config.toml, genau wie bei der einzelnen Datei ohne Installation.

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#define MyAppName "Jellyfin Stream Music"
#define MyAppExe "jellyfin_overlay.exe"
#define MyAppUrl "https://github.com/areadox/jellyfin_overlay"

[Setup]
; Nie ändern: daran erkennt Windows eine vorhandene Installation
AppId={{5D0B7E64-2C8F-4B7A-9A53-C1E4F7D2B986}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
VersionInfoVersion={#MyAppVersion}
AppPublisher=Areadox
AppPublisherURL={#MyAppUrl}
AppSupportURL={#MyAppUrl}/issues
AppUpdatesURL={#MyAppUrl}/releases
SourceDir=..
DefaultDirName={localappdata}\Programs\{#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=dist
OutputBaseFilename=Jellyfin-Stream-Music-Setup
SetupIconFile=assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExe}
UninstallDisplayName={#MyAppName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=auto
; Das laufende Programm beendet der Code unten, auch wenn es aus einem anderen Ordner läuft
CloseApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
german.DesktopIcon=Verknüpfung auf dem Desktop anlegen
english.DesktopIcon=Create a desktop shortcut
german.ExtraIcons=Zusätzliche Verknüpfungen:
english.ExtraIcons=Additional shortcuts:
german.Autostart=Mit Windows starten
english.Autostart=Start with Windows
german.StartGroup=Start:
english.StartGroup=Startup:
german.LaunchNow={#MyAppName} jetzt starten
english.LaunchNow=Launch {#MyAppName} now
german.ImportTitle=Einstellungen übernehmen
english.ImportTitle=Import settings
german.ImportSub=Hast du {#MyAppName} bisher ohne Installation genutzt?
english.ImportSub=Have you been using {#MyAppName} without installing it?
german.ImportFound=Die Einstellungen der bisherigen Version wurden gefunden. Sie werden samt Anmeldungen übernommen. Möchtest du neu anfangen, leere das Feld.
english.ImportFound=The settings of your previous version were found. They will be imported including your sign-ins. To start fresh, clear the field.
german.ImportNone=Wähle dann die Datei config.toml aus dem bisherigen Ordner, um Einstellungen und Anmeldungen zu übernehmen. Sonst lass das Feld leer.
english.ImportNone=If so, choose the file config.toml from its folder to import settings and sign-ins. Otherwise leave the field empty.
german.ImportFile=Bisherige config.toml:
english.ImportFile=Previous config.toml:
german.ImportBad=Diese Datei enthält keine Einstellungen von {#MyAppName}.
english.ImportBad=This file does not contain settings of {#MyAppName}.
german.ImportFailed=Die Einstellungen konnten nicht übernommen werden. Kopiere die Datei selbst in den Programmordner:
english.ImportFailed=The settings could not be imported. Please copy the file to the program folder yourself:
german.StillRunning={#MyAppName} läuft noch und ließ sich nicht beenden. Beende es über das Symbol neben der Uhr und versuche es noch einmal.
english.StillRunning={#MyAppName} is still running and could not be closed. Quit it using the icon next to the clock and try again.
german.DeleteSettings=Sollen auch die Einstellungen und gespeicherten Anmeldungen gelöscht werden?
english.DeleteSettings=Do you also want to delete the settings and saved sign-ins?

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIcon}"; GroupDescription: "{cm:ExtraIcons}"
Name: "autostart"; Description: "{cm:Autostart}"; GroupDescription: "{cm:StartGroup}"; Flags: unchecked

[Files]
Source: "target\release\{#MyAppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"
Name: "{userdesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: """{app}\{#MyAppExe}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExe}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\nowplaying.txt"

[Code]
var
  ImportPage: TInputFileWizardPage;

// Laufende Programme, auch die einzelne Datei („jellyfin_overlay-windows-x64 (1).exe“).
// Liefert die Anzahl; Path ist der Pfad des ersten. Prozesse anderer Benutzer haben keinen lesbaren Pfad und zählen nicht.
function RunningPrograms(const OnlyDir: String; Kill: Boolean; var Path: String): Integer;
var
  Locator, Service, Rows, Row: Variant;
  I: Integer;
  Exe: String;
begin
  Result := 0;
  Path := '';
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    Rows := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name LIKE ''jellyfin[_]overlay%.exe''');
    for I := 0 to Rows.Count - 1 do
    begin
      Row := Rows.ItemIndex(I);
      if VarIsNull(Row.ExecutablePath) then
        Continue;
      Exe := Row.ExecutablePath;
      if (OnlyDir <> '') and (CompareText(ExtractFileDir(Exe), OnlyDir) <> 0) then
        Continue;
      Result := Result + 1;
      if Path = '' then
        Path := Exe;
      if Kill then
        Row.Terminate();
    end;
  except
    Log('Prozesse nicht lesbar: ' + GetExceptionMessage);
  end;
end;

// Beendet das Programm (es speichert jede Änderung sofort) und wartet, bis es weg ist.
function StopPrograms(const OnlyDir: String): Boolean;
var
  I: Integer;
  Path: String;
begin
  for I := 1 to 20 do
  begin
    if RunningPrograms(OnlyDir, True, Path) = 0 then
    begin
      Result := True;
      Exit;
    end;
    Sleep(250);
  end;
  Result := False;
end;

function IsOurConfig(const FileName: String): Boolean;
var
  Text: AnsiString;
begin
  Result := LoadStringFromFile(FileName, Text) and ((Pos('[jellyfin]', String(Text)) > 0) or (Pos('jellyfin_url', String(Text)) > 0));
end;

// config.toml neben einer jellyfin_overlay*.exe, im Ordner selbst oder eine Ebene darunter
function FindConfig(const Dir: String; Deeper: Boolean): String;
var
  R: TFindRec;
begin
  Result := '';
  if FindFirst(Dir + '\jellyfin_overlay*.exe', R) then
  begin
    FindClose(R);
    if IsOurConfig(Dir + '\config.toml') then
      Result := Dir + '\config.toml';
  end;
  if (Result = '') and Deeper and FindFirst(Dir + '\*', R) then
  try
    repeat
      if (R.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0) and (R.Name <> '.') and (R.Name <> '..') then
        Result := FindConfig(Dir + '\' + R.Name, False);
    until (Result <> '') or not FindNext(R);
  finally
    FindClose(R);
  end;
end;

function PreviousConfig: String;
var
  Path: String;
begin
  Result := '';
  if RunningPrograms('', False, Path) > 0 then
    if IsOurConfig(ExtractFilePath(Path) + 'config.toml') then
      Result := ExtractFilePath(Path) + 'config.toml';
  if Result = '' then
    Result := FindConfig(ExpandConstant('{userdesktop}'), True);
  if Result = '' then
    Result := FindConfig(GetEnv('USERPROFILE') + '\Downloads', True);
  if Result = '' then
    Result := FindConfig(ExpandConstant('{userdocs}'), True);
end;

// Autostart-Verknüpfungen auf das Programm: beim Installieren auf den neuen Ort umstellen (oder entfernen,
// wenn der Autostart des Installers gewählt ist), beim Deinstallieren entfernen. Sonst startet die alte Datei weiter.
procedure UpdateStartupLinks(Remove: Boolean);
var
  Shell, Link: Variant;
  R: TFindRec;
  Dir, Target, App: String;
begin
  Dir := ExpandConstant('{userstartup}');
  App := ExpandConstant('{app}');
  if FindFirst(Dir + '\*.lnk', R) then
  try
    Shell := CreateOleObject('WScript.Shell');
    repeat
      Link := Shell.CreateShortcut(Dir + '\' + R.Name);
      Target := Link.TargetPath;
      if (Pos('jellyfin_overlay', Lowercase(ExtractFileName(Target))) = 1)
        and (not IsUninstaller or (CompareText(ExtractFileDir(Target), App) = 0)) then
      begin
        if Remove then
          DeleteFile(Dir + '\' + R.Name)
        else
        begin
          Link.TargetPath := App + '\{#MyAppExe}';
          Link.WorkingDirectory := App;
          Link.IconLocation := App + '\{#MyAppExe},0';
          Link.Save();
        end;
      end;
    until not FindNext(R);
  except
    Log('Autostart nicht angepasst: ' + GetExceptionMessage);
  finally
    FindClose(R);
  end;
end;

procedure InitializeWizard;
var
  Found, Hint: String;
begin
  Found := PreviousConfig;
  if Found <> '' then
    Hint := CustomMessage('ImportFound')
  else
    Hint := CustomMessage('ImportNone');
  ImportPage := CreateInputFilePage(wpSelectDir, CustomMessage('ImportTitle'), CustomMessage('ImportSub'), Hint);
  ImportPage.Add(CustomMessage('ImportFile'), 'config.toml|*.toml', '.toml');
  ImportPage.Values[0] := Found;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = ImportPage.ID) and FileExists(ExpandConstant('{app}\config.toml'));
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = ImportPage.ID) and (Trim(ImportPage.Values[0]) <> '') and not IsOurConfig(Trim(ImportPage.Values[0])) then
  begin
    SuppressibleMsgBox(CustomMessage('ImportBad'), mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not StopPrograms('') then
    Result := CustomMessage('StillRunning');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Source, Target: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  Source := Trim(ImportPage.Values[0]);
  Target := ExpandConstant('{app}\config.toml');
  if (Source <> '') and not FileExists(Target) then
    if not CopyFile(Source, Target, True) then
      SuppressibleMsgBox(CustomMessage('ImportFailed') + #13#10#13#10 + Source + #13#10 + Target, mbError, MB_OK, IDOK);
  UpdateStartupLinks(WizardIsTaskSelected('autostart'));
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  if not StopPrograms(ExpandConstant('{app}')) then
  begin
    SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Config: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  UpdateStartupLinks(True);
  Config := ExpandConstant('{app}\config.toml');
  if FileExists(Config) then
    if SuppressibleMsgBox(CustomMessage('DeleteSettings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DeleteFile(Config);
end;
