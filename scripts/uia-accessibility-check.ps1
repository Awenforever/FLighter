#requires -Version 5.1
<#
FLighter Windows UI Automation accessibility check (mock device only).

Launches the daemon with --mock-device in a temporary data directory and the
Slint UI, then drives the real accessible controls through UI Automation:
mode buttons, brightness slider, settings sheet, tabs, colour swatches and
toggles. It verifies that each UIA action reaches the daemon and that the UI
reflects the daemon snapshot. No HID is opened, no vendor process is touched,
no Task Scheduler or Run key is modified (mock device only).

Usage:
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\uia-accessibility-check.ps1
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\uia-accessibility-check.ps1 -BinDir target\release
#>
param(
    [string]$BinDir = "target\debug",
    [string]$DataRoot = ".scratch\uia-check"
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
$dataDir = Join-Path (Join-Path $root $DataRoot) ("uia-" + $stamp)
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
# Seed a config that skips the first-run welcome overlay and disables the
# background GitHub update check so the automation is deterministic and offline.
$seedPath = Join-Path $dataDir "config.json"
[IO.File]::WriteAllText($seedPath, '{"schema_version":1,"ui":{"language":"system","theme":"system","onboarding_done":true},"update":{"auto_check":false}}', (New-Object System.Text.UTF8Encoding($false)))
$daemonProc = $null
$uiProc = $null
Write-Output ("FLighter UIA accessibility check  bin=" + $bin)
Write-Output ("data dir: " + $dataDir)

try {
    $daemonProc = Start-Process -FilePath $daemon -ArgumentList @("--mock-device","--data-dir",$dataDir) -RedirectStandardOutput (Join-Path $dataDir "daemon.out.log") -RedirectStandardError (Join-Path $dataDir "daemon.err.log") -PassThru -WindowStyle Hidden
    $s = Wait-State { param($x) $x.device.mock -and $x.device.connected } 8000
    Check "daemon answers IPC in mock mode" ($null -ne $s -and $s.device.mock -eq $true -and $s.device.connected -eq $true)
    if ($null -eq $s) { throw "mock daemon did not answer; see logs in $dataDir" }
    Check "fresh config starts powered off" ($s.config.power -eq $false -and $s.config.mode -eq "off")

    $env:SLINT_BACKEND = "winit-software"
    $uiProc = Start-Process -FilePath $ui -RedirectStandardOutput (Join-Path $dataDir "ui.out.log") -RedirectStandardError (Join-Path $dataDir "ui.err.log") -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds(15)
    while ((Get-Date) -lt $deadline) {
        $proc = Get-Process -Id $uiProc.Id -ErrorAction SilentlyContinue
        if ($null -ne $proc -and $proc.MainWindowHandle -ne 0) {
            try {
                $candidate = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
                if ($null -ne $candidate -and $candidate.Current.Name -eq "FLighter") {
                    $script:uiRoot = $candidate
                    $script:winRect = $candidate.Current.BoundingRectangle
                    break
                }
            } catch { }
        }
        Start-Sleep -Milliseconds 250
    }
    Check "Slint window appears and exposes a UIA root named FLighter" ($null -ne $script:uiRoot)
    if ($null -eq $script:uiRoot) { throw "UI window did not appear; see logs in $dataDir" }
    Check "root control type is Window" ($script:uiRoot.Current.ControlType.ProgrammaticName -match "Window")
    Write-Output ("        window: " + [math]::Round($script:winRect.Width) + "x" + [math]::Round($script:winRect.Height))

    # --- primary screen roles and names -------------------------------
    $modeButtons = @("同屏，屏幕边缘取色，实时跟随", "拾音，系统声音或麦克风", "静态，一盏固定的颜色", "关闭，释放灯光，保留偏好")
    $modeFound = 0
    $modeInvoke = 0
    foreach ($name in $modeButtons) {
        $el = Find-Element $name "Button" $true
        if ($null -ne $el) {
            $modeFound++
            $supported = @($el.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName })
            if ($supported -match "Invoke") { $modeInvoke++ }
        }
    }
    Check "four mode buttons expose accessible descriptions" ($modeFound -eq 4)
    Check "mode buttons support InvokePattern" ($modeInvoke -eq 4)

    $slider = Get-Slider "亮度"
    $rv = Get-RangeValue $slider
    Check "brightness slider exposes Slider role and name" ($null -ne $slider)
    Check "brightness slider exposes RangeValue 0..100 (default 60)" ($null -ne $rv -and $rv.Current.Minimum -eq 0 -and $rv.Current.Maximum -eq 100 -and $rv.Current.Value -eq 60)
    $openButton = Find-Element "打开设置" "Button" $true
    Check "settings button exposes Button role and InvokePattern" ($null -ne $openButton -and (@($openButton.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -match "Invoke"))
    Check "settings sheet starts closed (sheet-only controls are not in the window)" ($null -eq (Find-Element "完成并收起设置" "Button" $true))
    Check "initial UI shows lights off" ($null -ne (Find-Element "灯光已关闭" "Text" $true))

    # --- mode button: static -----------------------------------------
    $invoked = Invoke-Named "静态，一盏固定的颜色" "Button"
    $st = Wait-State { param($x) $x.runtime.actual_mode -eq "static" -and $x.runtime.actual_power -eq $true } 6000
    Check "UIA Invoke on static mode reaches daemon" ($invoked -and $st.runtime.actual_mode -eq "static" -and $st.runtime.actual_power -eq $true)
    $uiStatic = Wait-Until { ($null -ne (Find-Element "STATIC COLOR" "Text" $true)) -and ($null -ne (Find-Element "稳定输出" "Text" $true)) -and ($null -ne (Find-Element "#FFB46E" "Text" $true)) } 3000
    Check "UI reflects static mode and colour after UIA Invoke" $uiStatic

    # --- brightness slider: RangeValue ---------------------------------
    $slider = Get-Slider "亮度"
    $rv = Get-RangeValue $slider
    $setOk = $false
    if ($null -ne $rv) { try { $rv.SetValue(55); $setOk = $true } catch { $setOk = $false } }
    $st = Wait-State { param($x) $x.config.brightness -eq 55 } 5000
    Check "UIA RangeValue on brightness slider updates daemon to 55" ($setOk -and $st.config.brightness -eq 55)
    $uiBright = Wait-Until { $s = Get-Slider "亮度"; $r = Get-RangeValue $s; ($null -ne $r -and $r.Current.Value -eq 55 -and $null -ne (Find-Element "55%" "Text" $true)) } 3000
    Check "UI reflects brightness 55% (text and slider value)" $uiBright

    # --- open settings --------------------------------------------------
    $invoked = Invoke-Named "打开设置" "Button"
    $sheetOpen = Wait-Until { ($null -ne (Find-Element "完成并收起设置" "Button" $true)) -and ($null -ne (Find-Element "收起设置" "Button" $true)) -and ($null -eq (Find-Element "打开设置" "Button" $true)) } 3500
    Check "UIA Invoke on settings opens the sheet" ($invoked -and $sheetOpen)
    $tabNames = @("画面", "拾音", "布局", "色彩", "行为", "日程", "诊断")
    $tabsOk = Wait-Until { foreach ($tab in $tabNames) { if ($null -eq (Find-Element $tab "Button" $true)) { return $false } }; return $true } 3000
    Check "all seven settings tabs expose Button role and names" $tabsOk

    # --- colour tab -----------------------------------------------------
    $invoked = Invoke-Named "色彩" "Button"
    $colorButtons = @()
    $deadline = (Get-Date).AddSeconds(3)
    while ((Get-Date) -lt $deadline) {
        $colorButtons = @()
        foreach ($el in (Find-VisibleByType "Button")) {
            try { if ($el.Current.Name -match "^颜色 #") { $colorButtons += $el } } catch { }
        }
        if ($colorButtons.Count -eq 8) { break }
        Start-Sleep -Milliseconds 150
    }
    Check "colour tab exposes eight named colour buttons" ($invoked -and $colorButtons.Count -eq 8)
    $orange = Find-Element "颜色 #FF6A3D" "Button" $true
    Check "colour swatch exposes Button role, name and InvokePattern" ($null -ne $orange -and (@($orange.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -match "Invoke"))
    $slidersFound = 0
    foreach ($name in @("饱和度", "伽马", "平滑")) { if ($null -ne (Get-RangeValue (Get-Slider $name))) { $slidersFound++ } }
    Check "colour sliders expose Slider role and RangeValue" ($slidersFound -eq 3)
    $powerLimit = Find-Element "功耗上限" "CheckBox" $true
    Check "power-limit toggle exposes CheckBox role, name and On state" ($null -ne $powerLimit -and (Get-ToggleState $powerLimit) -eq "On")
    $invoked = Invoke-Named "颜色 #FF6A3D" "Button"
    $st = Wait-State { param($x) $x.config.static_color -eq "#FF6A3D" } 5000
    Check "UIA Invoke on colour swatch updates daemon static_color" ($invoked -and $st.config.static_color -eq "#FF6A3D")
    $uiColor = Wait-Until { $null -ne (Find-Element "#FF6A3D" "Text" $true) } 3000
    Check "UI reflects new colour #FF6A3D" $uiColor
    $toggled = Toggle-Named "功耗上限"
    $st = Wait-State { param($x) $x.config.color.power_limit -eq $false } 5000
    $powerOff = Wait-Until { $e = Find-Element "功耗上限" "CheckBox" $true; (Get-ToggleState $e) -eq "Off" } 2500
    Check "UIA Toggle on power limit updates daemon and reports Off" ($toggled -and $st.config.color.power_limit -eq $false -and $powerOff)

    # --- behaviour tab --------------------------------------------------
    $invoked = Invoke-Named "行为" "Button"
    $deadline = (Get-Date).AddSeconds(3)
    $autoStart = $null
    $lockOff = $null
    while ((Get-Date) -lt $deadline) {
        $autoStart = Find-Element "登录时自动启动" "CheckBox" $true
        $lockOff = Find-Element "锁屏时关闭灯光" "CheckBox" $true
        if ($null -ne $autoStart -and $null -ne $lockOff) { break }
        Start-Sleep -Milliseconds 150
    }
    Check "behaviour tab exposes autostart and lock toggles" ($invoked -and $null -ne $autoStart -and $null -ne $lockOff)
    Check "autostart starts Off; lock-off starts On" ((Get-ToggleState $autoStart) -eq "Off" -and (Get-ToggleState $lockOff) -eq "On")
    $toggled = Toggle-Named "登录时自动启动"
    $st = Wait-State { param($x) $x.config.behavior.autostart -eq $true } 5000
    $autoOn = Wait-Until { $e = Find-Element "登录时自动启动" "CheckBox" $true; (Get-ToggleState $e) -eq "On" } 2500
    Check "UIA Toggle on autostart updates mock config and reports On" ($toggled -and $st.config.behavior.autostart -eq $true -and $autoOn)
    $toggled = Toggle-Named "锁屏时关闭灯光"
    $st = Wait-State { param($x) $x.config.behavior.off_when_locked -eq $false } 5000
    $lockOffOk = Wait-Until { $e = Find-Element "锁屏时关闭灯光" "CheckBox" $true; (Get-ToggleState $e) -eq "Off" } 2500
    Check "UIA Toggle on lock-off updates daemon and reports Off" ($toggled -and $st.config.behavior.off_when_locked -eq $false -and $lockOffOk)

    # --- close sheet, screen and off modes ------------------------------
    $invoked = Invoke-Named "完成并收起设置" "Button"
    $sheetClosed = Wait-Until { ($null -eq (Find-Element "完成并收起设置" "Button" $true)) -and ($null -ne (Find-Element "打开设置" "Button" $true)) } 3500
    Check "UIA Invoke on done closes the sheet again" ($invoked -and $sheetClosed)
    $invoked = Invoke-Named "同屏，屏幕边缘取色，实时跟随" "Button"
    $st = Wait-State { param($x) $x.runtime.actual_mode -eq "screen" -and $x.runtime.actual_power -eq $true } 6000
    Check "UIA Invoke on screen mode reaches daemon" ($invoked -and $st.runtime.actual_mode -eq "screen" -and $st.runtime.actual_power -eq $true -and @($st.live_leds).Count -eq 63)
    $uiScreen = Wait-Until { ($null -ne (Find-Element "SCREEN SYNC" "Text" $true)) -and ($null -ne (Find-Element "跟随屏幕" "Text" $true)) } 3000
    Check "UI reflects screen mode" $uiScreen
    # Capture workers retry transient startup failures; give a transient error a
    # moment to clear before requiring the session to be error-free.
    $clean = Wait-State { param($x) [string]::IsNullOrEmpty([string]$x.runtime.last_error) } 3000
    Check "screen mode settles without a persistent runtime error" ($null -ne $clean -and [string]::IsNullOrEmpty([string]$clean.runtime.last_error))
    $invoked = Invoke-Named "关闭，释放灯光，保留偏好" "Button"
    $st = Wait-State { param($x) $x.runtime.actual_mode -eq "off" -and $x.runtime.actual_power -eq $false } 6000
    $allBlack = Wait-Until { $s = Get-StateJson; if ($null -eq $s) { return $false }; foreach ($led in @($s.live_leds)) { if ($led -ne "#000000") { return $false } }; return $true } 2500
    Check "UIA Invoke on off releases the lights (all black preview)" ($invoked -and $st.runtime.actual_mode -eq "off" -and $st.runtime.actual_power -eq $false -and $allBlack)
    $st = Get-StateJson
    if ($null -ne $st -and -not [string]::IsNullOrEmpty([string]$st.runtime.last_error)) { Write-Output ("        runtime.last_error: " + $st.runtime.last_error) }
    Check "no runtime errors during the UIA session" ($null -ne $st -and [string]::IsNullOrEmpty([string]$st.runtime.last_error))
    $proc = Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue
    Check "daemon is still alive after the UIA session" ($null -ne $proc -and -not $proc.HasExited)
}
finally {
    if ($null -ne $uiProc) {
        try { $p = Get-Process -Id $uiProc.Id -ErrorAction SilentlyContinue; if ($null -ne $p) { Stop-Process -Id $uiProc.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
    if ($null -ne $daemonProc) {
        try { $p = Get-Process -Id $daemonProc.Id -ErrorAction SilentlyContinue; if ($null -ne $p) { Stop-Process -Id $daemonProc.Id -Force -ErrorAction SilentlyContinue } } catch { }
    }
    Remove-Item -Path Env:SLINT_BACKEND -ErrorAction SilentlyContinue
}

Write-Output ("RESULT: passed=" + $script:passed + " failed=" + $script:failed)
if ($script:failed -gt 0) { exit 1 }
exit 0