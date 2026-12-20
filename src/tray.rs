//! A hidden top-level window on eframe's message thread receives Explorer callbacks.
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CLASS: *const u16 = w!("Caerascape.Tray.1");
const EVENT: u32 = WM_APP + 41;
const SHOW: u32 = WM_APP + 42;
const HIDE: u32 = WM_APP + 43;
const RUN: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: *const u16 = w!("Caerascape");
thread_local! {
    static MAIN:Cell<HWND>=const{Cell::new(null_mut())};
    static ICON:Cell<HICON>=const{Cell::new(null_mut())};
    static HIDDEN:Cell<bool>=const{Cell::new(false)};
    static EXIT:Cell<bool>=const{Cell::new(false)};
    static REBUILD:Cell<bool>=const{Cell::new(false)};
    static REFRESH:Cell<bool>=const{Cell::new(false)};
    static CREATED:Cell<u32>=const{Cell::new(0)};
}

pub fn activate_existing(background: bool) -> bool {
    unsafe {
        let hwnd = FindWindowW(CLASS, null());
        if hwnd.is_null() {
            return false;
        }
        if !background {
            PostMessageW(hwnd, SHOW, 0, 0);
        }
        true
    }
}

fn command() -> std::io::Result<Vec<u16>> {
    let mut cmd = vec![34];
    cmd.extend(std::env::current_exe()?.as_os_str().encode_wide());
    cmd.extend("\" --tray\0".encode_utf16());
    Ok(cmd)
}

pub fn enabled() -> bool {
    let Ok(expected) = command() else {
        return false;
    };
    let mut data = vec![0u16; expected.len()];
    let mut len = (data.len() * 2) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            VALUE,
            RRF_RT_REG_SZ,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        ) == 0
            && data == expected
    }
}

