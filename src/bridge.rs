use crate::{Settings, display::Display};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Instant,
};
pub type Pointer = (i32, i32, bool);
#[derive(Default)]
pub struct Feed {
    pub native: bool,
    #[cfg(windows)]
    pub notice: Option<String>,
    pub latest: Option<eframe::egui::ColorImage>,
    pub pointer: Option<Pointer>,
    pub ready: bool,
    pub preview_until: Option<Instant>,
    pub paused: bool,
}
pub type Shared = Arc<Mutex<Feed>>;
pub struct Host {
    pub(crate) renderer: crate::native::Renderer,
    start: Instant,
    feed: Shared,
    last_thumb: Instant,
    #[cfg(target_os = "linux")]
    x: Option<(x11rb::rust_connection::RustConnection, usize)>,
}
pub fn is_project(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "project.json")
        && path
            .parent()
            .is_some_and(|p| p.join("live.caerascape").is_file() || p.join("live.drift").is_file())
}
fn pointer_map(x: i32, y: i32, down: bool, d: &Display, s: &Settings) -> Option<Pointer> {
    let (x, y) = ((x - d.x) as f32, (y - d.y) as f32);
    if x < 0. || y < 0. || x >= d.w as f32 || y >= d.h as f32 {
        return None;
    }
    let (sx, sy) = (d.w as f32 / 1600., d.h as f32 / 900.);
    let k = if s.cover { sx.max(sy) } else { sx.min(sy) };
    let x = (x - d.w as f32 / 2.) / k + 800.;
    let y = (y - d.h as f32 / 2.) / k + 450.;
    if !(0.0..1600.).contains(&x) || !(0.0..900.).contains(&y) {
        return None;
    }
    Some((
        if s.flip { 1599 - x as i32 } else { x as i32 },
        y as i32,
        down,
    ))
}
impl Host {
    pub fn start(
        path: &Path,
        s: &Settings,
        feed: Shared,
        #[cfg(windows)] surface: Option<*mut std::ffi::c_void>,
    ) -> Result<Self, String> {
        let renderer = crate::native::Renderer::open_for_display(
            path,
            s.mute || !s.options.audio || cfg!(test),
            s.speed,
            #[cfg(windows)]
            surface,
        )?;
        Ok(Self {
            renderer,
            feed,
            start: Instant::now(),
            last_thumb: Instant::now(),

            #[cfg(target_os = "linux")]
            x: if std::env::var_os("WAYLAND_DISPLAY").is_none() {
                x11rb::connect(None).ok()
            } else {
                None
            },
        })
    }
    #[cfg(windows)]
    pub fn pause(&mut self, paused: bool, elapsed: std::time::Duration) {
        self.start += elapsed;
        self.renderer.pause(paused);
    }
    fn desktop(&self, d: &Display, s: &Settings) -> Option<Pointer> {
        if cfg!(test) {
            return None;
        }
        #[cfg(windows)]
        unsafe {
            use windows_sys::Win32::{
                Foundation::POINT,
                UI::{
                    Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
                    WindowsAndMessaging::*,
                },
            };
            let mut p = POINT::default();
            if GetCursorPos(&mut p) == 0 {
                return None;
            }
            let hwnd = GetAncestor(WindowFromPoint(p), GA_ROOT);
            let mut name = [0u16; 64];
            let n = GetClassNameW(hwnd, name.as_mut_ptr(), 64);
            if !matches!(
                String::from_utf16_lossy(&name[..n as usize]).as_str(),
                "WorkerW" | "Progman"
            ) {
                return None;
            }
            return pointer_map(p.x, p.y, GetAsyncKeyState(VK_LBUTTON as i32) < 0, d, s);
        }
        #[cfg(target_os = "linux")]
        {
            use x11rb::{
                connection::Connection,
                protocol::xproto::{AtomEnum, ConnectionExt, KeyButMask},
            };
            let (c, i) = self.x.as_ref()?;
            let root = c.setup().roots[*i].root;
            let p = c.query_pointer(root).ok()?.reply().ok()?;
            if p.child != 0 {
                let atom = |key: &[u8]| c.intern_atom(true, key).ok()?.reply().ok().map(|a| a.atom);
                let kind = atom(b"_NET_WM_WINDOW_TYPE")?;
                let desktop = atom(b"_NET_WM_WINDOW_TYPE_DESKTOP")?;
                let prop = c
                    .get_property(false, p.child, kind, AtomEnum::ATOM, 0, 8)
                    .ok()?
                    .reply()
                    .ok()?;
                if !prop.value32()?.any(|n| n == desktop) {
                    return None;
                }
            }
            pointer_map(
                p.root_x as _,
                p.root_y as _,
                p.mask.contains(KeyButMask::BUTTON1),
                d,
                s,
            )
        }
    }
    pub fn tick(
        &mut self,
        d: &Display,
        s: &Settings,
        out: &mut image::RgbaImage,
        present: crate::native::Present<'_>,
    ) -> Result<bool, String> {
        let active = if !s.options.pointer {
            None
        } else {
            self.feed
                .lock()
                .unwrap()
                .pointer
                .or_else(|| self.desktop(d, s))
        };
        let preview = cfg!(test)
            || self
                .feed
                .lock()
                .unwrap()
                .preview_until
                .is_some_and(|t| Instant::now() < t);
        #[cfg(windows)]
        let gpu_preview = if let Some(stage) = self.renderer.sprite_stage() {
            stage.request_preview(
                preview,
                self.last_thumb.elapsed().as_millis() > 95 && present.is_some(),
            );
            true
        } else {
            self.renderer.desktop_gpu().is_some()
        };
        #[cfg(not(windows))]
        let gpu_preview = false;
        let direct = if (preview && !gpu_preview) || crate::controls::changed(s) {
            None
        } else {
            present
        };
        if !self.renderer.tick_to(
            self.start.elapsed().as_secs_f32() * s.speed,
            active,
            out,
            direct,
        )? {
            return Ok(false);
        }
        if out.is_empty() {
            #[cfg(windows)]
            if preview
                && self.last_thumb.elapsed().as_millis() > 95
                && let Some(thumbnail) = if let Some(stage) = self.renderer.sprite_stage() {
                    stage.thumbnail.take()
                } else {
                    self.renderer.desktop_gpu().and_then(|g| g.thumbnail().ok())
                }
            {
                let mut feed = self.feed.lock().unwrap();
                feed.latest = Some(thumbnail);
                feed.ready = true;
                self.last_thumb = Instant::now();
            }
            #[cfg(windows)]
            if !preview && let Some(g) = self.renderer.desktop_gpu() {
                g.release_preview();
            }
            return Ok(true);
        }
        #[cfg(target_os = "linux")]
        {
            let (w, h) = d.scene_size(s.cover);
            if out.dimensions() != (w as u32, h as u32) {
                *out = image::imageops::resize(
                    out,
                    w as u32,
                    h as u32,
                    image::imageops::FilterType::Triangle,
                );
            }
        }
        crate::controls::filter(out, s);
        if self.last_thumb.elapsed().as_millis() > 95 && preview {
            let mut small = image::imageops::thumbnail(out, 800, 450);
            for p in small.pixels_mut() {
                p.0.swap(0, 2);
            }
            let mut f = self.feed.lock().unwrap();
            f.latest = Some(eframe::egui::ColorImage::from_rgba_unmultiplied(
                [800, 450],
                &small,
            ));
            f.ready = true;
            self.last_thumb = Instant::now();
        }
        Ok(true)
    }
}
#[test]
fn mapping() {
    let d = Display {
        id: "test".into(),
        x: -1920,
        y: 0,
        w: 1920,
        h: 1080,
    };
    assert_eq!(
        pointer_map(-960, 540, true, &d, &Settings::default()),
        Some((800, 450, true))
    );
    assert!(pointer_map(10, 60, true, &d, &Settings::default()).is_none());
}
