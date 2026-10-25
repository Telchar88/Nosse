; Instalator Genei 2 (Genea + Genea Foto) — Inno Setup 6. Wzorowany na instalatorze wersji 1.
;
; DLACZEGO INNO SETUP: w wersji 1 własny instalator (pobierał i uruchamiał programy) Bitdefender uznał za „dropper”.
; Inno Setup to standardowy instalator; programy są ZAPAKOWANE W ŚRODKU, z internetu idzie najwyżej WebView2 od Microsoftu
; (podpisany przez Microsoft, zwykle już jest w Windows 10/11). Bez podpisu cyfrowego SmartScreen ostrzeże przy uruchomieniu.
; SQL Server NIE jest potrzebny (Genea 2 ma bazę w pliku SQLite).
;
; UKŁAD po instalacji = układ wymagany przez aktualizacje (crate genea-update, layout.rs):
;   %LOCALAPPDATA%\Programs\Genea\Genea.exe, GeneaFoto.exe   (ten sam program startowy pod dwiema nazwami)
;   %LOCALAPPDATA%\Programs\Genea\stan.txt
;   %LOCALAPPDATA%\Programs\Genea\wersje\<wersja>\           (genea-app.exe, genea-photo-app.exe, genea-launcher.exe, models\, wersja.txt)
; Danych (baza, zdjęcia, dokumenty, ustawienia) TU NIE MA — leżą w %APPDATA%\pl.genea.app (albo tam, gdzie wskaże użytkownik)
; i deinstalacja ich nie rusza. Wersja 1 (Aplikacja Genealogiczna) ma osobny katalog i osobny wpis — nie jest ruszana.
;
; Budowanie: `genea-publish instalator` (w katalogu projektu, po `cargo build --release ...`) — przygotowuje
; dystrybucja\build\<wersja>\ i uruchamia ISCC z /DAppVer=<wersja>.

#ifndef AppVer
  #define AppVer "0.0.0"
#endif
#define DistDir "..\dystrybucja"
#define Build DistDir + "\build\" + AppVer

