#requires -Version 5.1
<#
FLighter mock acceptance harness.

Runs the daemon in --mock-device mode only: it never opens HID, never touches
Task Scheduler or the vendor application. It exercises the same named-pipe IPC
and the real capture / audio workers against a temporary data directory.

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\acceptance-mock.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\acceptance-mock.ps1 -WithUi
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\acceptance-mock.ps1 -BinDir target\debug -DataRoot .scratch\acceptance

Exit code 0 means every required check passed. Fails instead of touching an
already running FLighter daemon.
#>
param(
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\acceptance",
    [switch]$WithUi,
    [switch]$SkipAudio
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root $BinDir
$daemon = Join-Path $bin "flighter-daemon.exe"
$ctl = Join-Path $bin "flighterctl.exe"
$ui = Join-Path $bin "flighter-ui.exe"
foreach ($name in @("NO_PROXY","no_proxy","HTTPS_PROXY","https_proxy","HTTP_PROXY","http_proxy","ALL_PROXY","all_proxy")) {
    Remove-Item -Path ("Env:" + $name) -ErrorAction SilentlyContinue
}
foreach ($file in @($daemon, $ctl)) {
    if (-not (Test-Path -LiteralPath $file)) { throw ("missing binary: " + $file) }
}
if (Get-Process flighter-daemon -ErrorAction SilentlyContinue) {
    throw "a flighter-daemon is already running (it owns the FLighter IPC pipe); stop it yourself before running acceptance"
}
if ($WithUi -and (Get-Process flighter-ui -ErrorAction SilentlyContinue)) {
    throw "a flighter-ui process is already running; close it before running acceptance -WithUi"
}

$script:passed = 0
$script:failed = 0
function Check([string]$Name, [bool]$Condition) {
    if ($Condition) {
        $script:passed++
        Write-Output ("  PASS  " + $Name)
    } else {
        $script:failed++
        Write-Output ("  FAIL  " + $Name)
    }
}

function Get-StateJson {
    $raw = & $ctl state --json 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    try { return (($raw -join [Environment]::NewLine) | ConvertFrom-Json) } catch { return $null }
}

function Wait-State([scriptblock]$Condition, [int]$TimeoutMs = 8000) {
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    while ((Get-Date) -lt $deadline) {
        $state = Get-StateJson
        if ($null -ne $state) {
            $ok = $false
            try { $ok = & $Condition $state } catch { $ok = $false }
            if ($ok) { return $state }
        }
        Start-Sleep -Milliseconds 150
    }
    return (Get-StateJson)
}

function Start-MockDaemon([string]$DataDir, [string]$Tag) {
    $out = Join-Path $DataDir ($Tag + ".out.log")
    $err = Join-Path $DataDir ($Tag + ".err.log")
    $proc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$DataDir) -RedirectStandardOutput $out -RedirectStandardError $err -PassThru -WindowStyle Hidden
    $null = Wait-State { param($s) $s.device.mock -and $s.device.connected } 8000
    return $proc
}

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dataDir = Join-Path (Join-Path $root $DataRoot) ("mock-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$daemonProc = $null
$uiProc = $null
Write-Output ("FLighter mock acceptance  bin=" + $bin)
Write-Output ("data dir: " + $dataDir)

try {
    Write-Output "[1] startup and initial state"
    $daemonProc = Start-MockDaemon $dataDir "run1"
    $s = Wait-State { param($s) $s.device.mock -and $s.device.connected } 8000
    Check "daemon answers IPC in mock mode" ($null -ne $s)
    if ($null -eq $s) { throw "daemon did not answer; see logs in $dataDir" }
    Check "device is mock and connected" ($s.device.mock -eq $true -and $s.device.connected -eq $true)
    Check "fresh config starts powered off" ($s.config.power -eq $false -and $s.config.mode -eq "off")
    Check "mock reports 63 LEDs" ($s.device.led_count -eq 63)

    Write-Output "[2] static mode, brightness and colour"
    & $ctl mode static 2>$null | Out-Null
    $s = Wait-State { param($s) $s.runtime.actual_mode -eq "static" -and $s.runtime.actual_power } 5000
    Check "static mode is actually applied" ($s.runtime.actual_mode -eq "static" -and $s.runtime.actual_power -eq $true)
    Check "live_leds has one preview per LED" (@($s.live_leds).Count -eq 63)
    $uniformStatic = @($s.live_leds | Select-Object -Unique)
    Check "static preview is uniform and not black" ($uniformStatic.Count -eq 1 -and $uniformStatic[0] -ne "#000000")
    $firstStatic = $uniformStatic[0]

    & $ctl brightness 42 2>$null | Out-Null
    $s = Wait-State { param($s) $s.config.brightness -eq 42 } 5000
    $afterBrightness = @($s.live_leds | Select-Object -Unique)
    Check "brightness request is accepted" ($s.config.brightness -eq 42)
    Check "changing brightness changes emitted colour" ($afterBrightness.Count -eq 1 -and $afterBrightness[0] -ne $firstStatic)
    Start-Sleep -Milliseconds 500

    & $ctl color "#3366ff" 2>$null | Out-Null
    $s = Wait-State { param($s) $s.config.static_color -eq "#3366FF" } 5000
    $afterColor = @($s.live_leds | Select-Object -Unique)
    Check "static colour request is accepted" ($s.config.static_color -eq "#3366FF")
    Check "static colour is sent to the mock device" ($afterColor.Count -eq 1 -and $afterColor[0] -ne $afterBrightness[0])

    Write-Output "[3] debounced persistence"
    $configPath = Join-Path $dataDir "config.json"
    $lastGoodPath = Join-Path $dataDir "config.last-good.json"
    # Each save fsyncs two atomic writes (last-good then config); on a slow disk
    # that can exceed a fixed sleep, so poll for the expected on-disk content
    # before asserting and before the forced restart below.
    $disk = $null
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        $disk = $null
        if (Test-Path -LiteralPath $configPath) {
            try { $disk = (Get-Content -LiteralPath $configPath -Raw) | ConvertFrom-Json } catch { $disk = $null }
        }
        if ($null -ne $disk -and $disk.brightness -eq 42 -and $disk.static_color -eq "#3366FF" -and $disk.mode -eq "static") { break }
        Start-Sleep -Milliseconds 150
    }
    Check "config.json exists" (Test-Path -LiteralPath $configPath)
    Check "config.last-good.json exists" (Test-Path -LiteralPath $lastGoodPath)
    if (Test-Path -LiteralPath $configPath) {
        $disk = (Get-Content -LiteralPath $configPath -Raw) | ConvertFrom-Json
        Check "disk config has brightness 42 and colour #3366FF" ($disk.brightness -eq 42 -and $disk.static_color -eq "#3366FF" -and $disk.mode -eq "static")
        $bytes = [IO.File]::ReadAllBytes($configPath)
        $hasBom = ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF)
        Check "config.json is UTF-8 without BOM" (-not $hasBom)
    }

    Write-Output "[4] single instance"
    $secondOutput = & $daemon --mock-device --data-dir $dataDir 2>&1 | Out-String
    $secondCode = $LASTEXITCODE
    Check "second daemon exits 0 with already-running message" ($secondCode -eq 0 -and $secondOutput -match "already running")

    Write-Output "[5] restart restores persisted state"
    Stop-Process -Id $daemonProc.Id -Force
    Start-Sleep -Milliseconds 700
    $daemonProc = Start-MockDaemon $dataDir "run2"
    $s = Wait-State { param($s) $s.device.mock -and $s.device.connected -and $s.runtime.actual_mode -eq "static" } 8000
    Check "mode survives restart" ($s.config.mode -eq "static" -and $s.config.power -eq $true -and $s.runtime.actual_mode -eq "static")
    Check "brightness survives restart" ($s.config.brightness -eq 42)
    Check "colour survives restart" ($s.config.static_color -eq "#3366FF")

    Write-Output "[6] screen-sync worker"
    & $ctl mode screen 2>$null | Out-Null
    $s = Wait-State { param($s) $s.runtime.actual_mode -eq "screen" -and $s.runtime.capture_active } 10000
    Check "screen mode becomes active" ($s.runtime.actual_mode -eq "screen" -and $s.runtime.capture_active -eq $true)
    Check "capture backend is Desktop Duplication" ([string]$s.runtime.capture_backend -match "DXGI")
    Check "screen preview has 63 samples" (@($s.live_leds).Count -eq 63)

    Write-Output "[7] audio worker"
    if ($SkipAudio) {
        Write-Output "  SKIP  audio checks (-SkipAudio)"
    } else {
        & $ctl mode audio 2>$null | Out-Null
        $s = Wait-State { param($s) $s.runtime.actual_mode -eq "audio" -and $s.runtime.audio_active } 10000
        if (@($s.audio_devices).Count -eq 0) {
            Write-Output "  SKIP  no audio endpoints reported by this host"
        } else {
            Check "audio mode opens a capture endpoint" ($s.runtime.actual_mode -eq "audio" -and $s.runtime.audio_active -eq $true)
            Check "audio mode reports a device" (-not [string]::IsNullOrEmpty([string]$s.runtime.audio_device))
        }
    }

    Write-Output "[8] off releases output"
    & $ctl mode off 2>$null | Out-Null
    $s = Wait-State { param($s) $s.runtime.actual_mode -eq "off" -and -not $s.runtime.actual_power } 5000
    Check "off mode is actually off" ($s.runtime.actual_mode -eq "off" -and $s.runtime.actual_power -eq $false)
    $allBlack = (@($s.live_leds) | Where-Object { $_ -ne "#000000" }).Count -eq 0
    Check "off preview is all black" $allBlack

    if ($WithUi) {
        Write-Output "[9] Slint UI callback self-test"
        if (-not (Test-Path -LiteralPath $ui)) { Check "flighter-ui.exe exists" $false }
        else {
            & $ctl mode static 2>$null | Out-Null
            Start-Sleep -Milliseconds 400
            $env:SLINT_BACKEND = "winit-software"
            $uiOut = Join-Path $dataDir "ui.out.log"
            $uiErr = Join-Path $dataDir "ui.err.log"
            $uiProc = Start-Process -FilePath $ui -ArgumentList "--selftest" -RedirectStandardOutput $uiOut -RedirectStandardError $uiErr -PassThru -WindowStyle Hidden
            $deadline = (Get-Date).AddSeconds(12)
            while (-not $uiProc.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
            Check "UI selftest exits within 12s" $uiProc.HasExited
            $uiText = ""
            if (Test-Path -LiteralPath $uiErr) { $uiText = Get-Content -LiteralPath $uiErr -Raw }
            Check "UI callback reaches daemon (mode=Screen brightness=55 autostart schedules=1)" ($uiText -match "selftest daemon: mode=Screen power=true brightness=55 autostart=true schedules=1")
            Check "UI reflects the daemon snapshot" ($uiText -match "selftest ui: mode=1 powered=true autostart=true schedules=1")
        }
    }
}
finally {
    if ($null -ne $uiProc -and -not $uiProc.HasExited) { Stop-Process -Id $uiProc.Id -Force -ErrorAction SilentlyContinue }
    if ($null -ne $daemonProc -and -not $daemonProc.HasExited) { Stop-Process -Id $daemonProc.Id -Force -ErrorAction SilentlyContinue }
}

Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0
