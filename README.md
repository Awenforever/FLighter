# FLighter

> Native ambient lighting for DX-Light / Quiklight USB LED strips. **Light, fast, stable.**

FLighter 是一个面向 Windows 10/11 的原生 Rust 氛围灯控制器，用于替代 Electron 版 DX Light。它只保留真正有用的功能：**同屏、拾音、静态颜色、关闭**，并把稳定性、低延迟和低资源占用放在首位。

**English:** FLighter is an independent, native Rust controller for DX-Light / Quiklight USB LED strips (`1A86:FE07`). The core, Windows engine, daemon and a native Slint UI are implemented and exercised end-to-end with the mock device. Hardware validation on the target strip (model 000603, firmware 1.9.4, 63 LEDs) covers protocol framing, static colour, screen sync, loopback audio (four modes and four palettes), restart persistence, real clock schedules, the HKCU Run autostart mechanism, the real UI+lighting flow, real interactive lock/unlock, real S3 sleep/resume, real USB unplug/replug reconnect, audio device loss, tray/explorer-restart behaviour, and a real Windows Narrator reading the UI. The native UI is bilingual (Simplified Chinese source plus a bundled English `en_US` translation with a language selector in Settings → Behaviour → Interface language; daemon messages follow the same setting). The 8 h hardware soak was completed on the target strip across two runs (overnight run 4: 0 runtime errors and 100% screen capture in all valid samples; run 5 on the final 1.0.0 build: 8 h alive with bounded memory, desired state 479/479, and automatic recovery from repeated display-transition capture events; the owner accepted the combined evidence on 2027-01-01). The v1.0.0 portable zip, per-user installer and SHA256SUMS are published on the GitHub Releases page; **v1.0.1** adds Windows-subsystem binaries for the UI and daemon (no console window on launch or logon autostart) and working `flighterctl --help` / `--version`. See [docs/ROADMAP.md](docs/ROADMAP.md) for the delivery gates. The app now also has a first-run onboarding overlay (language, theme, vendor-app reminder, optional autostart), a light/dark theme that follows Windows by default, a GitHub-based update check with one-click download + SHA-256 verification, in-app uninstall guidance, and the UI starts the sibling background daemon automatically when launched from the Start menu.

## 当前状态

当前版本 **v1.0.1**（已发布；安装包、便携 zip 与 SHA256SUMS 见 GitHub Releases）：

- **1.0.1 修复（2027-01-01）**：`flighter-ui.exe` 与 `flighter-daemon.exe` 改为 Windows 子系统（打开界面或登录自启时不再弹出黑色控制台/Windows Terminal 窗口）；`flighterctl --help` / `-h` / `help` 与 `--version` / `-V` 现在本地直接返回（退出码 0），不再尝试连接 daemon 报 IPC 错误；版本号 1.0.1。

