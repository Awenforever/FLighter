#requires -Version 5.1
<#
FLighter onboarding, theme and update-surface check (mock device only).

Verifies the first-run welcome overlay on a fresh config, the light/dark theme
override in Settings -> Behaviour, the update controls in Diagnostics and the
portable uninstall guidance. Uses a mock daemon; no HID, no network writes.

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\onboarding-theme-check.ps1 -BinDir target\release
#>
param(
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\onboarding-check"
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
foreach ($file in @($daemon, $ctl, $ui)) {
    if (-not (Test-Path -LiteralPath $file)) { throw ("missing binary: " + $file) }
}
if (Get-Process flighter-daemon -ErrorAction SilentlyContinue) {
    throw "a flighter-daemon is already running; stop it before running the UIA check"
}
if (Get-Process flighter-ui -ErrorAction SilentlyContinue) {
    throw "a flighter-ui process is already running; close it before running the UIA check"
}

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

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

function Wait-State([scriptblock]$Condition, [int]$TimeoutMs = 6000) {
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    while ((Get-Date) -lt $deadline) {
        $state = Get-StateJson
        if ($null -ne $state) {
            $ok = $false
            try { $ok = & $Condition $state } catch { $ok = $false }
            if ($ok) { return $state }
        }
        Start-Sleep -Milliseconds 120
    }
    return (Get-StateJson)
}

$script:uiRoot = $null
$script:winRect = $null

function Test-InWindow($b) {
    if ($null -eq $script:winRect -or $null -eq $b) { return $false }
    if ($b.Width -le 0 -or $b.Height -le 0) { return $false }
    return ($b.Left -ge ($script:winRect.Left - 2) -and $b.Right -le ($script:winRect.Right + 2) -and $b.Top -ge ($script:winRect.Top - 2) -and $b.Bottom -le ($script:winRect.Bottom + 2))
}

function Get-Descendants($r) {
    return $r.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
}

function Wait-Until([scriptblock]$Condition, [int]$TimeoutMs = 3000) {
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    while ((Get-Date) -lt $deadline) {
        $ok = $false
        try { $ok = & $Condition } catch { $ok = $false }
        if ($ok) { return $true }
        Start-Sleep -Milliseconds 120
    }
    try { return [bool](& $Condition) } catch { return $false }
}

function Find-Element([string]$Name, [string]$TypePattern, [bool]$VisibleOnly = $true) {
    if ($null -eq $script:uiRoot) { return $null }
    try {
        foreach ($e in (Get-Descendants $script:uiRoot)) {
            try {
                if ($e.Current.Name -ne $Name) { continue }
                if ($TypePattern -and ($e.Current.ControlType.ProgrammaticName -notmatch $TypePattern)) { continue }
                if ($VisibleOnly -and -not (Test-InWindow $e.Current.BoundingRectangle)) { continue }
                return $e
            } catch { }
        }
    } catch { }
    return $null
}

function Find-VisibleByType([string]$TypePattern) {
    $found = @()
    if ($null -eq $script:uiRoot) { return $found }
    try {
        foreach ($e in (Get-Descendants $script:uiRoot)) {
            try {
                if ($e.Current.ControlType.ProgrammaticName -notmatch $TypePattern) { continue }
                if (-not (Test-InWindow $e.Current.BoundingRectangle)) { continue }
                $found += $e
            } catch { }
        }
    } catch { }
    return $found
}

function Invoke-Named([string]$Name, [string]$TypePattern = "Button") {
    $el = Find-Element $Name $TypePattern $true
    if ($null -eq $el) { return $false }
    try {
        $pattern = $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
        $pattern.Invoke()
        return $true
    } catch { return $false }
}

function Get-Slider([string]$Name) {
    return Find-Element $Name "Slider" $true
}

function Get-RangeValue($el) {
    if ($null -eq $el) { return $null }
    try { return $el.GetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern) } catch { return $null }
}

function Get-ToggleState($el) {
    if ($null -eq $el) { return "" }
    try {
        $pattern = $el.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        return [string]$pattern.Current.ToggleState
    } catch { return "" }
}

