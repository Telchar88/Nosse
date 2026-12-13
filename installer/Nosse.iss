; Instalator Nosse 2 (Nosse + Nosse Foto) — Inno Setup 6. Wzorowany na instalatorze wersji 1.
;
; JĘZYKI: instalator wybiera język systemu (a gdy go nie ma — angielski, pierwszy na liście [Languages]) i pyta tylko wtedy,
; gdy nie potrafi zdecydować. Nowy język = (1) wiersz w [Languages] z plikiem .isl z Inno Setup (compiler:Languages\*.isl),
; (2) wiersze <kod>.<Nazwa>=... w [CustomMessages] (skopiuj blok "en." i przetłumacz). Kody takie same jak w locales/.
;
; DLACZEGO INNO SETUP: w wersji 1 własny instalator (pobierał i uruchamiał programy) Bitdefender uznał za „dropper”.
; Inno Setup to standardowy instalator; programy są ZAPAKOWANE W ŚRODKU, z internetu idzie najwyżej WebView2 od Microsoftu
; (podpisany przez Microsoft, zwykle już jest w Windows 10/11). Bez podpisu cyfrowego SmartScreen ostrzeże przy uruchomieniu.
; SQL Server NIE jest potrzebny (Nosse 2 ma bazę w pliku SQLite).
;
; UKŁAD po instalacji = układ wymagany przez aktualizacje (crate nosse-update, layout.rs):
;   %LOCALAPPDATA%\Programs\Nosse\Nosse.exe, NosseFoto.exe   (ten sam program startowy pod dwiema nazwami)
;   %LOCALAPPDATA%\Programs\Nosse\stan.txt
;   %LOCALAPPDATA%\Programs\Nosse\wersje\<wersja>\           (nosse-app.exe, nosse-photo-app.exe, nosse-launcher.exe, models\, wersja.txt)
; Danych (baza, zdjęcia, dokumenty, ustawienia) TU NIE MA — leżą w %APPDATA%\pl.nosse.app (albo tam, gdzie wskaże użytkownik)
; i deinstalacja ich nie rusza. Wersja 1 (Aplikacja Genealogiczna) ma osobny katalog i osobny wpis — nie jest ruszana.
;
; Budowanie: `nosse-publish instalator` (w katalogu projektu, po `cargo build --release ...`) — przygotowuje
; dystrybucja\build\<wersja>\ i uruchamia ISCC z /DAppVer=<wersja>.

#ifndef AppVer
  #define AppVer "0.0.0"
#endif
#define DistDir "..\dystrybucja"
#define Build DistDir + "\build\" + AppVer