- **已实现并通过本地测试**：核心协议/配置/颜色与音频数学、Mock 设备、Windows 引擎（DXGI Desktop Duplication + D3D11 计算着色器按 LED 分区采样、静态桌面 GDI 首帧与自适应回退、WASAPI 系统回环/麦克风 + 1024 点 FFT、原生 SetupAPI HID 传输、命名管道 IPC、单实例、HKCU Run 自启、锁屏/挂起/显示变化事件、托盘图标）、后台 daemon、`flighterctl` 与 Slint 原生界面。 新补全的桌面体验：首次运行引导覆盖层、深浅主题（默认跟随系统 `AppsUseLightTheme`，也可手动选择）、设置→诊断的软件更新（启动时自动检查/手动检查、一键下载校验并安装）、卸载引导（已安装版本可打开系统卸载程序，便携版有说明）、UI 启动时自动拉起同目录的后台 daemon。
- **已做 Mock 端到端验收**：模式切换（静态/同屏/拾音/关闭）、亮度/颜色/配置更新、debounce 落盘与重启恢复、UI 回调驱动真实快照（`flighter-ui --selftest`）、4K 显示器上的界面实窗截图（见 [docs/UI.md](docs/UI.md)）、Windows UI Automation 进程外驱动（35 项：角色/名称、Invoke/RangeValue/Toggle、界面与 daemon 同步，debug/release 均通过）；纯键盘走查（Tab 焦点顺序、Space/Enter 激活、Home/End/方向键调亮度）16/16 与 UIA 35/35 回归在独立纯 UI 主机通过（mock 设备）。 麦克风输入源在一台带英特尔智音麦克风阵列的独立主机上（mock 设备）通过 WASAPI 采集初始化并随 1 kHz 播放音调响应（`audio_no_signal` 翻转，`live_leds` 点亮数 0–34 变化）。当前 main 构建（a53a219）在第一台主机用 release 二进制复测 UIA 35/35、键盘走查 16/16；真实 Windows Narrator 朗读 FLighter 的 Open settings、四个模式卡片与 Brightness 滑杆，由 owner 听辨确认（mock 设备）。
- **已做真机验证（2026-12-30/31，型号 000603 / 固件 1.9.4 / 63 LED，≤20% 亮度，手机摄像头与 UI 截图留证）**：真实分钟边界定时（On 静态 15% → Off 两次边界均触发）；交互式会话下托盘图标创建成功且左键点击可打开 UI；托盘右键菜单/亮度子菜单/静态/关灯/打开 UI/退出在独立纯 UI 测试主机（mock 设备）10/10 验证（嵌入图标构建复测 10/10；TaskbarCreated 模拟 explorer 重启恢复托盘图标 7/7，并修复 try_install_tray 先加后删顺序缺陷；真实 explorer.exe 重启（杀旧进程启动新 explorer）后 TaskbarCreated 广播重建托盘图标 7/7 通过）；屏同步分段扫描 1–48 段正常、49 段全暗（`MAX_SECTIONS=48`），60 fps 探针 12 秒发送 720 帧（60.0 fps），10 秒空闲监听收到 0 条输入报告；真机 UI 流程（真实 UI 窗口驱动 live daemon 与真实灯带：静态 #FF6A3D 20% → 亮度 15→20 → 颜色 #5ED6FF → 同屏 DXGI 14.7 fps frames 5→42 → 拾音 Realtek 扬声器 audio_active → 关闭 → 设置面板）17/17 通过；真实交互锁屏/解锁（LockWorkStation：1.15s 检测锁定、1.23s 灯灭、期望状态不变；解锁后恢复静态灯）10/10 通过；厂商进程运行时 live daemon 正确拒绝连接并给出冲突说明；占用对比（daemon 空闲约 18.8 MB、同屏 ~70.6 MB、拾音 ~26.5 MB，daemon+UI 约 60 MB，对比厂商 5 进程空闲约 389 MB）；HID 报告为 65 字节（1 字节 report ID + 64 字节数据）；`readDeviceInfo` 返回 000603/63 LED/1.9.4/UUID `(matches vendor config)`；静态颜色（`0x86` 分区帧）+ 亮度（`0x87`）+ 关闭（`0x97`×4 + 黑帧）；屏同步必须使用 **SC 帧 action 0x80 + 5 字节分区组**（`sync_encoding=sections`），daemon 真实同屏跟随全屏颜色变化；WASAPI 回环拾音（静音 `audio_no_signal=true`、扫频播放时 false 且灯带随频谱变化）；强制结束 daemon 后重启自动恢复并点亮静态橙色；HKCU Run 自启值 `FLighter` 创建/删除验证。；2026-12-31 窗口（当前 main 构建 a53a219）新增：真实 UI+点灯流程 24/24（含英文/简体中文运行时切换与 About 动态版本 `FLighter 0.1.0`）；真实 S3 睡眠/唤醒（约 72 s，唤醒后锁屏灯灭、解锁后恢复同屏，无错误）；真实 USB 拔插重连（断开如实报错并关输出，插回约 2.3 s 重连并恢复同屏）9/9；拾音 4 模式 × 4 调色板 9/9 与音频模式设备丢失恢复 9/9；60 fps 目标 + 动态画面目视无闪烁/撕裂/错位/颜色异常（owner 确认；本次 daemon 实测平均 24.1 fps，60.0 fps 由探针流验证）；`0xF1` 空闲及 0x0D 握手后监听均为 0 条报告；同内容 30 s 动画 CPU/内存：FLighter daemon 12.3% 单核 / 45.5 MB 工作集 vs 厂商 56.6% 单核 / 465 MB（5 进程，`isSyncScreen=true`）；60 fps 摄像头光学延迟：FLighter 与屏幕变化同帧（0 帧，≤16.7 ms 分辨率上限）vs 厂商响应起始延迟中位 83.3 ms（67–117 ms，爬升更慢）。
- **仍待继续 / 已知限制**：重启后真实登录自启与全新登录会话的托盘重试计时器（HKCU Run 项与命令行已验证，但 Valentines 重启后停在有密码的 `king_` 登录界面，临时自动登录账号的新配置会话不执行任何 HKCU Run 项且托盘失败，测试不确定并已清理，真实登录验证仍待 `king_` 登录；详见 [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md) §2）；开源参考实现对比部分完成（7 项目源码/许可调研；`quiklight-windows` 已在 Valentines 源码构建并通过 ctest 2/2、在 Invictus 识别到设备接口；未做同内容真机性能对比）；多显示器/旋转/HDR 色调映射、黑边检测；高帧率上限完整扫描；`0xF1` 触发/节拍语义未验证（FLighter 不依赖）；独立第二主机 clean-host 重建已完成（Valentines，1.0.1：Rust 1.101.0/MSVC 14.44/SDK 10.0.26100/Inno 6.7.4，构建与打包 exit 0）；8 小时真机浸泡已完成（run4 隔夜 8h：0 运行时错误、有效样本 100% 同屏采集；run5 最终 1.0.0 构建：8h 存活、内存有界、desired 479/479，桌面活动期间多次 DXGI 访问丢失均自动恢复；owner 2027-01-01 接受合并健康证据，详见 [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md)）。当前构建**不应在厂商 DX Light 运行时接触硬件**（本次测试前已退出厂商应用并备份其配置与 HKCU Run）。