function Toggle-Named([string]$Name) {
    $el = Find-Element $Name "CheckBox" $true
    if ($null -eq $el) { return $false }
    try {
        $pattern = $el.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern)
        $pattern.Toggle()
        return $true
    } catch { return $false }
}

$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$dataDir = Join-Path (Join-Path $root $DataRoot) ("onboarding-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
# Seed a fresh-looking config: onboarding still pending, background update check off.
$seedPath = Join-Path $dataDir "config.json"
[IO.File]::WriteAllText($seedPath, '{"schema_version":1,"ui":{"onboarding_done":false},"update":{"auto_check":false}}', (New-Object System.Text.UTF8Encoding($false)))
$daemonProc = $null
$uiProc = $null
Write-Output ("FLighter onboarding/theme check  bin=" + $bin)
Write-Output ("data dir: " + $dataDir)

function Find-ElementContains([string]$Substring, [string]$TypePattern) {
    if ($null -eq $script:uiRoot) { return $null }
    try {
        foreach ($e in (Get-Descendants $script:uiRoot)) {
            try {
                if ([string]$e.Current.Name -notlike ("*" + $Substring + "*")) { continue }
                if ($TypePattern -and ($e.Current.ControlType.ProgrammaticName -notmatch $TypePattern)) { continue }
                if (-not (Test-InWindow $e.Current.BoundingRectangle)) { continue }
                return $e
            } catch { }
        }
    } catch { }
    return $null
}

try {
    $daemonProc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$dataDir) -RedirectStandardOutput (Join-Path $dataDir "daemon.out.log") -RedirectStandardError (Join-Path $dataDir "daemon.err.log") -PassThru -WindowStyle Hidden
    $s = Wait-State { param($x) $x.device.mock -and $x.device.connected } 8000
    Check "mock daemon answers IPC" ($null -ne $s)
    Check "fresh config has onboarding pending and auto-check off" ($s.config.ui.onboarding_done -eq $false -and $s.config.update.auto_check -eq $false)
    $env:SLINT_BACKEND = "winit-software"
    $uiProc = Start-Process -FilePath $ui -RedirectStandardOutput (Join-Path $dataDir "ui.out.log") -RedirectStandardError (Join-Path $dataDir "ui.err.log") -PassThru
    $deadline = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $deadline) {
        $uiProc.Refresh()
        if ($uiProc.MainWindowHandle -ne 0) {
            try {
                $cand = [System.Windows.Automation.AutomationElement]::FromHandle($uiProc.MainWindowHandle)
                if ($null -ne $cand -and $cand.Current.Name -eq "FLighter") { $script:uiRoot = $cand; $script:winRect = $cand.Current.BoundingRectangle; break }
            } catch { }
        }
        Start-Sleep -Milliseconds 250
    }
    Check "Slint window appears" ($null -ne $script:uiRoot)
    if ($null -eq $script:uiRoot) { throw "UI window did not appear" }

    # --- first-run onboarding overlay ---
    $welcome = Wait-Until { $null -ne (Find-Element "欢迎使用 FLighter" "Text") } 4000
    Check "first-run welcome overlay is shown" $welcome
    Check "onboarding offers language and theme choices" (($null -ne (Find-Element "外观主题" "Text")) -and ($null -ne (Find-Element "浅色" "Button")) -and ($null -ne (Find-Element "深色" "Button")) -and ($null -ne (Find-Element "完成并开始" "Button")))
    Check "onboarding warns about the vendor lighting app" ($null -ne (Find-ElementContains "DX Light" "Text"))
    $lightBtn = Invoke-Named "浅色" "Button"
    $s = Wait-State { param($x) $x.config.ui.theme -eq "light" } 5000
    Check "onboarding 浅色 chip sets ui.theme=light" ($lightBtn -and $s.config.ui.theme -eq "light")
    $darkBtn = Invoke-Named "深色" "Button"
    $s = Wait-State { param($x) $x.config.ui.theme -eq "dark" } 5000
    Check "onboarding 深色 chip sets ui.theme=dark" ($darkBtn -and $s.config.ui.theme -eq "dark")
    $finish = Invoke-Named "完成并开始" "Button"
    $s = Wait-State { param($x) $x.config.ui.onboarding_done -eq $true } 5000
    Check "完成并开始 persists onboarding_done=true" ($finish -and $s.config.ui.onboarding_done -eq $true)
    $gone = Wait-Until { $null -eq (Find-Element "欢迎使用 FLighter" "Text") } 4000
    Check "onboarding overlay closes after finishing" $gone
    Check "main mode controls are reachable after onboarding" ($null -ne (Find-Element "同屏，屏幕边缘取色，实时跟随" "Button"))

    # --- settings: theme selector ---
    $open = Invoke-Named "打开设置" "Button"
    $sheet = Wait-Until { $null -ne (Find-Element "完成并收起设置" "Button") } 3000
    Check "settings sheet opens" ($open -and $sheet)
    $beh = Invoke-Named "行为" "Button"
    $themeRow = Wait-Until { $null -ne (Find-Element "外观主题" "Text") } 3000
    Check "Behaviour tab exposes the Appearance theme selector" ($beh -and $themeRow)
    $light2 = Invoke-Named "浅色" "Button"
    $s = Wait-State { param($x) $x.config.ui.theme -eq "light" } 5000
    Check "Behaviour 浅色 chip sets ui.theme=light" ($light2 -and $s.config.ui.theme -eq "light")
    $dark2 = Invoke-Named "深色" "Button"
    $s = Wait-State { param($x) $x.config.ui.theme -eq "dark" } 5000
    Check "Behaviour 深色 chip sets ui.theme=dark" ($dark2 -and $s.config.ui.theme -eq "dark")

    # --- diagnostics: update controls and portable uninstall guidance ---
    $diag = Invoke-Named "诊断" "Button"
    Start-Sleep -Milliseconds 500
    Check "Diagnostics tab opens" $diag
    $hasCheck = Wait-Until { $null -ne (Find-Element "检查更新" "Button") } 3000
    Check "Diagnostics exposes a Check for updates button" $hasCheck
    Check "Diagnostics shows auto-check toggle" ($null -ne (Find-Element "启动时自动检查更新" "CheckBox"))
    Check "Diagnostics shows portable uninstall guidance (no uninstaller in build dir)" ($null -eq (Find-Element "打开卸载程序" "Button"))
    $t1 = Toggle-Named "启动时自动检查更新"
    $s = Wait-State { param($x) $x.config.update.auto_check -eq $true } 5000
    Check "auto-check toggle enables config.update.auto_check" ($t1 -and $s.config.update.auto_check -eq $true)
    $t2 = Toggle-Named "启动时自动检查更新"
    $s = Wait-State { param($x) $x.config.update.auto_check -eq $false } 5000
    Check "auto-check toggle can be disabled again" ($t2 -and $s.config.update.auto_check -eq $false)
    $closed = Invoke-Named "完成并收起设置" "Button"
    $closedOk = Wait-Until { $null -eq (Find-Element "完成并收起设置" "Button") } 3000
    Check "settings sheet closes" ($closed -and $closedOk)
    $s = Get-StateJson
    Check "no runtime errors during the onboarding/theme session" ($null -ne $s -and [string]::IsNullOrEmpty([string]$s.runtime.last_error))
    Check "daemon is still alive" ($null -ne (Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue))
} catch { Check ("unexpected exception: " + $_.Exception.Message) $false } finally {
    if ($uiProc -ne $null -and -not $uiProc.HasExited) { try { [void]$uiProc.CloseMainWindow(); Start-Sleep -Milliseconds 900 } catch { }; if (-not $uiProc.HasExited) { Stop-Process -Id $uiProc.Id -Force -ErrorAction SilentlyContinue } }
    if ($daemonProc -ne $null -and -not $daemonProc.HasExited) { Stop-Process -Id $daemonProc.Id -Force -ErrorAction SilentlyContinue }
}
Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0
