//! Platform integrations: tray icon, session lock/unlock and power broadcasts.
//!
//! The daemon runs a hidden message-only top-level window on a dedicated
//! thread. The window never draws; it only owns the notification-area icon and
//! translates system messages into PlatformEvent values for the engine.

use std::cell::RefCell;
use std::mem::size_of;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use flighter_core::model::Mode;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DispatchMessageW, GetCursorPos, GetMessageW, IDI_APPLICATION, LoadIconW, MF_POPUP, MF_STRING,
    MSG, PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PostMessageW, RegisterClassExW,
    SetForegroundWindow, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_DISPLAYCHANGE, WM_LBUTTONUP, WM_NULL, WM_POWERBROADCAST,
    WM_RBUTTONUP, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_OVERLAPPED, WTS_SESSION_LOCK,
    WTS_SESSION_LOGOFF, WTS_SESSION_LOGON, WTS_SESSION_UNLOCK,
};
use windows::core::PCWSTR;

/// Platform events delivered to the engine: tray actions, lock/unlock, sleep/resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformEvent {
    OpenUi,
    SetMode(Mode),
    TogglePower,
    SetBrightness(u8),
    Quit,
    Locked(bool),
    Suspended(bool),
    DisplayChanged,
}

const WM_TRAY: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1;

const CMD_OPEN: usize = 1001;
const CMD_SCREEN: usize = 1101;
const CMD_AUDIO: usize = 1102;
const CMD_STATIC: usize = 1103;
const CMD_OFF: usize = 1104;
const CMD_BRIGHTNESS_BASE: usize = 1200;
const CMD_QUIT: usize = 1901;

type PlatformEmitter = Box<dyn Fn(PlatformEvent)>;

thread_local! {
    static EMITTER: RefCell<Option<PlatformEmitter>> = const { RefCell::new(None) };
}

fn emit(event: PlatformEvent) {
    EMITTER.with(|slot| {
        if let Some(callback) = slot.borrow().as_ref() {
            callback(event);
        }
    });
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TRAY => {
            let event = (lparam.0 as u32) & 0xFFFF;
            if event == WM_LBUTTONUP {
                emit(PlatformEvent::OpenUi);
            } else if event == WM_RBUTTONUP {
                unsafe { show_tray_menu(hwnd) };
            }
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            let code = wparam.0 as u32;
            match code {
                WTS_SESSION_LOCK | WTS_SESSION_LOGOFF => emit(PlatformEvent::Locked(true)),
                WTS_SESSION_UNLOCK | WTS_SESSION_LOGON => emit(PlatformEvent::Locked(false)),
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            let code = wparam.0 as u32;
            if code == PBT_APMSUSPEND {
                emit(PlatformEvent::Suspended(true));
            } else if code == PBT_APMRESUMEAUTOMATIC {
                emit(PlatformEvent::Suspended(false));
            }
            LRESULT(1)
        }
        WM_DISPLAYCHANGE => {
            emit(PlatformEvent::DisplayChanged);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let Ok(brightness_menu) = (unsafe { CreatePopupMenu() }) else {
        let _ = unsafe { DestroyMenu(menu) };
        return;
    };
    let labels = [
        ("20%", 20_u8),
        ("40%", 40),
        ("60%", 60),
        ("80%", 80),
        ("100%", 100),
    ];
    for (label, value) in labels {
        let text = wide(label);
        let _ = unsafe {
            AppendMenuW(
                brightness_menu,
                MF_STRING,
                CMD_BRIGHTNESS_BASE + usize::from(value),
                PCWSTR(text.as_ptr()),
            )
        };
    }
    let open = wide("打开 FLighter");
    let brightness = wide("亮度");
    let screen = wide("同屏");
    let audio = wide("拾音");
    let static_mode = wide("静态");
    let off = wide("关闭灯光");
    let quit = wide("退出");
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_OPEN, PCWSTR(open.as_ptr())) };
    let _ = unsafe {
        AppendMenuW(
            menu,
            MF_POPUP,
            brightness_menu.0 as usize,
            PCWSTR(brightness.as_ptr()),
        )
    };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_SCREEN, PCWSTR(screen.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_AUDIO, PCWSTR(audio.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_STATIC, PCWSTR(static_mode.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_OFF, PCWSTR(off.as_ptr())) };
    let _ = unsafe { AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit.as_ptr())) };
    let mut point = POINT::default();
    if unsafe { GetCursorPos(&mut point) }.is_ok() {
        let _ = unsafe { SetForegroundWindow(hwnd) };
        let command = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
        };
        let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
        let id = command.0 as usize;
        match id {
            CMD_OPEN => emit(PlatformEvent::OpenUi),
            CMD_SCREEN => emit(PlatformEvent::SetMode(Mode::Screen)),
            CMD_AUDIO => emit(PlatformEvent::SetMode(Mode::Audio)),
            CMD_STATIC => emit(PlatformEvent::SetMode(Mode::Static)),
            CMD_OFF => emit(PlatformEvent::SetMode(Mode::Off)),
            CMD_QUIT => emit(PlatformEvent::Quit),
            _ if id > CMD_BRIGHTNESS_BASE && id <= CMD_BRIGHTNESS_BASE + 100 => {
                emit(PlatformEvent::SetBrightness(
                    (id - CMD_BRIGHTNESS_BASE) as u8,
                ));
            }
            _ => {}
        }
    }
    let _ = unsafe { DestroyMenu(brightness_menu) };
    let _ = unsafe { DestroyMenu(menu) };
}