![Static colour](docs/screenshots/static.png)

![English UI](docs/screenshots/en-main.png)
![English settings — Behaviour](docs/screenshots/en-settings-behaviour.png)

## 兼容硬件

| 项 | 值 |
|---|---|
| USB HID | `VID_1A86` / `PID_FE07`，接口 0（vendor usage page `0xFF00`） |
| 当前目标设备 | `pc_sync_backlight` 类灯带，63 LED，三边（左 17 / 上 29 / 右 17） |
| 固件基线 | 1.9.4（以设备 `readDeviceInfo` 实测为准） |
| 系统 | Windows 10 1903+ / Windows 11 x64 |

其他型号、BLE / 2.4G dongle 变体、Linux 与 macOS 不在 1.0 范围内。

## 能力与实现状态

- **同屏（SDR 已实现，HDR 未完成但已显式拒绝）**：DXGI Desktop Duplication + D3D11 计算着色器在线性光下平均 8×8 分区，CPU 只读取 63 个 RGBA32F 像素；静态桌面用 GDI 缩略首帧补种；最新帧覆盖，帧预算上限 30 fps（Mock 可到 60）。采集每帧检查桌面纹理格式：仅接受 8 位 SDR（BGRA8/RGBA8）；遇到 HDR/高位深桌面（FP16 scRGB、10-bit）返回明确错误并提示切回 SDR，不会把线性 scRGB 当 sRGB 静默偏色。**兼容回退**：若 DuplicateOutput 成功但 1.2 秒内没有交付任何 DXGI 帧（某些虚拟/远程显示适配器会如此），采集自动切到自适应 GDI 缩略轮询（变化中约 8 fps、静止时每 500 ms 一探且仅变化时出帧），并在 DXGI 恢复出帧后自动退回；状态中 capture_backend 会显示“+ GDI 自适应轮询回退”。真机（固件 1.9.4）确认屏同步流仅接受 **SC 帧 action 0x80 + 5 字节分区组**（`[start, R, G, B, end]`），因此默认 `sync_encoding=sections`；每灯 RGB 载荷在该固件上不被接受。
- **拾音（已实现）**：WASAPI 系统输出回环或麦克风；1024 点 Hann FFT、512 hop、16 个对数频带、RMS、谱质心、spectral-flux onset、立体声平衡；频谱/律动/流动/电平四种模式与四套调色板；静音超时喂零，显示“安静中”。
- **静态颜色与关闭（已实现）**：在线性光下统一计算亮度、饱和度、伽马、白平衡与功耗上限。
- **可靠持久化（已实现）**：`%LOCALAPPDATA%\FLighter\config.json` + `config.last-good.json`，原子写、损坏恢复副本、versioned schema 逐字段默认；`FLIGHTER_DATA_DIR` 或 `--data-dir` 可重定向。
- **登录自启（注册表开关已验证）**：每用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下的独立值 `FLighter` → `"<daemon.exe>" --background`，不改厂商的 Run 值；`flighterctl autostart on|off` 与 UI 开关经 daemon 同步。只在真实设备 daemon 中调用，Mock 不改系统；真实“下次登录自动启动”仍需重启后确认。
- **定时规则（逻辑与引擎已实现）**：周规则、本地时间、唤醒只应用一次当前窗口结果；手动修改保留到下一个边界。
- **原生 UI（已实现）**：Slint 1.19.1 原生窗口（software/femtovg winit 后端），在事件循环线程上以 8 Hz 轮询本地命名管道快照（避免与命令回调争抢单客户端管道，连接带 25 ms 有界重试），不常驻 WebView；关窗只退出 UI 进程；设置抽屉分七个可切换页签（画面 / 拾音 / 布局 / 色彩 / 行为 / 日程 / 诊断）；自绘控件带 Slint 无障碍角色/标签/动作（button、slider、checkbox 及增减/设值动作）；界面文案支持简体中文与英文（`ui.language`：跟随系统 / 简体中文 / English，设置 → 行为 → 界面语言可切换；Slint `@tr` + 内嵌 `en_US` 翻译包，Rust 侧动态文案与 daemon 错误消息同步切换）。详见 [docs/UI.md](docs/UI.md)。
- **厂商应用冲突检测（已实现，只读）**：live 模式连接前用 ToolHelp 进程名快照检查 `DX Light.exe` 等已知灯控进程；检测到就不打开 HID、不终止对方，并在 UI 错误里说明。`flighterctl doctor` 可单独查看。
- **本地优先**：无账号、无遥测、无网络监听。

