#requires -Version 5.1
<#
FLighter platform-event check (mock device only).

Starts the daemon with --mock-device in a temporary data directory, finds its
hidden platform window, and posts the Win32 messages Windows sends on session
lock/unlock, power suspend/resume and display changes. It asserts that the
engine suppresses output while locked/suspended, restores the desired static
state afterwards, reconnects the mock device on resume, and honours the
off-when-locked preference. No HID is opened, no vendor process is touched,
and no UI window is shown.

Note: these are posted messages delivered to the real window procedure, not
an actual interactive lock or sleep (use the real-device acceptance for that).

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\platform-events-check.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\platform-events-check.ps1 -BinDir target\release
#>
param(
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\platform-events"
)
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root $BinDir
$daemon = Join-Path $bin "flighter-daemon.exe"
$ctl = Join-Path $bin "flighterctl.exe"
foreach ($name in @("NO_PROXY","no_proxy","HTTPS_PROXY","https_proxy","HTTP_PROXY","http_proxy","ALL_PROXY","all_proxy")) {
    Remove-Item -Path ("Env:" + $name) -ErrorAction SilentlyContinue
}
foreach ($file in @($daemon, $ctl)) {
    if (-not (Test-Path -LiteralPath $file)) { throw ("missing binary: " + $file) }
}
if (Get-Process flighter-daemon -ErrorAction SilentlyContinue) {
    throw "a flighter-daemon is already running; stop it before running the platform-event check"
}

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class FlPlatformWindow {
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@

$WM_WTSSESSION_CHANGE = 0x02B1
$WTS_SESSION_LOCK = 7
$WTS_SESSION_UNLOCK = 8
$WM_POWERBROADCAST = 0x0218
$PBT_APMSUSPEND = 4
$PBT_APMRESUMEAUTOMATIC = 0x12
$WM_DISPLAYCHANGE = 0x007E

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

function Wait-State([scriptblock]$Condition, [int]$TimeoutMs = 5000) {
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    while ((Get-Date) -lt $deadline) {
        $state = Get-StateJson
        if ($null -ne $state) {
            $ok = $false
            try { $ok = & $Condition $state } catch { $ok = $false }
            if ($ok) { return $state }
        }
        Start-Sleep -Milliseconds 100
    }
    return (Get-StateJson)
}

function Post-Platform([uint32]$Message, [int]$WParam) {
    if ($script:hwnd -eq [IntPtr]::Zero) { return $false }
    return [FlPlatformWindow]::PostMessage($script:hwnd, $Message, [IntPtr]$WParam, [IntPtr]::Zero)
}

function Apply-OffWhenLocked([bool]$Value) {
    $json = & $ctl config 2>$null | Out-String
    $cfg = ($json | ConvertFrom-Json)
    $cfg.behavior.off_when_locked = $Value
    $path = Join-Path $dataDir ("off-when-locked-" + $Value + ".json")
    $text = $cfg | ConvertTo-Json -Depth 12
    [IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false)))
    & $ctl apply-config $path 2>$null | Out-Null
}

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dataDir = Join-Path (Join-Path $root $DataRoot) ("platform-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$daemonProc = $null
$script:hwnd = [IntPtr]::Zero
Write-Output ("FLighter platform-event check  bin=" + $bin)
Write-Output ("data dir: " + $dataDir)

try {
    $daemonProc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$dataDir) -RedirectStandardOutput (Join-Path $dataDir "daemon.out.log") -RedirectStandardError (Join-Path $dataDir "daemon.err.log") -PassThru -WindowStyle Hidden
    $s = Wait-State { param($x) $x.device.mock -and $x.device.connected } 8000
    Check "mock daemon answers IPC" ($null -ne $s -and $s.device.mock -eq $true -and $s.device.connected -eq $true)
    if ($null -eq $s) { throw "mock daemon did not answer; see logs in $dataDir" }

    $deadline = (Get-Date).AddSeconds(6)
    while ((Get-Date) -lt $deadline) {
        $h = [FlPlatformWindow]::FindWindow("FLighterPlatformWindow", "FLighter Platform")
        if ($h -ne [IntPtr]::Zero) { $script:hwnd = $h; break }
        Start-Sleep -Milliseconds 100
    }
    Check "hidden platform window exists" ($script:hwnd -ne [IntPtr]::Zero)
    if ($script:hwnd -eq [IntPtr]::Zero) { throw "platform window not found" }

    & $ctl mode static 2>$null | Out-Null
    $s = Wait-State { param($x) $x.runtime.actual_mode -eq "static" -and $x.runtime.actual_power -eq $true } 4000
    Check "static mode is applied before platform events" ($s.runtime.actual_mode -eq "static" -and $s.runtime.actual_power -eq $true)

    # --- session lock / unlock ---------------------------------------
    $posted = Post-Platform $WM_WTSSESSION_CHANGE $WTS_SESSION_LOCK
    $s = Wait-State { param($x) $x.runtime.locked -eq $true -and $x.runtime.actual_power -eq $false } 4000
    Check "lock message turns the lights off" ($posted -and $s.runtime.locked -eq $true -and $s.runtime.actual_power -eq $false -and $s.runtime.actual_mode -eq "off" -and $s.runtime.requested_mode -eq "off")
    Check "lock keeps the desired state (power/mode) unchanged" ($s.config.power -eq $true -and $s.config.mode -eq "static")
    $posted = Post-Platform $WM_WTSSESSION_CHANGE $WTS_SESSION_UNLOCK
    $s = Wait-State { param($x) $x.runtime.locked -eq $false -and $x.runtime.actual_power -eq $true -and $x.runtime.actual_mode -eq "static" } 4000
    Check "unlock restores the desired static output" ($posted -and $s.runtime.locked -eq $false -and $s.runtime.actual_power -eq $true -and $s.runtime.actual_mode -eq "static")

    # --- suspend / resume -------------------------------------------
    $posted = Post-Platform $WM_POWERBROADCAST $PBT_APMSUSPEND
    $s = Wait-State { param($x) $x.runtime.suspended -eq $true -and $x.runtime.actual_power -eq $false } 4000
    Check "suspend message stops output and marks suspended" ($posted -and $s.runtime.suspended -eq $true -and $s.runtime.actual_power -eq $false -and $s.runtime.actual_mode -eq "off")
    Check "suspend releases the device while keeping desired state" ($s.device.connected -eq $false -and $s.config.power -eq $true -and $s.config.mode -eq "static")
    $posted = Post-Platform $WM_POWERBROADCAST $PBT_APMRESUMEAUTOMATIC
    $s = Wait-State { param($x) $x.runtime.suspended -eq $false -and $x.device.connected -eq $true -and $x.runtime.actual_power -eq $true -and $x.runtime.actual_mode -eq "static" } 6000
    Check "resume reconnects and restores the desired output" ($posted -and $s.runtime.suspended -eq $false -and $s.device.connected -eq $true -and $s.runtime.actual_power -eq $true -and $s.runtime.actual_mode -eq "static")

    # --- display change ---------------------------------------------
    $posted = Post-Platform $WM_DISPLAYCHANGE 0
    Start-Sleep -Milliseconds 800
    $s = Wait-State { param($x) $x.runtime.actual_power -eq $true -and @($x.displays).Count -ge 1 } 3000
    Check "display-change message keeps a healthy state and refreshes displays" ($posted -and $s.runtime.actual_power -eq $true -and @($s.displays).Count -ge 1 -and [string]::IsNullOrEmpty([string]$s.runtime.last_error))

    # --- off-when-locked disabled -----------------------------------
    Apply-OffWhenLocked $false
    Start-Sleep -Milliseconds 500
    $s = Wait-State { param($x) $x.config.behavior.off_when_locked -eq $false -and $x.runtime.actual_power -eq $true } 3000
    Check "off-when-locked can be disabled while lit" ($s.config.behavior.off_when_locked -eq $false -and $s.runtime.actual_power -eq $true -and $s.runtime.actual_mode -eq "static")
    $posted = Post-Platform $WM_WTSSESSION_CHANGE $WTS_SESSION_LOCK
    $s = Wait-State { param($x) $x.runtime.locked -eq $true } 3000
    Start-Sleep -Milliseconds 500
    $s = Get-StateJson
    Check "lock keeps lights on when off-when-locked is disabled" ($posted -and $s.runtime.locked -eq $true -and $s.runtime.actual_power -eq $true -and $s.runtime.actual_mode -eq "static")
    $null = Post-Platform $WM_WTSSESSION_CHANGE $WTS_SESSION_UNLOCK
    $s = Wait-State { param($x) $x.runtime.locked -eq $false } 3000
    Check "unlock after disabled lock-off returns to normal" ($s.runtime.locked -eq $false -and $s.runtime.actual_power -eq $true)

    $s = Get-StateJson
    Check "no runtime errors during platform events" ($null -ne $s -and [string]::IsNullOrEmpty([string]$s.runtime.last_error))
    $proc = Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue
    Check "daemon is still alive after platform events" ($null -ne $proc -and -not $proc.HasExited)
}
finally {
    if ($null -ne $daemonProc) {
        try { $p = Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue; if ($null -ne $p) { Stop-Process -Id $daemonProc.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
}

Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0