pub fn set_enabled(enable: bool) -> std::io::Result<()> {
    let cmd = command()?;
    let result = unsafe {
        if enable {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                VALUE,
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, VALUE)
        }
    };
    if result == 0 || (!enable && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(result as i32))
    }
}
fn notify(hwnd: HWND, op: u32) -> bool {
    let mut info = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: EVENT,
        hIcon: ICON.get(),
        ..Default::default()
    };
    for (dst, c) in info.szTip.iter_mut().zip("Caerascape".encode_utf16()) {
        *dst = c;
    }
    unsafe { Shell_NotifyIconW(op, &info) != 0 }
}
fn show() {
    unsafe {
        let root = MAIN.get();
        HIDDEN.set(false);
        if !root.is_null() {
            ShowWindow(root, SW_RESTORE);
            if IsWindowVisible(root) == 0 {
                ShowWindow(root, SW_SHOW);
            }
            SetForegroundWindow(root);
        }
    }
}
fn menu(hwnd: HWND) {
    unsafe {
        let m = CreatePopupMenu();
        if m.is_null() {
            show();
            return;
        }
        let startup = enabled();
        AppendMenuW(m, MF_STRING, 1, w!("Open Caerascape"));
        AppendMenuW(
            m,
            MF_STRING | if startup { MF_CHECKED } else { 0 },
            2,
            w!("Start with Windows"),
        );
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, 3, w!("Quit Caerascape"));
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(m, TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
        DestroyMenu(m);
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
}
fn command_selected(hwnd: HWND, id: usize) {
    unsafe {
        match id {
            1 => show(),
            2 => {
                if let Err(e) = set_enabled(!enabled()) {
                    let text: Vec<_> = format!("Could not change sign-in startup. {e}\0")
                        .encode_utf16()
                        .collect();
                    MessageBoxW(hwnd, text.as_ptr(), w!("Caerascape"), MB_ICONERROR);
                }
            }
            3 => {
                EXIT.set(true);
                // Winit processes CloseRequested on the next frame. Hidden
                // windows can have redraws suspended indefinitely on Windows.
                let root = MAIN.get();
                if root.is_null() {
                    return;
                }
                HIDDEN.set(false);
                if IsWindowVisible(root) == 0 || IsIconic(root) != 0 {
                    ShowWindow(root, SW_SHOWNOACTIVATE);
                }
                PostMessageW(root, WM_CLOSE, 0, 0);
            }
            _ => {}
        }
    }
}
unsafe extern "system" fn callback(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        SHOW => show(),
        WM_COMMAND if lp == 0 => command_selected(hwnd, wp & 0xffff),
        HIDE if HIDDEN.get() => unsafe {
            ShowWindow(MAIN.get(), SW_HIDE);
        },
        EVENT if wp == 1 => match lp as u32 {
            WM_LBUTTONUP => show(),
            WM_RBUTTONUP => menu(hwnd),
            _ => {}
        },
        WM_POWERBROADCAST if wp == PBT_POWERSETTINGCHANGE as usize && lp != 0 => unsafe {
            let data = &*(lp as *const windows_sys::Win32::System::Power::POWERBROADCAST_SETTING);
            let guid = data.PowerSetting;
            let expected = windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
            if (guid.data1, guid.data2, guid.data3, guid.data4)
                == (
                    expected.data1,
                    expected.data2,
                    expected.data3,
                    expected.data4,
                )
                && data.DataLength >= 4
            {
                let asleep = data.Data[0] == 0;
                if crate::policy::ASLEEP.swap(asleep, std::sync::atomic::Ordering::Relaxed)
                    && !asleep
                {
                    REFRESH.set(true);
                }
            }
            return 1;
        },
        WM_POWERBROADCAST
            if wp == PBT_APMRESUMEAUTOMATIC as usize || wp == PBT_APMRESUMESUSPEND as usize =>
        {
            crate::policy::ASLEEP.store(false, std::sync::atomic::Ordering::Relaxed);
            REBUILD.set(true);
            REFRESH.set(true);
            RESUMED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return 1;
        }
        WM_DISPLAYCHANGE => REFRESH.set(true),
        WM_DEVICECHANGE => {
            REFRESH.set(true);
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        m if m != 0 && m == CREATED.get() => {
            if !notify(hwnd, NIM_ADD) {
                show()
            }
            REBUILD.set(true);
            REFRESH.set(true)
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    0
}
// Keep native tray show/hide transitions together. Winit caches its own
// visibility flag, which does not reflect a ShowWindow call from Explorer.
unsafe extern "system" fn manager(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_CLOSE && !EXIT.get() {
            HIDDEN.set(true);
            ShowWindow(hwnd, SW_HIDE);
            return 0;
        }
        if msg == WM_WINDOWPOSCHANGED && HIDDEN.get() && IsWindowVisible(hwnd) != 0 {
            PostMessageW(FindWindowW(CLASS, null()), HIDE, 0, 0);
        }
        if msg == WM_WINDOWPOSCHANGING && lp != 0 && HIDDEN.get() {
            let pos = &mut *(lp as *mut WINDOWPOS);
            if pos.flags & SWP_SHOWWINDOW != 0 {
                pos.flags = (pos.flags & !SWP_SHOWWINDOW) | SWP_HIDEWINDOW | SWP_NOACTIVATE;
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
pub fn hidden() -> bool {
    HIDDEN.get() && !EXIT.get()
}
pub static RESUMED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub struct Tray(HWND, windows_sys::Win32::System::Power::HPOWERNOTIFY);
impl Tray {
    pub fn new() -> Option<Self> {
        unsafe {
            let instance = GetModuleHandleW(null());
            HIDDEN.set(true);
            CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let class = WNDCLASSW {
                lpfnWndProc: Some(callback),
                hInstance: instance,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!("Caerascape tray"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let tray = Self(
                hwnd,
                windows_sys::Win32::System::Power::RegisterPowerSettingNotification(
                    hwnd,
                    &windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE,
                    0,
                ),
            );
            let mut pixels = [0u8; 32 * 32 * 4];
            for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                let x = (i % 32) as i32 - 16;
                let y = (i / 32) as i32 - 16;
                if x * x + y * y <= 225 {
                    let d = y * 4 + x;
                    p.copy_from_slice(if d.abs() <= 6 || (d + 24).abs() <= 6 {
                        &[21, 18, 17, 255]
                    } else {
                        &[255, 209, 187, 255]
                    });
                }
            }
            ICON.set(CreateIcon(
                instance,
                32,
                32,
                1,
                32,
                [0u8; 128].as_ptr(),
                pixels.as_ptr(),
            ));
            if ICON.get().is_null() || !notify(hwnd, NIM_ADD) {
                return None;
            }
            Some(tray)
        }
    }
    pub fn attach(&self, cc: &eframe::CreationContext<'_>) -> bool {
        let Some(RawWindowHandle::Win32(win)) = cc.window_handle().ok().map(|h| h.as_raw()) else {
            return false;
        };
        MAIN.set(win.hwnd.get() as HWND);
        HIDDEN.set(false);
        unsafe { SetWindowSubclass(MAIN.get(), Some(manager), 1, 0) != 0 }
    }
    pub fn wait(&self) -> bool {
        unsafe {
            MsgWaitForMultipleObjectsEx(0, null(), 350, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    EXIT.set(true);
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        HIDDEN.get() && !EXIT.get()
    }
    pub fn quitting(&self) -> bool {
        EXIT.get()
    }
}
pub fn take_refresh() -> Option<bool> {
    REFRESH.replace(false).then(|| REBUILD.replace(false))
}
#[cfg(test)]
pub fn simulate_resume() {
    unsafe {
        callback(
            null_mut(),
            WM_POWERBROADCAST,
            PBT_APMRESUMEAUTOMATIC as usize,
            0,
        );
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        notify(self.0, NIM_DELETE);
        unsafe {
            if self.1 != 0 {
                windows_sys::Win32::System::Power::UnregisterPowerSettingNotification(self.1);
            }
            if !MAIN.get().is_null() {
                RemoveWindowSubclass(MAIN.get(), Some(manager), 1);
            }
            DestroyWindow(self.0);
            DestroyIcon(ICON.replace(null_mut()));
        }
        MAIN.set(null_mut());
    }
}
