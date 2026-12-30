#requires -Version 5.1
<#
Screen-sync change check (no HID, mock device only).

Starts a small topmost animated WinForms probe on the desktop, runs the mock
daemon in screen-sync mode and verifies that emitted frames and live_leds
follow the animation. On virtual/remote display hosts where Desktop Duplication
accepts the output but never delivers frame events, this exercises the adaptive
GDI polling fallback. Stops the probe and verifies that idle frames stop.

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\capture-animation-check.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\capture-animation-check.ps1 -BinDir target\release
#>
param(
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\capture-check"
)
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root $BinDir
$daemon = Join-Path $bin "flighter-daemon.exe"
$ctl = Join-Path $bin "flighterctl.exe"
foreach ($name in @("NO_PROXY","no_proxy","HTTPS_PROXY","https_proxy","HTTP_PROXY","http_proxy","ALL_PROXY","all_proxy")) {
    Remove-Item -Path ("Env:" + $name) -ErrorAction SilentlyContinue
}
if (Get-Process flighter-daemon -ErrorAction SilentlyContinue) {
    throw "a flighter-daemon is already running; stop it before running the capture check"
}
foreach ($file in @($daemon, $ctl)) { if (-not (Test-Path -LiteralPath $file)) { throw ("missing binary: " + $file) } }

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dataDir = Join-Path (Join-Path $root $DataRoot) ("capture-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$probePath = Join-Path $dataDir "animated-probe.ps1"
[string]$probeSource = @'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.Location = New-Object System.Drawing.Point(80, 80)
$form.Size = New-Object System.Drawing.Size(900, 620)
$form.ShowInTaskbar = $false
$form.TopMost = $true
$colors = @([System.Drawing.Color]::FromArgb(230, 40, 40), [System.Drawing.Color]::FromArgb(40, 200, 70), [System.Drawing.Color]::FromArgb(40, 80, 230), [System.Drawing.Color]::FromArgb(240, 200, 40), [System.Drawing.Color]::FromArgb(240, 240, 240))
$script:i = 0
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 120
$timer.Add_Tick({ $form.BackColor = $colors[$script:i % $colors.Count]; $script:i++ })
$form.Add_Shown({ $timer.Start() })
[System.Windows.Forms.Application]::Run($form)
'@
[IO.File]::WriteAllText($probePath, $probeSource, (New-Object System.Text.UTF8Encoding($false)))

$script:passed = 0; $script:failed = 0
function Check([string]$Name, [bool]$Condition) {
    if ($Condition) { $script:passed++; Write-Output ("  PASS  " + $Name) }
    else { $script:failed++; Write-Output ("  FAIL  " + $Name) }
}
function Get-StateJson {
    $raw = & $ctl state --json 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    try { return (($raw -join [Environment]::NewLine) | ConvertFrom-Json) } catch { return $null }
}
function DistinctColors($state) { return (@($state.live_leds | Select-Object -Unique)).Count }

$probe = $null; $daemonProc = $null
try {
    Write-Output ("FLighter screen-sync change check  bin=" + $bin)
    $probe = Start-Process powershell.exe -ArgumentList @("-NoProfile","-STA","-ExecutionPolicy","Bypass","-File",$probePath) -PassThru
    Start-Sleep -Milliseconds 1200
    $daemonProc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$dataDir) -RedirectStandardOutput (Join-Path $dataDir "d.out.log") -RedirectStandardError (Join-Path $dataDir "d.err.log") -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 1500
    & $ctl mode screen 2>$null | Out-Null
    $deadline = (Get-Date).AddSeconds(8)
    $s1 = $null
    while ((Get-Date) -lt $deadline) {
        $state = Get-StateJson
        if ($null -ne $state -and $state.runtime.capture_active -and $state.runtime.frames_sent -ge 2) { $s1 = $state; break }
        Start-Sleep -Milliseconds 200
    }
    if ($null -eq $s1) { Check "capture becomes active and emits frames" $false; throw "no capture frames; see logs in $dataDir" }
    Check "capture becomes active and emits frames" $true
    Write-Output ("        backend: " + $s1.runtime.capture_backend)
    Start-Sleep -Milliseconds 2600
    $s2 = Get-StateJson
    $animatedDelta = $s2.runtime.frames_sent - $s1.runtime.frames_sent
    Check "animated desktop keeps producing new frames" ($animatedDelta -ge 5)
    Check "live_leds change with animated content" ((DistinctColors $s2) -ge 3)
    Check "frame counter advances while animating" ($s2.runtime.frames_sent -gt $s1.runtime.frames_sent)
    $stats = Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue
    if ($stats) {
        Write-Output ("        daemon cpu=" + [math]::Round($stats.CPU, 2) + "s  workingSet=" + [math]::Round($stats.WorkingSet64 / 1MB, 1) + " MB")
    }

    Stop-Process -Id $probe.Id -Force -ErrorAction SilentlyContinue
    $probe = $null
    # Let the closed probe window and compositor transitions settle before
    # measuring that a static desktop stops producing frames.
    Start-Sleep -Milliseconds 2200
    $s3 = Get-StateJson
    Start-Sleep -Seconds 2
    $s4 = Get-StateJson
    $idleDelta = $s4.runtime.frames_sent - $s3.runtime.frames_sent
    Check "idle desktop stops producing frames (change-driven)" ($idleDelta -le 2)
    Write-Output ("        animated delta=" + $animatedDelta + "  idle delta=" + $idleDelta + "  fps=" + [math]::Round($s2.runtime.stream_fps, 1))
}
finally {
    if ($null -ne $probe -and -not $probe.HasExited) { Stop-Process -Id $probe.Id -Force -ErrorAction SilentlyContinue }
    if ($null -ne $daemonProc -and -not $daemonProc.HasExited) { Stop-Process -Id $daemonProc.Id -Force -ErrorAction SilentlyContinue }
}
Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0