[Setup]
AppId={{5E2A7C41-9D3B-4F6E-8A1C-2B7D9E4F0A13}
AppName=Genea
AppVersion={#AppVer}
AppVerName=Genea {#AppVer}
AppPublisher=Telchar88
AppPublisherURL=https://github.com/Telchar88/AplikacjaGenealogiczna
DefaultDirName={localappdata}\Programs\Genea
DisableDirPage=yes
DisableProgramGroupPage=yes
; tylko dla bieżącego użytkownika, bez uprawnień administratora
PrivilegesRequired=lowest
OutputDir={#DistDir}
OutputBaseFilename=Instalator_Genea_{#AppVer}
SetupIconFile=..\crates\genea-app\icons\icon.ico
UninstallDisplayIcon={app}\genea.ico
UninstallDisplayName=Genea
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#AppVer}
VersionInfoDescription=Instalator programu Genea

[Languages]
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[Tasks]
Name: "pulpit"; Description: "Utwórz skróty na pulpicie"

[Files]
Source: "{#Build}\genea-launcher.exe"; DestDir: "{app}"; DestName: "Genea.exe"; Flags: ignoreversion
Source: "{#Build}\genea-launcher.exe"; DestDir: "{app}"; DestName: "GeneaFoto.exe"; Flags: ignoreversion
Source: "{#Build}\*"; DestDir: "{app}\wersje\{#AppVer}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\crates\genea-app\icons\icon.ico"; DestDir: "{app}"; DestName: "genea.ico"; Flags: ignoreversion
Source: "..\crates\genea-photo-app\icons\icon.ico"; DestDir: "{app}"; DestName: "genea-foto.ico"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Genea"; Filename: "{app}\Genea.exe"; IconFilename: "{app}\genea.ico"
Name: "{autoprograms}\Genea Foto"; Filename: "{app}\GeneaFoto.exe"; IconFilename: "{app}\genea-foto.ico"
Name: "{autodesktop}\Genea"; Filename: "{app}\Genea.exe"; IconFilename: "{app}\genea.ico"; Tasks: pulpit
Name: "{autodesktop}\Genea Foto"; Filename: "{app}\GeneaFoto.exe"; IconFilename: "{app}\genea-foto.ico"; Tasks: pulpit

[Run]
Filename: "{app}\Genea.exe"; Description: "Uruchom Geneę"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
; wersje doinstalowane przez aktualizacje, pobrane paczki i plik stanu — Inno ich „nie zna”, więc usuwamy jawnie.
; WYŁĄCZNIE katalog programu: dane leżą gdzie indziej i zostają.
Type: filesandordirs; Name: "{app}\wersje"
Type: filesandordirs; Name: "{app}\pobrane"
Type: files; Name: "{app}\stan.txt"
Type: files; Name: "{app}\stan.txt.tmp"

[Code]
var
  DownloadPage: TDownloadWizardPage;
  WebView2Downloaded: Boolean;

function WebView2Installed(): Boolean;
var
  V, Key: String;
begin
  Key := 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result :=
    (RegQueryStringValue(HKLM64, 'SOFTWARE\WOW6432Node\' + Key, 'pv', V) and (V <> '') and (V <> '0.0.0.0')) or
    (RegQueryStringValue(HKLM64, 'SOFTWARE\' + Key, 'pv', V) and (V <> '') and (V <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'SOFTWARE\' + Key, 'pv', V) and (V <> '') and (V <> '0.0.0.0'));
end;

procedure InitializeWizard;
begin
  DownloadPage := CreateDownloadPage('Pobieranie składników', 'Pobieranie Microsoft WebView2…', nil);
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := 'Programy: Genea i Genea Foto {#AppVer}' + NewLine + 'Katalog: ' + ExpandConstant('{app}') + NewLine;
  if MemoTasksInfo <> '' then Result := Result + NewLine + MemoTasksInfo + NewLine;
  if not WebView2Installed() then
    Result := Result + NewLine + 'Zostanie doinstalowany Microsoft WebView2 (wyświetlanie okien programu).' + NewLine;
  Result := Result + NewLine + 'Twoje dane (baza, zdjęcia, dokumenty) nie są w katalogu programu i instalacja ich nie zmienia.';
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpReady) and (not WebView2Installed()) then
  begin
    DownloadPage.Clear;
    DownloadPage.Add('https://go.microsoft.com/fwlink/p/?LinkId=2124703', 'MicrosoftEdgeWebview2Setup.exe', '');
    DownloadPage.Show;
    try
      try
        DownloadPage.Download;
        WebView2Downloaded := True;
      except
        if DownloadPage.AbortedByUser then
          Result := False
        else
          SuppressibleMsgBox('Nie udało się pobrać WebView2: ' + GetExceptionMessage + #13#10 +
            'Program może nie wystartować — zainstaluj „Microsoft Edge WebView2 Runtime” ze strony Microsoftu.', mbError, MB_OK, IDOK);
      end;
    finally
      DownloadPage.Hide;
    end;
  end;
end;

{ stan.txt — format wspólny z programem startowym i aplikacją (genea-update/src/state.rs) }
procedure WriteState(Root, Ver: String);
var
  Lines: TArrayOfString;
  Cur, Prev, Rej, S: String;
  I: Integer;
begin
  Cur := ''; Prev := ''; Rej := '';
  if LoadStringsFromFile(Root + '\stan.txt', Lines) then
    for I := 0 to GetArrayLength(Lines) - 1 do
    begin
      S := Lines[I];
      if Pos('current=', S) = 1 then Cur := Copy(S, 9, 999)
      else if Pos('previous=', S) = 1 then Prev := Copy(S, 10, 999)
      else if Pos('rejected=', S) = 1 then Rej := Copy(S, 10, 999);
    end;
  { przy instalacji nowszej wersji na starszą — poprzednia zostaje do ewentualnego powrotu }
  if (Cur <> '') and (Cur <> Ver) and DirExists(Root + '\wersje\' + Cur) then
    Prev := Cur
  else if Cur <> Ver then
    Prev := '';
  { confirmed=0 — program potwierdzi start po otwarciu głównego okna }
  SaveStringToFile(Root + '\stan.txt',
    'current=' + Ver + #13#10 + 'previous=' + Prev + #13#10 + 'pending=' + #13#10 +
    'confirmed=0' + #13#10 + 'attempts=0' + #13#10 + 'rejected=' + Rej + #13#10, False);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Rc: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    WriteState(ExpandConstant('{app}'), '{#AppVer}');
    if WebView2Downloaded then
    begin
      WizardForm.StatusLabel.Caption := 'Instalacja Microsoft WebView2…';
      { ShellExec (nie Exec): gdyby pakiet wymagał administratora, Windows zapyta zamiast odmówić kodem 740 (v1, pkt 80) }
      ShellExec('open', ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Rc);
    end;
  end;
end;
