use crate::{display::Display, preferences::Options};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows_sys::Win32::{
    Foundation::*,
    Media::*,
    System::{Power::*, Threading::*},
    UI::WindowsAndMessaging::*,
};
pub static ASLEEP: AtomicBool = AtomicBool::new(false);
pub struct Timer(bool);
impl Timer {
    pub fn new(enabled: bool) -> Self {
        Self(enabled && unsafe { timeBeginPeriod(1) == 0 })
    }
}
impl Drop for Timer {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}
fn local(action: usize, overlaps: bool) -> usize {
    if action == 1 && !overlaps { 0 } else { action }
}
pub fn default_output() -> Option<String> {
    use windows::Win32::{Media::Audio::*, System::Com::*};
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let result = (|| {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            let id = device.GetId().ok()?;
            let name = id.to_string().ok();
            CoTaskMemFree(Some(id.0.cast()));
            name
        })();
        CoUninitialize();
        result
    }
}
fn other_audio(blocklist: &str) -> windows::core::Result<bool> {
    use windows::{
        Win32::{
            Media::Audio::{Endpoints::IAudioMeterInformation, *},
            System::Com::*,
        },
        core::Interface,
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _guard = Apartment;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let Ok(session) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let Ok(pid) = control.GetProcessId() else {
                continue;
            };
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            if let Ok(meter) = session.cast::<IAudioMeterInformation>()
                && meter.GetPeakValue().unwrap_or(0.) > 0.0001
            {
                if !blocklist.is_empty()
                    && let Some(name) = exe(pid)
                    && blocklist
                        .split(',')
                        .any(|entry| entry.trim().eq_ignore_ascii_case(&name))
                {
                    continue;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}
fn exe(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = [0; 1024];
        let mut len = 1024;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        Some(
            String::from_utf16_lossy(&buf[..len as usize])
                .rsplit('\\')
                .next()?
                .to_owned(),
        )
    }
}
pub fn action(d: &Display, p: &Options) -> usize {
    if cfg!(test) {
        return 0;
    }
    unsafe {
        let mut status = SYSTEM_POWER_STATUS::default();
        let mut base = if GetSystemPowerStatus(&mut status) != 0 && status.ACLineStatus == 0 {
            p.rules[4]
        } else {
            0
        };
        if ASLEEP.load(Relaxed) {
            base = base.max(p.rules[3]);
        }
        if p.media && p.other_audio > 0 && other_audio(&p.blocklist).unwrap_or(false) {
            base = base.max(if p.other_audio == 1 { 2 } else { 3 });
        }
        if p.pause_covered && d.w > 0 && d.h > 0 {
            let covered = [1, 3, 5, 7, 9].into_iter().all(|i| {
                [1, 3, 5, 7, 9].into_iter().all(|j| {
                    let window = GetAncestor(
                        WindowFromPoint(POINT {
                            x: d.x + i * d.w / 10,
                            y: d.y + j * d.h / 10,
                        }),
                        GA_ROOT,
                    );
                    let mut class = [0; 48];
                    let n = GetClassNameW(window, class.as_mut_ptr(), 48);
                    n > 0
                        && !matches!(
                            String::from_utf16_lossy(&class[..n as usize]).as_str(),
                            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
                        )
                })
            });
            if covered {
                base = base.max(1);
            }
        }
        let h = GetForegroundWindow();
        let mut pid = 0;
        let mut r = RECT::default();
        if h.is_null()
            || GetWindowThreadProcessId(h, &mut pid) == 0
            || pid == std::process::id()
            || IsIconic(h) != 0
            || GetWindowRect(h, &mut r) == 0
        {
            return base;
        }
        let mut class = [0; 80];
        let n = GetClassNameW(h, class.as_mut_ptr(), 80);
        if matches!(
            String::from_utf16_lossy(&class[..n as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return base;
        }
        if p.switch_resume
            && matches!(
                String::from_utf16_lossy(&class[..n as usize]).as_str(),
                "MultitaskingViewFrame" | "TaskSwitcherWnd" | "XamlExplorerHostIslandWindow"
            )
        {
            return base;
        }
        let overlap = r.right > d.x + 10
            && r.bottom > d.y + 10
            && r.left < d.x + d.w - 10
            && r.top < d.y + d.h - 10;
        use windows_sys::Win32::Graphics::Gdi::*;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        let ok = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) != 0;
        let m = mi.rcMonitor;
        let full =
            ok && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
        let mut rule = p.rules[if full {
            2
        } else if IsZoomed(h) != 0 {
            1
        } else {
            0
        }];
        if !p.apps.is_empty()
            && let Some(file) = exe(pid)
            && let Some((_, v)) = p
                .apps
                .iter()
                .find(|(name, _)| file.eq_ignore_ascii_case(name.trim()))
        {
            rule = *v;
        }
        base.max(local(rule, overlap))
    }
}
#[test]
fn monitor_scope() {
    assert_eq!(local(1, false), 0);
    assert_eq!(local(1, true), 1);
    assert_eq!(local(2, false), 2);
    assert_eq!(local(3, false), 3);
}

#[test]
#[ignore = "needs Windows audio device"]
fn session_monitor() {
    other_audio("").unwrap();
}