- **首次运行引导**：全新配置首次打开 UI 时显示欢迎覆盖层：选择界面语言与外观主题、提醒先退出 DX Light 等厂商灯控应用、可勾选「登录时自动启动」，点「完成并开始」后写入 `ui.onboarding_done=true`；旧配置默认视为已完成引导。
- **深浅主题**：`ui.theme` 支持 跟随系统 / 浅色 / 深色（设置 → 行为 → 外观主题；引导页也可选）。跟随系统读取 `HKCU\...\Themes\Personalize\AppsUseLightTheme`（约每秒刷新）；整套 UI 颜色由 Slint `Theme` 全局调色板驱动，切换实时生效。
- **软件更新**：设置 → 诊断 → 软件更新。启动时可按 `update.auto_check`（默认开）在后台检查 `api.github.com/repos/Awenforever/FLighter/releases/latest`；也可手动「检查更新」。有新版时「下载并安装 vX」：下载 `*-win64-setup.exe` 与 `SHA256SUMS.txt`，校验 SHA-256 通过才写入临时目录并运行安装程序；已安装副本用静默升级并在完成后自动重启 UI，便携版启动安装向导。这是应用唯一的联网行为（可关闭，无遥测）。
- **卸载引导**：设置 → 诊断 → 「卸载 FLighter」：已安装副本可一键打开 `unins000.exe`，并说明卸载会移除程序与快捷方式但保留 `%LOCALAPPDATA%\FLighter` 设置；便携版提示直接删除程序文件夹即可。安装器卸载时同时移除自己的 HKCU Run `FLighter` 值（不触碰厂商自启项）。
- **直接启动可用**：从开始菜单/桌面快捷方式启动 `flighter-ui.exe` 时，如果后台 daemon 未运行，UI 会自动启动同目录的 `flighter-daemon.exe --background` 并等待其就绪；已有 daemon 时不会重复启动。