[Setup]
AppId={{B7C3E1A9-4F2D-4C8B-9E6A-3D5F1A7C2E84}
AppName=Nosse
AppVersion={#AppVer}
AppVerName=Nosse {#AppVer}
AppPublisher=Telchar88
AppPublisherURL=https://github.com/Telchar88/Nosse
DefaultDirName={localappdata}\Programs\Nosse
DisableDirPage=yes
DisableProgramGroupPage=yes
; tylko dla bieżącego użytkownika, bez uprawnień administratora
PrivilegesRequired=lowest
OutputDir={#DistDir}
OutputBaseFilename=Instalator_Nosse_{#AppVer}
SetupIconFile=..\crates\nosse-app\icons\icon.ico
UninstallDisplayIcon={app}\nosse.ico
UninstallDisplayName=Nosse
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#AppVer}
VersionInfoDescription=Nosse installer

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.TaskDesktop=Create desktop shortcuts
en.RunNosse=Start Nosse
en.DownloadTitle=Downloading components
en.DownloadDesc=Downloading Microsoft WebView2…
en.ReadyPrograms=Programs: Nosse and Nosse Foto %1
en.ReadyFolder=Folder: %1
en.ReadyWebView2=Microsoft WebView2 (it displays the program's windows) will be installed as well.
en.ReadyData=Your data (database, photos, documents) is not in the program folder and the installation does not change it.
en.WebView2Failed=WebView2 could not be downloaded: %1
en.WebView2FailedHint=The program may not start — install "Microsoft Edge WebView2 Runtime" from Microsoft's website.
en.WebView2Installing=Installing Microsoft WebView2…
pl.TaskDesktop=Utwórz skróty na pulpicie
pl.RunNosse=Uruchom Nosse
pl.DownloadTitle=Pobieranie składników
pl.DownloadDesc=Pobieranie Microsoft WebView2…
pl.ReadyPrograms=Programy: Nosse i Nosse Foto %1
pl.ReadyFolder=Katalog: %1
pl.ReadyWebView2=Zostanie doinstalowany Microsoft WebView2 (wyświetlanie okien programu).
pl.ReadyData=Twoje dane (baza, zdjęcia, dokumenty) nie są w katalogu programu i instalacja ich nie zmienia.
pl.WebView2Failed=Nie udało się pobrać WebView2: %1
pl.WebView2FailedHint=Program może nie wystartować — zainstaluj „Microsoft Edge WebView2 Runtime” ze strony Microsoftu.
pl.WebView2Installing=Instalacja Microsoft WebView2…
de.TaskDesktop=Verknüpfungen auf dem Desktop erstellen
de.RunNosse=Nosse starten
de.DownloadTitle=Komponenten werden heruntergeladen
de.DownloadDesc=Microsoft WebView2 wird heruntergeladen…
de.ReadyPrograms=Programme: Nosse und Nosse Foto %1
de.ReadyFolder=Ordner: %1
de.ReadyWebView2=Microsoft WebView2 (es zeigt die Fenster des Programms an) wird ebenfalls installiert.
de.ReadyData=Ihre Daten (Datenbank, Fotos, Dokumente) liegen nicht im Programmordner und werden durch die Installation nicht verändert.
de.WebView2Failed=WebView2 konnte nicht heruntergeladen werden: %1
de.WebView2FailedHint=Das Programm startet möglicherweise nicht – installieren Sie die „Microsoft Edge WebView2 Runtime“ von der Website von Microsoft.
de.WebView2Installing=Microsoft WebView2 wird installiert…

[Tasks]
Name: "pulpit"; Description: "{cm:TaskDesktop}"

[Files]
Source: "{#Build}\nosse-launcher.exe"; DestDir: "{app}"; DestName: "Nosse.exe"; Flags: ignoreversion
Source: "{#Build}\nosse-launcher.exe"; DestDir: "{app}"; DestName: "NosseFoto.exe"; Flags: ignoreversion
Source: "{#Build}\*"; DestDir: "{app}\wersje\{#AppVer}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\crates\nosse-app\icons\icon.ico"; DestDir: "{app}"; DestName: "nosse.ico"; Flags: ignoreversion
Source: "..\crates\nosse-photo-app\icons\icon.ico"; DestDir: "{app}"; DestName: "nosse-foto.ico"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Nosse"; Filename: "{app}\Nosse.exe"; IconFilename: "{app}\nosse.ico"
Name: "{autoprograms}\Nosse Foto"; Filename: "{app}\NosseFoto.exe"; IconFilename: "{app}\nosse-foto.ico"
Name: "{autodesktop}\Nosse"; Filename: "{app}\Nosse.exe"; IconFilename: "{app}\nosse.ico"; Tasks: pulpit
Name: "{autodesktop}\Nosse Foto"; Filename: "{app}\NosseFoto.exe"; IconFilename: "{app}\nosse-foto.ico"; Tasks: pulpit

[Run]
Filename: "{app}\Nosse.exe"; Description: "{cm:RunNosse}"; Flags: postinstall nowait skipifsilent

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
  DownloadPage := CreateDownloadPage(CustomMessage('DownloadTitle'), CustomMessage('DownloadDesc'), nil);
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := FmtMessage(CustomMessage('ReadyPrograms'), ['{#AppVer}']) + NewLine + FmtMessage(CustomMessage('ReadyFolder'), [ExpandConstant('{app}')]) + NewLine;
  if MemoTasksInfo <> '' then Result := Result + NewLine + MemoTasksInfo + NewLine;
  if not WebView2Installed() then
    Result := Result + NewLine + CustomMessage('ReadyWebView2') + NewLine;
  Result := Result + NewLine + CustomMessage('ReadyData');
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
          SuppressibleMsgBox(FmtMessage(CustomMessage('WebView2Failed'), [GetExceptionMessage]) + #13#10 +
            CustomMessage('WebView2FailedHint'), mbError, MB_OK, IDOK);
      end;
    finally
      DownloadPage.Hide;
    end;
  end;
end;

{ stan.txt — format wspólny z programem startowym i aplikacją (nosse-update/src/state.rs) }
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
      WizardForm.StatusLabel.Caption := CustomMessage('WebView2Installing');
      { ShellExec (nie Exec): gdyby pakiet wymagał administratora, Windows zapyta zamiast odmówić kodem 740 }
      ShellExec('open', ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, Rc);
    end;
  end;
end;
