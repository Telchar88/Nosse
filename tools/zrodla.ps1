# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The authors of this project
#
# Pakuje źródła do jednego archiwum .tar.gz, które rozpakowuje się na Linuksie (lub gdziekolwiek) i buduje poleceniem
#   bash tools/linux/build.sh
# Archiwum zawiera WYŁĄCZNIE pliki śledzone przez git (ostatni commit): bez katalogu target, bez wydań, bez danych.
# Z opcją -ZModelem dokłada model SFace (38 MB), żeby Linuks nie musiał go pobierać z internetu.
#
#   powershell -ExecutionPolicy Bypass -File tools\zrodla.ps1 [-ZModelem] [-Wyjscie C:\gdzie\zapisac]

param(
    [switch]$ZModelem,
    [string]$Wyjscie = ""
)
$ErrorActionPreference = "Stop"
# tar z Windowsa (bsdtar) - jawnie, bo w PATH bywa inny tar (np. z Git Bash), który nie rozumie ścieżek z dyskiem
$tarExe = Join-Path $env:SystemRoot "System32\tar.exe"
if (-not (Test-Path $tarExe)) { $tarExe = "tar" }
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$wersja = (Select-String -Path "Cargo.toml" -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $wersja) { throw "Nie umiem odczytać wersji z Cargo.toml." }
if (-not $Wyjscie) { $Wyjscie = Join-Path $root "dystrybucja" }
New-Item -ItemType Directory -Force -Path $Wyjscie | Out-Null

$brudne = git status --porcelain
if ($brudne) { Write-Warning "Są niezacommitowane zmiany - w archiwum trafi stan z ostatniego commita, bez nich." }

$nazwa = "Genea-$wersja"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("genea_zrodla_" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    $tar = Join-Path $tmp "zrodla.tar"
    git archive --format=tar --prefix="$nazwa/" -o $tar HEAD
    if ($LASTEXITCODE -ne 0) { throw "git archive nie powiódł się." }
    & $tarExe -xf $tar -C $tmp
    Remove-Item $tar

    $model = Join-Path $root "models\sface_2021dec.onnx"
    if ($ZModelem) {
        if (-not (Test-Path $model)) { throw "Brak $model - pobierz model według models/README.md albo uruchom bez -ZModelem." }
        Copy-Item $model (Join-Path $tmp "$nazwa\models\sface_2021dec.onnx")
    }

    $archiwum = Join-Path $Wyjscie "$nazwa-zrodla.tar.gz"
    if (Test-Path $archiwum) { Remove-Item $archiwum }
    & $tarExe -czf $archiwum -C $tmp $nazwa
    if ($LASTEXITCODE -ne 0) { throw "tar nie powiódł się." }
    $mb = [math]::Round((Get-Item $archiwum).Length / 1MB, 1)
    Write-Host "Gotowe: $archiwum ($mb MB)"
    Write-Host "Na Linuksie:  tar -xzf $nazwa-zrodla.tar.gz && cd $nazwa && bash tools/linux/build.sh" $(if ($ZModelem) { "" } else { "--fetch-model" })
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
