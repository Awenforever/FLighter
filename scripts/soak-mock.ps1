#requires -Version 5.1
<#
FLighter mock soak check (no HID, mock device only).

Starts the daemon with --mock-device in a fresh data directory, cycles through
static / screen / audio / off modes and samples memory, CPU, frame counters and
runtime errors. Fails if the process dies, reports an error, or keeps growing
its working set late in the run. Stops its own daemon at the end.

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\soak-mock.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\soak-mock.ps1 -Seconds 300 -BinDir target\release
#>
param(
    [int]$Seconds = 120,
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\soak"
)
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $root $BinDir
$daemon = Join-Path $bin "flighter-daemon.exe"
$ctl = Join-Path $bin "flighterctl.exe"
foreach ($name in @("NO_PROXY","no_proxy","HTTPS_PROXY","https_proxy","HTTP_PROXY","http_proxy","ALL_PROXY","all_proxy")) {
    Remove-Item -Path ("Env:" + $name) -ErrorAction SilentlyContinue
}
foreach ($file in @($daemon, $ctl)) { if (-not (Test-Path -LiteralPath $file)) { throw ("missing binary: " + $file) } }
if (Get-Process flighter-daemon -ErrorAction SilentlyContinue) {
    throw "a flighter-daemon is already running; stop it before running the soak check"
}
if ($Seconds -lt 20) { throw "-Seconds must be at least 20" }

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dataDir = Join-Path (Join-Path $root $DataRoot) ("soak-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$proc = $null
$script:passed = 0; $script:failed = 0
function Check([string]$Name, [bool]$Condition) {
    if ($Condition) { $script:passed++; Write-Output ("  PASS  " + $Name) }
    else { $script:failed++; Write-Output ("  FAIL  " + $Name) }
}
function Get-State {
    $raw = & $ctl state --json 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    try { return (($raw -join [Environment]::NewLine) | ConvertFrom-Json) } catch { return $null }
}

try {
    Write-Output ("FLighter mock soak  seconds=" + $Seconds + "  bin=" + $bin)
    $proc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$dataDir) -RedirectStandardOutput (Join-Path $dataDir "d.out.log") -RedirectStandardError (Join-Path $dataDir "d.err.log") -PassThru -WindowStyle Hidden
    $started = Get-Date
    $deadline = $started.AddSeconds($Seconds)
    $modes = @("static","screen","audio","off")
    $modeIndex = 0
    $nextModeAt = $started
    $nextSampleAt = $started.AddSeconds(5)
    $history = @()
    $errors = 0
    $modeSwitches = 0
    while ((Get-Date) -lt $deadline) {
        if (-not $proc.HasExited -and (Get-Date) -ge $nextModeAt) {
            & $ctl mode $modes[$modeIndex % $modes.Count] 2>$null | Out-Null
            $modeSwitches++
            $modeIndex++
            $nextModeAt = (Get-Date).AddSeconds(6)
        }
        Start-Sleep -Milliseconds 500
        $proc.Refresh()
        if ($proc.HasExited) { break }
        $state = Get-State
        if ($null -eq $state) { $errors++ }
        elseif ($state.runtime.last_error) { $errors++; Write-Output ("  runtime error: " + $state.runtime.last_error) }
        if ((Get-Date) -ge $nextSampleAt) {
            $sample = [pscustomobject]@{
                t = [math]::Round(((Get-Date) - $started).TotalSeconds, 0)
                ws = [math]::Round($proc.WorkingSet64 / 1MB, 1)
                priv = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1)
                cpu = [math]::Round($proc.CPU, 2)
                frames = if ($state) { $state.runtime.frames_sent } else { -1 }
                mode = if ($state) { $state.runtime.actual_mode } else { "?" }
                threads = $proc.Threads.Count
            }
            $history += $sample
            Write-Output ("        t=" + $sample.t.ToString().PadLeft(3) + "s  mode=" + $sample.mode.PadRight(6) + " ws=" + $sample.ws + "MB priv=" + $sample.priv + "MB cpu=" + $sample.cpu + "s threads=" + $sample.threads + " frames=" + $sample.frames)
            $nextSampleAt = (Get-Date).AddSeconds(5)
        }
    }
    $proc.Refresh()
    Check "daemon stayed alive for the whole soak" (-not $proc.HasExited)
    Check "no runtime errors while cycling modes" ($errors -eq 0)
    Check "mode cycles were issued" ($modeSwitches -ge 2)
    $early = $history | Where-Object { $_.t -ge 10 } | Select-Object -First 1
    if (-not $early) { $early = $history | Select-Object -First 1 }
    $tail = @($history | Select-Object -Last 3)
    if ($early -and $tail.Count -gt 0) {
        $lateWs = ($tail | Measure-Object -Property ws -Average).Average
        $latePriv = ($tail | Measure-Object -Property priv -Average).Average
        $maxWs = ($history | Measure-Object -Property ws -Maximum).Maximum
        $wsGrowth = [math]::Round($lateWs - $early.ws, 1)
        $privGrowth = [math]::Round($latePriv - $early.priv, 1)
        Write-Output ("        early(t=" + $early.t + "s) ws=" + $early.ws + "MB priv=" + $early.priv + "MB  lateAvg(tail3) ws=" + [math]::Round($lateWs, 1) + "MB priv=" + [math]::Round($latePriv, 1) + "MB  growth ws=" + $wsGrowth + "MB priv=" + $privGrowth + "MB  peakWs=" + $maxWs + "MB  cpu=" + $tail[-1].cpu + "s  frames=" + $tail[-1].frames)
        Check "private memory growth after warm-up stays bounded (<= 30 MB)" ($privGrowth -le 30)
        Check "late working set stays within early + 60 MB" ($wsGrowth -le 60)
    }
    $final = Get-State
    Check "daemon still answers IPC at the end" ($null -ne $final -and $final.device.connected)
    # Persistence: final config is on disk after debounce.
    Start-Sleep -Milliseconds 800
    Check "config.json exists after soak" (Test-Path -LiteralPath (Join-Path $dataDir "config.json"))
}
finally {
    if ($null -ne $proc -and -not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
}
Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0