## 架构

```text
crates/
  flighter-core/    纯逻辑：协议编解码、状态机、日程、颜色/音频数学、配置
  flighter-device/  HID 传输与 Mock、设备能力与重连
  flighter-win/     DXGI/D3D11、WASAPI、Windows 集成、IPC、日志
  flighter-daemon/  后台引擎、设备唯一所有者、托盘
  flighter-ui/      Slint 前端，仅通过本地 IPC 读写
  flighterctl/      诊断、Mock 回放与受控硬件探针
```

详细设计见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、[docs/PROTOCOL.md](docs/PROTOCOL.md)、[docs/UI.md](docs/UI.md) 与 [docs/PRIOR_ART.md](docs/PRIOR_ART.md)；发布前验收清单（哪些已验证、哪些等硬件授权）见 [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md)；发布说明草稿（未发布，含已知限制与回滚到厂商应用的步骤）见 [docs/RELEASE_NOTES.md](docs/RELEASE_NOTES.md)；维护者发布流程（版本 bump、打包、tag/Release 与回滚）见 [docs/RELEASE_PROCEDURE.md](docs/RELEASE_PROCEDURE.md)。

## 用 Mock 设备运行（不接触灯带）

```powershell
cargo build -p flighter-daemon -p flighter-ui -p flighterctl
.\target\debug\flighter-daemon.exe --mock-device --data-dir .\scratch\dev-data
.\target\debug\flighter-ui.exe
.\target\debug\flighterctl.exe state          # 查看实际/期望状态、设备、采集与实时灯色
.\target\debug\flighterctl.exe mode screen    # screen | audio | static | off
.\target\debug\flighterctl.exe brightness 70
.\target\debug\flighterctl.exe config         # 当前完整配置 JSON
.\target\debug\flighterctl.exe doctor         # 只读检查是否有已知厂商灯控进程在运行
```

