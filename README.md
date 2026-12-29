# FLighter

> Native ambient lighting for DX-Light / Quiklight USB LED strips. **Light, fast, stable.**

FLighter 是一个面向 Windows 10/11 的原生 Rust 氛围灯控制器，用于替代 Electron 版 DX Light。它只保留真正有用的功能：**同屏、拾音、静态颜色、关闭**，并把稳定性、低延迟和低资源占用放在首位。

**English:** FLighter is an independent, native Rust controller for DX-Light / Quiklight USB LED strips (`1A86:FE07`). The project is in early development and does not yet ship a usable device-control build. See [docs/ROADMAP.md](docs/ROADMAP.md) for the delivery gates.

## 当前状态

仓库处于 **v0.1.0-dev 工程启动阶段**：工作区骨架、协议编解码基础、研究记录与工程约束已建立。当前构建**不能控制灯带**，也没有可发布安装包。请暂时继续使用你原有的控制软件，并不要在它运行时启动任何实验性构建。

## 兼容硬件

| 项 | 值 |
|---|---|
| USB HID | `VID_1A86` / `PID_FE07`，接口 0（vendor usage page `0xFF00`） |
| 当前目标设备 | `pc_sync_backlight` 类灯带，63 LED，三边（左 17 / 上 29 / 右 17） |
| 固件基线 | 1.9.4（以设备 `readDeviceInfo` 实测为准） |
| 系统 | Windows 10 1903+ / Windows 11 x64 |

其他型号、BLE / 2.4G dongle 变体、Linux 与 macOS 不在 1.0 范围内。

## 目标能力

- **同屏**：DXGI Desktop Duplication + D3D11 GPU 边缘采样，线性光平均、HDR 色调映射、黑边检测、帧率安全上限与最新帧覆盖。
- **拾音**：WASAPI 系统输出 loopback 与麦克风输入；四种随音乐变化的模式，真实的无声/独占设备提示。
- **静态颜色与关闭**：校准后的静态色、亮度与默认开启的功耗保护。
- **可靠的持久化**：Desired State 原子落盘，睡眠、重启、拔插和显示/音频拓扑变化后自动恢复。
- **登录自启**：每用户计划任务，无需管理员权限。
- **定时规则**：按星期与时间切换开关/预设；唤醒时按当前窗口收敛，不重放过期操作。
- **原生 UI**：Slint 原生窗口，托盘常驻，窗口按需打开；不使用常驻 WebView。
- **本地优先**：无账号、无遥测、无网络监听。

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

详细设计见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)、[docs/PROTOCOL.md](docs/PROTOCOL.md) 与 [docs/PRIOR_ART.md](docs/PRIOR_ART.md)。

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

## 安全边界

- 仓库不包含厂商代码、字体或图标资产；互操作协议事实与独立实现记录在文档和源码中。
- 只打开 vendor 接口 0；不会使用会作为键盘出现的接口 1。
- 在真实硬件上运行前，必须关闭厂商 DX Light 与任何其他灯控软件；同一时刻只允许一个写者。
- 没有独立硬件测试授权时，自动化测试只使用 Mock 设备与合成信号。

## 许可与致谢

[MIT](LICENSE)。第三方研究与复用致谢见 [NOTICE.md](NOTICE.md)。FLighter 与 Robobloq、DX-Light 等厂商无关联。