fn add_tray_icon(
    hwnd: HWND,
) -> Result<
    (
        NOTIFYICONDATAW,
        windows::Win32::UI::WindowsAndMessaging::HICON,
    ),
    String,
> {
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }
        .map_err(|error| format!("load tray icon: {error}"))?;
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip = wide("FLighter · 灯带控制");
    let count = tip.len().min(data.szTip.len());
    data.szTip[..count].copy_from_slice(&tip[..count]);
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
    if !ok.as_bool() {
        let code = std::io::Error::last_os_error();
        let _ = unsafe { DestroyIcon(icon) };
        return Err(format!("Shell_NotifyIconW(NIM_ADD) failed: {code}"));
    }
    Ok((data, icon))
}

/// Spawn the hidden tray/message window. Returns after the window and tray icon
/// are ready, or with an error if Windows rejected them.
pub fn spawn_platform_worker(
    emitter: impl Fn(PlatformEvent) + Send + 'static,
) -> Result<JoinHandle<()>, String> {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let handle = thread::Builder::new()
        .name("flighter-platform".into())
        .spawn(move || unsafe {
            EMITTER.with(|slot| *slot.borrow_mut() = Some(Box::new(emitter)));
            let module = match GetModuleHandleW(None) {
                Ok(module) => module,
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("GetModuleHandleW: {error}")));
                    return;
                }
            };
            let instance = HINSTANCE(module.0);
            let class_name = wide("FLighterPlatformWindow");
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                let _ = ready_tx.send(Err("RegisterClassExW failed".into()));
                return;
            }
            let title = wide("FLighter Platform");
            let hwnd = match CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            ) {
                Ok(hwnd) => hwnd,
                Err(error) => {
                    let _ = ready_tx.send(Err(format!("CreateWindowExW: {error}")));
                    return;
                }
            };
            if let Err(error) = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) {
                eprintln!("WTSRegisterSessionNotification failed: {error}");
            }
            // The tray icon is best-effort: a stripped-down or sandboxed
            // session may refuse Shell_NotifyIcon, but lock/unlock and
            // power notifications must still reach the engine.
            let tray = match add_tray_icon(hwnd) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    eprintln!("tray icon unavailable (lock/power events still active): {error}");
                    None
                }
            };
            let _ = ready_tx.send(Ok(()));

            let mut message = MSG::default();
            loop {
                let result = GetMessageW(&mut message, None, 0, 0);
                if result.0 <= 0 {
                    break;
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            if let Some((data, icon)) = tray {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                let _ = DestroyIcon(icon);
            }
            let _ = WTSUnRegisterSessionNotification(hwnd);
            EMITTER.with(|slot| *slot.borrow_mut() = None);
        })
        .map_err(|error| format!("spawn platform thread: {error}"))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(handle),
        Ok(Err(error)) => Err(error),
        Err(_) => Err("platform thread exited before initialization".into()),
    }
}