自动化 Mock 验收（29 项检查，含可选的真实 Slint UI 回调自测；不会碰 HID 或自启项，发现已有 flighter-daemon 会中止）：

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\acceptance-mock.ps1 -WithUi
# 用一个置顶动画窗口验证同屏采集真的跟随桌面变化（Mock 设备，无 HID）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\capture-animation-check.ps1 -BinDir target\release
# 短时浸泡：每 6 秒轮换 静态/同屏/拾音/关闭，采样内存/CPU/错误并检查无持续增长（Mock 设备）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\soak-mock.ps1 -BinDir target\release -Seconds 120
# Windows UI Automation 无障碍实测：经 UIA 模式驱动模式键/亮度滑块/设置页签/色板/开关（Mock 设备）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\uia-accessibility-check.ps1 -BinDir target\release
# 首次运行引导、深浅主题选项、更新控件与便携版卸载说明（Mock 设备，全新配置）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\onboarding-theme-check.ps1 -BinDir target\release
# 平台事件：向隐藏平台窗口投递锁屏/解锁、挂起/恢复、显示变化消息并验证引擎状态收敛（Mock 设备，无界面）
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\platform-events-check.ps1 -BinDir target\release
```

Mock 模式不打开 HID，不读写自启项，不修改厂商应用；同屏模式仍会读取本机桌面并计算真实采样色。真实设备探针/自启需显式 `--allow-hardware` 或 `flighterctl autostart on|off`，厂商进程运行时探针拒绝打开设备。
如果桌面合成器无法提供 OpenGL，可设置 `SLINT_BACKEND=winit-software` 使用软件渲染（本仓库的实窗截图即如此拍摄）。

## 安装、首次使用、更新与卸载

1. **安装**：运行 `FLighter-<版本>-win64-setup.exe`（每用户安装，无需管理员；许可页后可勾选桌面快捷方式，完成后可立即启动）。也可解压 `FLighter-<版本>-win64-portable.zip` 直接运行 `flighter-ui.exe`。
2. **首次使用**：先退出 DX Light 等厂商灯控应用；启动 FLighter 后按欢迎引导选择语言与主题（可选开启登录自启），点击「完成并开始」。之后在主页选择同屏/拾音/静态/关闭即可。若后台 daemon 尚未运行，UI 会自动启动它。
3. **更新**：设置 → 诊断 → 软件更新 → 「检查更新」（或保持启动时自动检查）。有新版本时点击「下载并安装 vX」；安装包会先用发布页的 `SHA256SUMS.txt` 校验，再静默升级（已安装副本）并自动重新打开 UI；便携版会打开安装向导。离线用户可关闭「启动时自动检查更新」。
4. **卸载**：先关闭 FLighter 窗口并从托盘菜单退出（避免文件被占用），然后设置 → 诊断 → 「卸载 FLighter」→「打开卸载程序」，或 Windows 设置 → 应用 → FLighter，或运行安装目录里的 `unins000.exe`。卸载会移除程序文件、快捷方式和 FLighter 自己的自启项，但保留 `%LOCALAPPDATA%\FLighter` 里的设置；要彻底清除请手动删除该文件夹。

## 本地构建

需要 Rust 1.100.1、MSVC Build Tools 2022 与 Windows 11 SDK。`rust-toolchain.toml` 固定了工具链版本。

```powershell
# 若 C:\Users\<you>\.cargo\bin 尚未在 PATH 中：
$env:PATH = "$HOME\.cargo\bin;$env:PATH"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace --release
```

### 打包（v1.0.0 已发布）

v1.0.0 已发布：https://github.com/Awenforever/FLighter/releases/tag/v1.0.0 （`FLighter-1.0.0-win64-setup.exe`、`FLighter-1.0.0-win64-portable.zip`、`SHA256SUMS.txt`）。

```powershell
# 生成 release 二进制后打包便携 zip；若装有 Inno Setup 6 则同时编译每用户安装器
powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts\package.ps1
```

- 输出在 `dist/`（已 gitignore）：`FLighter-<version>-win64-portable.zip`、`SHA256SUMS.txt`，以及（当 ISCC.exe 可用时）`FLighter-<version>-win64-setup.exe`。
- 安装器定义在 `packaging/flighter.iss`：每用户安装到 `%LOCALAPPDATA%\Programs\FLighter`、不需要管理员；安装器**不**启用自启，自启仍是应用内显式开关（HKCU Run 独立值 `FLighter`）。卸载保留 `%LOCALAPPDATA%\FLighter` 中的用户配置。
- 应用图标 `assets/flighter.ico` 为本项目自制，已通过 `assets/flighter.rc` 嵌入三个 exe（资源 ID 1：文件/快捷方式图标与托盘图标均使用它；安装器另用 `SetupIconFile`）。构建脚本 `support/embed_icon.rs` 自动查找 Windows SDK `rc.exe`，未找到时给出 warning 并退回系统图标。
- **Clean-checkout 构建与安装器静默往返（2026-12-30，main dc886e9）**：从 GitHub fresh clone（--depth 1，71 个跟踪文件，工作树干净）用 `scripts/package.ps1 -Build`（`CARGO_NET_OFFLINE=true`）+ Inno Setup 6.7.3 编译（release 13m31s、ISCC 9.4s），产出 `dist/FLighter-0.1.0-win64-portable.zip`（8,939,878 字节，SHA256 `6a862c7d…1ae084`）与 `dist/FLighter-0.1.0-win64-setup.exe`（8,421,951 字节，SHA256 `96b8b861…c312b7`）；三个 exe 嵌入的图标与工作区构建一致（FLighter 图标，哈希 41363d67…）。测试（`/VERYSILENT /CURRENTUSER /SUPPRESSMSGBOXES /NORESTART`）：便携包解压含 3 个 exe + LICENSE/NOTICE/README，`flighterctl doctor` 退出 0；非管理员每用户安装 → 3 个 exe + 卸载器；开始菜单 `FLighter` 与 `FLighter 诊断 (doctor)` 快捷方式正确；安装不写自启、不启动 UI；卸载后程序目录、开始菜单、卸载注册表键移除。Inno 每次编译会因内嵌时间戳产生不同哈希，请以当次 `dist/SHA256SUMS.txt` 为准。当时安装器/便携包尚未发布（无 tag/Release）；v1.0.0 已于 2027-01-01 发布（见上）。真实硬件验收与发布门禁见 [docs/RELEASE_ACCEPTANCE.md](docs/RELEASE_ACCEPTANCE.md)。
- **1.0.0 clean-checkout 构建与最终产物（2027-01-01，独立 clone）**：fresh clone main `123190b`（81 个跟踪文件、工作树干净）→ `scripts/package.ps1 -Build`（`CARGO_NET_OFFLINE=true`、Inno Setup 6.7.3）：release 构建 536s、ISCC 8.0s、exit 0；随后 clone 重置到发布提交 `9c5b2c4` 并复用已编译 release 重新打包（无 -Build，31s、ISCC 14.86s），产出发布资产：`FLighter-1.0.0-win64-portable.zip`（9,189,993 字节，SHA256 `b425c875…7e8ae`）与 `FLighter-1.0.0-win64-setup.exe`（8,549,281 字节，SHA256 `c5436a2b…96bef`），均与发布页 `SHA256SUMS.txt` 一致。最终产物安装/覆盖升级/静默卸载/便携解压 24/24 验证通过（证据 `.scratch/agent-0040/release-tests/installer-final-result.txt`）；发布后真实更新检查显示「已是最新版本（v1.0.0）」。**1.0.1 独立第二主机 clean-host 重建（2027-01-01，Valentines）**：fresh GitHub clone `82ad5c6`（82 跟踪文件），在该机从零安装 Rust 1.101.0（rustup）、MSVC 14.44.35207 Build Tools、Windows SDK 10.0.26100、Inno Setup 6.7.4、MinGit 2.52.0；`cargo build --workspace --release` exit 0（12m00s）、`scripts/package.ps1` exit 0（ISCC 12.844s），产出 portable zip（9,190,711 B，SHA256 `d638aa39…`）与 setup（8,549,667 B，SHA256 `f5ba953d…`）。发布资产在 Invictus 上从最终文档提交 `04c7271` 重建（zip 9,190,449 B `06bcabbc…`、setup 8,549,462 B `963ce307…`，以发布页 `SHA256SUMS.txt` 为准）。同时 Valentines 真机会话 1 验证了 1.0.0→1.0.1 一键在线升级（发现新版本 → 下载 → SHA-256 校验 → 静默升级 → 重启 UI，`flighterctl 1.0.1`）。证据 `.scratch/agent-0040/release-tests/valentines-evidence/`。

## 安全边界

- 仓库不包含厂商代码、字体或图标资产；互操作协议事实与独立实现记录在文档和源码中。
- 只打开 vendor 接口 0；不会使用会作为键盘出现的接口 1。
- 在真实硬件上运行前，必须关闭厂商 DX Light 与任何其他灯控软件；同一时刻只允许一个写者。
- 没有独立硬件测试授权时，自动化测试只使用 Mock 设备与合成信号。

## 许可与致谢

FLighter 自己的源代码以 [MIT](LICENSE) 发布。UI 使用 **Slint 1.19.1**，按其 triple license 中的 royalty-free 选项使用，并在设置页底部通过 `AboutSlint` 展示署名；Slint 等第三方组件适用其各自的许可条款。第三方研究与复用致谢见 [NOTICE.md](NOTICE.md)。FLighter 与 Robobloq、DX-Light 等厂商无关联。
