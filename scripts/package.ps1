#requires -Version 5.1
<#
Package FLighter release binaries into a portable zip and (when Inno Setup 6 is
available) a per-user installer. This script never touches HID, Task Scheduler,
the vendor application or a GitHub release.

Usage:
    cargo build --workspace --release
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1 -BinDir target\release -OutDir dist
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1 -IsccPath "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
#>
param(
    [string]$BinDir = "target\release",
    [string]$OutDir = "dist",
    [string]$Version = "",
    [string]$IsccPath = "",
    [switch]$Build
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

if ($Build) {
    & cargo build --workspace --release
    if ($LASTEXITCODE -ne 0) { throw "cargo release build failed" }
}

if (-not $Version) {
    $cargoToml = Get-Content -LiteralPath (Join-Path $root "Cargo.toml") -Raw
    $match = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $match.Success) { throw "could not read workspace version from Cargo.toml" }
    $Version = $match.Groups[1].Value
}

$bin = Join-Path $root $BinDir
$out = Join-Path $root $OutDir
$stage = Join-Path $out "stage"
New-Item -ItemType Directory -Force -Path $stage | Out-Null

$binaries = @("flighter-daemon.exe", "flighter-ui.exe", "flighterctl.exe")
foreach ($name in $binaries) {
    $source = Join-Path $bin $name
    if (-not (Test-Path -LiteralPath $source)) { throw ("missing binary: " + $source + " (build release first)") }
    Copy-Item -LiteralPath $source -Destination (Join-Path $stage $name) -Force
}
foreach ($doc in @("README.md", "LICENSE", "NOTICE.md")) {
    Copy-Item -LiteralPath (Join-Path $root $doc) -Destination (Join-Path $stage $doc) -Force
}

$zipName = "FLighter-$Version-win64-portable"
$zipPath = Join-Path $out ($zipName + ".zip")
if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zipPath -CompressionLevel Optimal
Write-Output ("portable zip: " + $zipPath)

if (-not $IsccPath) {
    $candidate = Get-Command iscc.exe -ErrorAction SilentlyContinue
    if ($candidate) { $IsccPath = $candidate.Source }
}
if (-not $IsccPath) {
    foreach ($guess in @(
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    )) {
        if (Test-Path -LiteralPath $guess) { $IsccPath = $guess; break }
    }
}

$installerPath = $null
if ($IsccPath -and (Test-Path -LiteralPath $IsccPath)) {
    $iss = Join-Path $root "packaging\flighter.iss"
    & $IsccPath ("/DAppVersion=" + $Version) ("/DStageDir=" + $stage) $iss
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup compile failed" }
    $installerPath = Join-Path $out ("FLighter-" + $Version + "-win64-setup.exe")
    if (-not (Test-Path -LiteralPath $installerPath)) { throw "installer was not produced where expected" }
    Write-Output ("installer: " + $installerPath)
} else {
    Write-Output "Inno Setup 6 (ISCC.exe) not found: skipped installer build (portable zip is complete)"
}

$sums = @()
foreach ($item in @($zipPath, $installerPath)) {
    if ($item -and (Test-Path -LiteralPath $item)) {
        $hash = (Get-FileHash -LiteralPath $item -Algorithm SHA256).Hash.ToLowerInvariant()
        $sums += ($hash + "  " + (Split-Path -Leaf $item))
    }
}
$sumsPath = Join-Path $out "SHA256SUMS.txt"
[IO.File]::WriteAllLines($sumsPath, [string[]]$sums, (New-Object System.Text.UTF8Encoding($false)))
Write-Output ("checksums: " + $sumsPath)
foreach ($line in $sums) { Write-Output ("  " + $line) }
Write-Output ("version: " + $Version + " (no tag, GitHub release or hardware claim is made by this script)")
