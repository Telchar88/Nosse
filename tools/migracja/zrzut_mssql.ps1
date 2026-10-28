# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The authors of this project
# Zrzut danych z bazy MSSQL aplikacji Windows (C#) do plikow JSON. TYLKO ODCZYT.
#
# Skrypt wykonuje wylacznie polecenia SELECT (jedno na tabele) i NICZEGO nie zapisuje w bazie.
# Polaczenie ma ApplicationIntent=ReadOnly. Wynik: jeden plik <Tabela>.json na tabele
# + _meta.json (liczby wierszy, czas, serwer). Dane osobowe - NIE wrzucac do repozytorium.
#
# Uzycie:  .\zrzut_mssql.ps1 -Out C:\migracja\zrzut
param(
    [string]$Server = ".\SQLEXPRESS",
    [string]$Database = "GenealogyDB",
    [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = "Stop"
$cs = "Server=$Server;Database=$Database;Trusted_Connection=True;TrustServerCertificate=True;ApplicationIntent=ReadOnly;Application Name=Genea-migracja-odczyt"
$conn = New-Object System.Data.SqlClient.SqlConnection $cs
$conn.Open()
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Invoke-Select([string]$sql) {
    $cmd = $conn.CreateCommand()
    $cmd.CommandText = $sql
    $cmd.CommandTimeout = 300
    $r = $cmd.ExecuteReader()
    $rows = New-Object System.Collections.ArrayList
    while ($r.Read()) {
        $o = [ordered]@{}
        for ($i = 0; $i -lt $r.FieldCount; $i++) {
            $v = $r.GetValue($i)
            if ($v -is [DBNull]) { $v = $null }
            elseif ($v -is [byte[]]) { $v = [Convert]::ToBase64String($v) }
            elseif ($v -is [datetime]) { $v = $v.ToString("o") }
            elseif ($v -is [single]) { $v = $v.ToString("R", [Globalization.CultureInfo]::InvariantCulture) }
            elseif ($v -is [double]) { $v = $v.ToString("R", [Globalization.CultureInfo]::InvariantCulture) }
            elseif ($v -is [decimal]) { $v = $v.ToString([Globalization.CultureInfo]::InvariantCulture) }
            $o[$r.GetName($i)] = $v
        }
        [void]$rows.Add([pscustomobject]$o)
    }
    $r.Close()
    return ,$rows
}

$tableRows = Invoke-Select "SELECT name FROM sys.tables ORDER BY name"
$tables = @(); foreach ($x in $tableRows) { $tables += [string]$x.name }
$meta = [ordered]@{ created = (Get-Date).ToString("o"); server = $Server; database = $Database; tables = [ordered]@{} }
foreach ($t in $tables) {
    $rows = Invoke-Select "SELECT * FROM [$t]"
    $json = ConvertTo-Json -InputObject ($rows.ToArray()) -Depth 4; if ($rows.Count -eq 0) { $json = "[]" }
    [IO.File]::WriteAllText((Join-Path $Out "$t.json"), $json, $utf8)
    $meta.tables[$t] = $rows.Count
    "{0,-22} {1,6}" -f $t, $rows.Count
}
[IO.File]::WriteAllText((Join-Path $Out "_meta.json"), (ConvertTo-Json -InputObject $meta -Depth 4), $utf8)
$conn.Close()
"Gotowe: $Out"
