//! Explicitly opted-in Windows settings. Only Caerascape frame data goes into snapshots.
use crate::{Settings, display::Display, preferences::Options};
use image::{RgbImage, RgbaImage};
use std::ptr::null_mut;
use windows::{
    Storage::StorageFile,
    System::UserProfile::LockScreen,
    Win32::{
        Foundation::COLORREF,
        System::{Com::*, WinRT::*},
        UI::Shell::*,
    },
    core::HSTRING,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Runtime;
impl Runtime {
    fn open() -> R<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED).map_err(err)?;
        }
        Ok(Self)
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
fn desktop() -> R<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).map_err(err) }
}
fn slideshow(api: &IDesktopWallpaper) -> R<bool> {
    Ok(unsafe { api.GetStatus().map_err(err)?.0 & DSS_SLIDESHOW.0 != 0 })
}
fn monitor(api: &IDesktopWallpaper, d: &Display) -> R<HSTRING> {
    unsafe {
        for index in 0..api.GetMonitorDevicePathCount().map_err(err)? {
            let id = api.GetMonitorDevicePathAt(index).map_err(err)?;
            let name = id.to_hstring();
            CoTaskMemFree(Some(id.0.cast()));
            let rect = api.GetMonitorRECT(&name).map_err(err)?;
            if rect.left == d.x
                && rect.top == d.y
                && rect.right - rect.left == d.w
                && rect.bottom - rect.top == d.h
            {
                return Ok(name);
            }
        }
    }
    Err("Could not match the selected Windows display. Refresh displays.".into())
}
fn snapshot(frame: &RgbaImage, s: &Settings, d: &Display) -> RgbImage {
    let (w, h) = (d.w.clamp(1, 16384) as u32, d.h.clamp(1, 16384) as u32);
    let (sx, sy) = (
        w as f32 / frame.width() as f32,
        h as f32 / frame.height() as f32,
    );
    let k = if s.cover { sx.max(sy) } else { sx.min(sy) };
    RgbImage::from_fn(w, h, |x, y| {
        let x = if s.flip { w - 1 - x } else { x };
        let x = ((x as f32 + 0.5 - w as f32 * 0.5) / k + frame.width() as f32 * 0.5).floor() as i32;
        let y =
            ((y as f32 + 0.5 - h as f32 * 0.5) / k + frame.height() as f32 * 0.5).floor() as i32;
        if let Some(px) = frame.get_pixel_checked(x as u32, y as u32) {
            image::Rgb([px[2], px[1], px[0]])
        } else {
            image::Rgb(s.scheme)
        }
    })
}
fn average(im: &RgbImage) -> [u8; 3] {
    let mut sum = [0u64; 3];
    let mut n = 0;
    for p in im.pixels().step_by(83) {
        for i in 0..3 {
            sum[i] += p[i] as u64;
        }
        n += 1;
    }
    sum.map(|x| (x / n.max(1)) as u8)
}
pub fn enabled(p: &Options, d: &Display) -> bool {
    p.windows_display == d.id && (p.background || p.lock_image || p.win_color != 0)
}
fn sync(frame: RgbaImage, s: Settings, d: Display) -> R<String> {
    let _rt = Runtime::open()?;
    let api = desktop()?;
    let p = &s.options;
    let image = snapshot(&frame, &s, &d);
    let mut report = Vec::new();
    if p.win_color != 0 {
        let [r, g, b] = if p.win_color == 1 {
            s.scheme
        } else {
            average(&image)
        };
        let color = COLORREF(u32::from_le_bytes([r, g, b, 0]));
        match unsafe { api.SetBackgroundColor(color) } {
            Ok(()) => report.push("Windows background color updated".into()),
            Err(e) => report.push(format!("Color change failed · {e}")),
        }
    }
    if p.background || p.lock_image {
        let file = crate::data_dir().join(format!("display-{}-{}-0.png", d.x, d.y));
        let alt = crate::data_dir().join(format!("display-{}-{}-1.png", d.x, d.y));
        let modified = |p: &std::path::Path| p.metadata().and_then(|m| m.modified()).ok();
        let file = if modified(&file) > modified(&alt) {
            alt
        } else {
            file
        };
        // Alternate between two paths so Explorer can reload an updated image.
        let previous = file.with_extension("new.png");
        image.save(&previous).map_err(err)?;
        std::fs::rename(&previous, &file).map_err(err)?;
        let path = HSTRING::from(file.to_string_lossy().as_ref());
        if p.background {
            let result = (|| -> R<()> {
                if p.guard_slide && slideshow(&api)? {
                    return Err("Windows slideshow is active. Switch Background to Picture in Windows Settings or clear the slideshow warning.".into());
                }
                let id = monitor(&api, &d)?;
                unsafe { api.SetWallpaper(&id, &path).map_err(err) }
            })();
            report.push(match result {
                Ok(()) => "Windows wallpaper updated".into(),
                Err(e) => format!("Wallpaper skipped · {e}"),
            });
        }
        if p.lock_image {
            let result = (|| -> windows::core::Result<()> {
                let file = StorageFile::GetFileFromPathAsync(&path)?.join()?;
                LockScreen::SetImageFileAsync(&file)?.join()
            })();
            report.push(match result {
                Ok(()) => "Lock screen updated".into(),
                Err(e) => format!("Windows declined the lock screen change · {e}"),
            });
        }
    }
    Ok(report.join("  /  "))
}
pub fn submit(frame: &RgbaImage, s: &Settings, d: &Display, feed: crate::bridge::Shared) {
    let frame = frame.clone();
    let s = s.clone();
    let d = d.clone();
    std::thread::spawn(move || {
        static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_guard) = SERIAL.lock() else { return };
        if std::sync::Arc::strong_count(&feed) == 1 {
            return;
        }
        let result = sync(frame, s, d).unwrap_or_else(|e| format!("Windows settings · {e}"));
        feed.lock().unwrap().notice = Some(result);
    });
}
fn icon_window() -> HWND {
    unsafe {
        use windows_sys::core::w;
        let mut parent = FindWindowW(w!("Progman"), null_mut());
        let mut worker = null_mut();
        loop {
            if !parent.is_null() {
                let view = FindWindowExW(parent, null_mut(), w!("SHELLDLL_DefView"), null_mut());
                if !view.is_null() {
                    return FindWindowExW(view, null_mut(), w!("SysListView32"), null_mut());
                }
            }
            worker = FindWindowExW(null_mut(), worker, w!("WorkerW"), null_mut());
            if worker.is_null() {
                return null_mut();
            }
            parent = worker;
        }
    }
}
#[derive(Default)]
pub struct Shell {
    icons: Option<(HWND, bool, u32, u8, u32)>,
    animations: Option<bool>,
}
impl Shell {
    fn restore_icons(&mut self) {
        if let Some((hwnd, layered, key, alpha, flags)) = self.icons.take()
            && hwnd == icon_window()
        {
            unsafe {
                if layered {
                    SetLayeredWindowAttributes(hwnd, key, alpha, flags);
                } else {
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                    SetWindowLongW(
                        hwnd,
                        GWL_EXSTYLE,
                        GetWindowLongW(hwnd, GWL_EXSTYLE) & !(WS_EX_LAYERED as i32),
                    );
                }
                windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, null_mut(), 1);
            }
        }
    }
    pub fn set(&mut self, opacity: u32, disable: bool) -> R<()> {
        self.restore_icons();
        unsafe {
            if let Some(old) = self.animations.take() {
                if SystemParametersInfoW(
                    SPI_SETCLIENTAREAANIMATION,
                    0,
                    old as usize as *mut _,
                    SPIF_SENDCHANGE,
                ) == 0
                {
                    return Err("Could not restore Windows animations".into());
                }
            }
            if disable {
                let mut old = 0i32;
                if SystemParametersInfoW(
                    SPI_GETCLIENTAREAANIMATION,
                    0,
                    (&mut old as *mut i32).cast(),
                    0,
                ) == 0
                    || SystemParametersInfoW(
                        SPI_SETCLIENTAREAANIMATION,
                        0,
                        null_mut(),
                        SPIF_SENDCHANGE,
                    ) == 0
                {
                    return Err("Windows animation setting unavailable".into());
                }
                self.animations = Some(old != 0);
            }
            if opacity < 100 {
                let hwnd = icon_window();
                if hwnd.is_null() {
                    return Err("Explorer desktop icons unavailable".into());
                }
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                let layered = style as u32 & WS_EX_LAYERED != 0;
                let (mut key, mut alpha, mut flags) = (0, 255, 0);
                if layered
                    && GetLayeredWindowAttributes(hwnd, &mut key, &mut alpha, &mut flags) == 0
                {
                    return Err("Explorer manages desktop transparency".into());
                }
                if !layered {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED as i32);
                }
                self.icons = Some((hwnd, layered, key, alpha, flags));
                if SetLayeredWindowAttributes(
                    hwnd,
                    key,
                    (opacity * 255 / 100) as u8,
                    flags | LWA_ALPHA,
                ) == 0
                {
                    self.restore_icons();
                    return Err("Windows declined the icon opacity change".into());
                }
            }
        }
        Ok(())
    }
}
impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.set(100, false);
    }
}
#[test]
#[ignore = "read-only Explorer and Windows desktop check"]
fn windows_targets() {
    let _rt = Runtime::open().unwrap();
    let api = desktop().unwrap();
    slideshow(&api).unwrap();
    assert!(!icon_window().is_null());
    for d in crate::display::discover() {
        monitor(&api, &d).unwrap();
    }
}
#[test]
fn snapshot_alignment() {
    let d = Display {
        id: "test".into(),
        x: 0,
        y: 0,
        w: 2,
        h: 3,
    };
    let im = RgbaImage::from_raw(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
    let s = Settings {
        cover: false,
        flip: true,
        scheme: [9, 8, 7],
        ..Default::default()
    };
    let out = snapshot(&im, &s, &d);
    assert_eq!(out.get_pixel(0, 1).0, [6, 5, 4]);
    assert_eq!(out.get_pixel(1, 1).0, [3, 2, 1]);
    assert_eq!(out.get_pixel(0, 0).0, s.scheme);
}
