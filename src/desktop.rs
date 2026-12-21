use crate::Settings;
use crate::display::Display;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

// Own the window and its message queue on the same thread. Rendering must
// continue when the library is minimized or has an open native file dialog.
pub struct Player {
    pub frames: Option<Arc<AtomicU64>>,
    pub feed: crate::bridge::Shared,
    stop: std::sync::mpsc::Sender<()>,
    task: Option<std::thread::JoinHandle<Result<(), String>>>,
}
impl Player {
    #[cfg(windows)]
    pub fn proxy() -> Self {
        Self {
            feed: Default::default(),
            frames: None,
            stop: std::sync::mpsc::channel().0,
            task: None,
        }
    }
    pub fn start(
        path: std::path::PathBuf,
        s: Settings,
        clip: std::sync::Arc<crate::Clip>,
        display: Display,
    ) -> Result<Self, String> {
        let (stop, rx) = std::sync::mpsc::channel();
        let (ready, started) = std::sync::mpsc::channel();
        let feed = crate::bridge::Shared::default();
        let shared = feed.clone();
        let frames = Arc::new(AtomicU64::new(0));
        let counter = frames.clone();
        let task = std::thread::spawn(move || {
            let coast = crate::ext(&path) == "pkg"
                && s.options.post
                && crate::scene::Package::open(&path).is_ok_and(|p| p.has_coast());
            let native =
                coast || crate::bridge::is_project(&path) || (cfg!(windows) && crate::video(&path));
            let fallback = if !native && crate::ext(&path) == "pkg" && clip.live.is_none() {
                match crate::media::Live::load(&path) {
                    Ok(scene) => Some(scene),
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return Ok(());
                    }
                }
            } else {
                None
            };
            let streaming = fallback.as_ref().or(clip.live.as_ref()).filter(|_| !native);
            let mut options = s.options.clone();
            if let Some(id) = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
            {
                options.props = s.project.get(id).cloned().unwrap_or_default();
            }
            options.canvas = display.scene_size(s.cover);
            #[cfg(windows)]
            let (width, height) = options.canvas;
            crate::preferences::CURRENT.set(options);
            #[cfg(windows)]
            let _timer = crate::policy::Timer::new(s.options.timer);
            // The playback device must drop before its Windows child HWND.
            #[cfg(windows)]
            let mut desktop = match Desktop::start(&path, &s, &display, native) {
                Ok(d) => d,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return Ok(());
                }
            };
            #[cfg(windows)]
            let hwnd = desktop.host.0;
            #[cfg(windows)]
            let surface = ((width, height) == (display.w, display.h)
                && (s.cover || !path.parent().is_some_and(|d| d.ends_with("3839711244")))
                && !s.flip
                && !crate::controls::changed(&s)
                && !s.options.vram_guard
                && ["CAERASCAPE_GDI", "CAERASCAPE_DCOMP", "CAERASCAPE_GL"]
                    .iter()
                    .all(|k| std::env::var_os(k).is_none()))
            .then_some(hwnd);
            let start_host = || {
                crate::bridge::Host::start(
                    &path,
                    &s,
                    shared.clone(),
                    #[cfg(windows)]
                    surface,
                )
            };
            let runtime = if native {
                match start_host() {
                    Ok(host) => Some(host),
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return Ok(());
                    }
                }
            } else {
                None
            };
            shared.lock().unwrap().native = runtime.is_some();
            #[cfg(target_os = "linux")]
            let mut desktop = match Desktop::start(&path, &s, &display, native) {
                Ok(d) => d,
                Err(e) => {
                    let _ = ready.send(Err(e));
                    return Ok(());
                }
            };
            #[allow(unused_mut)]
            let mut runtime = runtime;
            #[cfg(windows)]
            let attach = |host: &mut crate::bridge::Host| {
                if !crate::controls::changed(&s)
                    && std::env::var_os("CAERASCAPE_GDI").is_none()
                    && let Err(e) =
                        host.renderer
                            .attach(hwnd, &s, (width, height) == (display.w, display.h))
                {
                    eprintln!("Using desktop fallback: {e}");
                }
            };
            #[cfg(windows)]
            if let Some(host) = runtime.as_mut() {
                attach(host);
            }
            #[cfg(target_os = "linux")]
            let internal = desktop.stream.is_some();
            #[cfg(windows)]
            let internal = true;
            let _ = ready.send(Ok(
                internal && (native || streaming.is_some() || clip.animated())
            ));
            // mpv and FFmpeg already read the file and advance their own clocks.
            #[cfg(target_os = "linux")]
            if !internal {
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    rx.recv_timeout(std::time::Duration::from_millis(500))
                {
                    desktop.update(None, &s)?;
                }
                return Ok(());
            }
            #[allow(unused_mut)]
            let mut started = std::time::Instant::now();
            #[cfg(windows)]
            let mut poll = started;
            #[cfg(windows)]
            let mut check_layer = started;
            #[cfg(windows)]
            let mut memory_paused = false;
            #[cfg(windows)]
            let mut generation = crate::tray::RESUMED.load(std::sync::atomic::Ordering::Relaxed);
            #[cfg(windows)]
            let mut action = 0;
            #[cfg(windows)]
            let mut paused = None;
            let mut filtered = image::RgbaImage::new(0, 0);
            let mut buffer = if streaming.is_some() {
                crate::scene::blank()
            } else {
                image::RgbaImage::new(0, 0)
            };
            #[cfg(windows)]
            let mut pending = crate::personalize::enabled(&s.options, &display) && !cfg!(test);
            let mut last = None;
            let mut painted = std::time::Instant::now();
            loop {
                #[cfg(windows)]
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                #[cfg(windows)]
                if std::time::Instant::now() >= check_layer {
                    desktop.host.check_position(&display)?;
                    desktop.host.ensure_layer();
                    check_layer = std::time::Instant::now() + std::time::Duration::from_secs(2);
                }
                #[cfg(windows)]
                if last.is_some() {
                    let now = std::time::Instant::now();
                    if now >= poll {
                        action = crate::policy::action(&display, &s.options);
                        if s.options.vram_guard {
                            memory_paused = runtime
                                .as_ref()
                                .and_then(|h| h.renderer.vram_kib())
                                .is_some_and(|free| {
                                    free < if memory_paused { 131072 } else { 65536 }
                                });
                            if memory_paused {
                                action = action.max(2);
                            }
                        }
                        poll = now + std::time::Duration::from_millis(400);
                        let resumed =
                            crate::tray::RESUMED.load(std::sync::atomic::Ordering::Relaxed);
                        if s.options.pause_resume && resumed != generation {
                            generation = resumed;
                            action = 3;
                            poll = now + std::time::Duration::from_secs(3);
                        }
                    }
                    if action != 0 {
                        if paused.is_none() {
                            paused = Some(now);
                            shared.lock().unwrap().paused = true;
                            if let Some(host) = runtime.as_mut() {
                                host.pause(true, Default::default());
                            }
                        }
                        if action == 3 {
                            runtime = None;
                        }
                        // The native desktop surface already holds the last presented frame.
                        if action == 3
                            || (runtime.is_some()
                                && !buffer.is_empty()
                                && paused.is_some_and(|t| now.duration_since(t).as_secs() >= 1))
                        {
                            buffer = image::RgbaImage::new(0, 0);
                            filtered = image::RgbaImage::new(0, 0);
                        }
                        if !matches!(
                            rx.recv_timeout(std::time::Duration::from_millis(80)),
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                        ) {
                            return Ok(());
                        }
                        continue;
                    }
                    if let Some(t) = paused.take() {
                        shared.lock().unwrap().paused = false;
                        started += now - t;
                        if let Some(host) = runtime.as_mut() {
                            host.pause(false, now - t);
                        } else if native {
                            let mut host = start_host()?;
                            attach(&mut host);
                            runtime = Some(host);
                        }
                    }
                }
                let i = clip.index_at(started.elapsed(), s.speed);
                let before = std::time::Instant::now();
                if let Some(host) = runtime.as_mut() {
                    #[cfg(windows)]
                    let draw =
                        |pixels: &[u8]| desktop.host.draw_pixels(pixels, width, height, true, &s);
                    #[cfg(windows)]
                    let present: crate::native::Present<'_> =
                        if pending { None } else { Some(&draw) };
                    #[cfg(not(windows))]
                    let present = None;
                    let tick = host.tick(&display, &s, &mut buffer, present);
                    #[cfg(windows)]
                    if let Err(e) = &tick
                        && host.renderer.d3d()
                    {
                        // The compositor or adapter can disappear on resume.
                        eprintln!("Direct3D presentation stopped: {e}. Retrying with OpenGL.");
                        drop(runtime.take());
                        let mut fallback =
                            crate::bridge::Host::start(&path, &s, shared.clone(), None)?;
                        attach(&mut fallback);
                        runtime = Some(fallback);
                        continue;
                    }
                    if tick? {
                        #[cfg(windows)]
                        let painted_on_gpu = host.renderer.d3d();
                        #[cfg(not(windows))]
                        let painted_on_gpu = false;
                        if !buffer.is_empty() && !painted_on_gpu {
                            desktop.update(Some(&buffer), &s)?;
                        }
                        counter.fetch_add(1, Ordering::Relaxed);
                        last = Some(i);
                    }
                } else if let Some(scene) = streaming {
                    let time = started.elapsed().as_secs_f32() * s.speed;
                    scene.render(time, &mut buffer)?;
                    crate::controls::filter(&mut buffer, &s);
                    desktop.update(Some(&buffer), &s)?;
                    counter.fetch_add(1, Ordering::Relaxed);
                    last = Some(i);
                } else if last != Some(i) || painted.elapsed().as_millis() >= 500 {
                    if let Some(img) = clip.get(i).filter(|_| crate::controls::changed(&s)) {
                        filtered.clone_from(img);
                        crate::controls::filter(&mut filtered, &s);
                        desktop.update(Some(&filtered), &s)?;
                    } else {
                        desktop.update(clip.get(i), &s)?;
                    }
                    if last != Some(i) && clip.get(i).is_some() {
                        counter.fetch_add(1, Ordering::Relaxed);
                    }
                    last = Some(i);
                    painted = std::time::Instant::now();
                }
                #[cfg(windows)]
                if pending && last.is_some() {
                    let frame = if runtime.is_some() || streaming.is_some() {
                        Some(&buffer)
                    } else if crate::controls::changed(&s) {
                        Some(&filtered)
                    } else {
                        clip.get(i)
                    };
                    if let Some(img) = frame.filter(|im| !im.is_empty()) {
                        crate::personalize::submit(img, &s, &display, shared.clone());
                        pending = false;
                    }
                }
                let delay = if runtime.is_some() || streaming.is_some() || clip.animated() {
                    (1000_u64 / s.options.fps.clamp(1, 120) as u64)
                        .saturating_sub(before.elapsed().as_millis() as u64)
                } else if cfg!(windows) {
                    200
                } else {
                    250
                };
                match rx.recv_timeout(std::time::Duration::from_millis(delay)) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    _ => return Ok(()),
                }
            }
        });
        let measured = started.recv().map_err(|e| e.to_string())??;
        Ok(Self {
            frames: measured.then_some(frames),
            feed,
            stop,
            task: Some(task),
        })
    }
    pub fn check(&mut self) -> Result<(), String> {
        if self.task.as_ref().is_some_and(|h| h.is_finished()) {
            self.task
                .take()
                .unwrap()
                .join()
                .map_err(|_| "Player stopped unexpectedly".to_string())??;
            return Err("Player stopped".into());
        }
        Ok(())
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(h) = self.task.take() {
            let _ = h.join();
        }
    }
}
use std::{path::Path, process::Child};
pub struct Desktop {
    #[cfg(target_os = "linux")]
    stream: Option<Box<dyn std::io::Write + Send>>,
    #[cfg(target_os = "linux")]
    gnome: Option<(u32, u32)>,
    child: Option<Child>,
    #[cfg(windows)]
    host: Host,
}
impl Desktop {
    pub fn start(
        path: &Path,
        s: &Settings,
        display: &Display,
        native: bool,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            let _ = (path, s, native);
            let host = Host::new(display)?;
            Ok(Self { child: None, host })
        }
        #[cfg(target_os = "linux")]
        {
            use std::{os::unix::process::CommandExt, process::Command};
            if crate::gnome::session() {
                use std::os::fd::OwnedFd;
                #[cfg(test)]
                if let Some(stream) = crate::gnome::TEST_STREAM.lock().unwrap().take() {
                    return Ok(Self {
                        child: None,
                        stream: Some(Box::new(stream)),
                        gnome: Some((1920, 1080)),
                    });
                }
                let (socket, (w, h)) = crate::gnome::connect()?;
                if crate::video(path) {
                    let scale = if s.cover {
                        format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h}")
                    } else {
                        format!(
                            "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
                        )
                    };
                    let child = Command::new("ffmpeg")
                        .args([
                            "-nostdin",
                            "-loglevel",
                            "error",
                            "-re",
                            "-stream_loop",
                            "-1",
                            "-i",
                        ])
                        .arg(path)
                        .args([
                            "-an",
                            "-vf",
                            &format!("fps={},{}", s.options.fps.clamp(1, 60), scale),
                            "-pix_fmt",
                            "bgra",
                            "-f",
                            "rawvideo",
                            "pipe:1",
                        ])
                        .stdout(std::process::Stdio::from(OwnedFd::from(socket)))
                        .process_group(0)
                        .spawn()
                        .map_err(|e| format!("GNOME video playback requires FFmpeg: {e}"))?;
                    return Ok(Self {
                        child: Some(child),
                        stream: None,
                        gnome: Some((w, h)),
                    });
                }
                return Ok(Self {
                    child: None,
                    stream: Some(Box::new(socket)),
                    gnome: Some((w, h)),
                });
            }
            let raw = crate::ext(path) == "pkg" || crate::bridge::is_project(path);
            let mut opts = options(s);
            if raw {
                opts.retain(|o| !o.starts_with("speed=") && !o.starts_with("loop-file="));
                let (w, h) = if native {
                    display.scene_size(s.cover)
                } else {
                    (1600, 900)
                };
                opts.extend(
                    [
                        "demuxer=rawvideo",
                        &format!("demuxer-rawvideo-w={w}"),
                        &format!("demuxer-rawvideo-h={h}"),
                        "demuxer-rawvideo-mp-format=bgra",
                        &format!("demuxer-rawvideo-fps={}", s.options.fps.clamp(1, 120)),
                        "cache=no",
                        "no-terminal",
                    ]
                    .map(String::from),
                );
            }
            let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
            let mut cmd = if wayland {
                let mut c = Command::new("mpvpaper");
                c.args(["-o", &opts.join(" "), &display.id]);
                c
            } else {
                let mut c = Command::new("xwinwrap");
                if display.w > 0 {
                    c.arg("-g").arg(format!(
                        "{}x{}{:+}{:+}",
                        display.w, display.h, display.x, display.y
                    ));
                } else {
                    c.arg("-fs");
                }
                c.args([
                    "-ov", "-ni", "-b", "-nf", "-un", "-st", "-sp", "--", "mpv", "-wid", "WID",
                ]);
                for option in opts {
                    c.arg(format!("--{option}"));
                }
                c.arg("--");
                c
            };
            let stream = if raw {
                use std::os::fd::OwnedFd;
                let (tx, rx) = std::os::unix::net::UnixStream::pair().map_err(|e| e.to_string())?;
                tx.set_write_timeout(Some(std::time::Duration::from_secs(3)))
                    .map_err(|e| e.to_string())?;
                cmd.stdin(std::process::Stdio::from(OwnedFd::from(rx)))
                    .arg("-");
                Some(Box::new(tx) as Box<dyn std::io::Write + Send>)
            } else {
                cmd.arg(path);
                None
            };
            let child = cmd
                .process_group(0)
                .spawn()
                .map_err(|e| format!("Could not launch {:?}. {e}", cmd.get_program()))?;
            Ok(Self {
                child: Some(child),
                gnome: None,
                stream,
            })
        }
    }
    pub fn update(&mut self, frame: Option<&image::RgbaImage>, s: &Settings) -> Result<(), String> {
        #[cfg(target_os = "linux")]
        if let (Some(stream), Some(img)) = (&mut self.stream, frame) {
            use std::io::Write;
            let resized;
            let img = if let Some(size) = self.gnome.filter(|size| img.dimensions() != *size) {
                resized = crate::gnome::fit(img, s.cover, size);
                &resized
            } else {
                img
            };
            stream
                .write_all(img.as_raw())
                .map_err(|e| format!("Desktop stream stopped. {e}"))?;
        }
        if let Some(child) = &mut self.child {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Err(format!(
                    "Player exited ({status}). Check dependencies and file."
                ));
            }
        } else {
            #[cfg(windows)]
            if let Some(img) = frame {
                self.host.draw(img, s)?;
            }
            #[cfg(target_os = "linux")]
            let _ = (frame, s);
        }
        Ok(())
    }
}
#[cfg(target_os = "linux")]
fn options(s: &Settings) -> Vec<String> {
    let mut v = vec![
        "no-config".into(),
        "loop-file=inf".into(),
        "image-display-duration=inf".into(),
        "no-audio".into(),
        "no-osc".into(),
        "no-input-default-bindings".into(),
        format!("speed={}", s.speed),
    ];
    if s.options.hw {
        v.push("hwdec=auto-safe".into());
    }
    let [r, g, b] = s.scheme;
    v.push(format!("background-color=#{r:02X}{g:02X}{b:02X}"));
    if s.cover {
        v.push("panscan=1".into());
    }
    if s.flip {
        v.push("vf=hflip".into());
    }
    v
}
impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            #[cfg(target_os = "linux")]
            {
                // Only the private process group created by process_group(0).
                unsafe extern "C" {
                    fn kill(pid: i32, sig: i32) -> i32;
                }
                unsafe {
                    kill(-(child.id() as i32), 15);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
#[cfg(windows)]
use std::ptr::{null, null_mut};
#[cfg(windows)]
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
    core::w,
};
#[cfg(windows)]
struct Host(HWND, bool);
#[cfg(windows)]
impl Host {
    fn new(display: &Display) -> Result<Self, String> {
        // Explorer hosts icons in DefView. New shells can put both siblings inside Progman.
        unsafe {
            let prog = FindWindowW(w!("Progman"), null());
            if prog.is_null() {
                return Err("Windows Explorer desktop unavailable".into());
            }
            // Asking Explorer for another WorkerW can bury a sibling monitor.
            if FindWindowExW(prog, null_mut(), w!("SHELLDLL_DefView"), null()).is_null()
                || FindWindowExW(prog, null_mut(), w!("WorkerW"), null()).is_null()
            {
                SendMessageTimeoutW(prog, 0x052c, 13, 0, SMTO_ABORTIFHUNG, 1000, null_mut());
                SendMessageTimeoutW(prog, 0x052c, 13, 1, SMTO_ABORTIFHUNG, 1000, null_mut());
            }
            let icons = FindWindowExW(prog, null_mut(), w!("SHELLDLL_DefView"), null());
            let raised = !icons.is_null()
                && !FindWindowExW(prog, null_mut(), w!("WorkerW"), null()).is_null();
            let (parent, after) = if raised {
                (prog, icons)
            } else {
                let mut top = GetTopWindow(null_mut());
                let mut worker = null_mut();
                while !top.is_null() {
                    if !FindWindowExW(top, null_mut(), w!("SHELLDLL_DefView"), null()).is_null() {
                        worker = FindWindowExW(null_mut(), top, w!("WorkerW"), null());
                        break;
                    }
                    top = GetWindow(top, GW_HWNDNEXT);
                }
                if worker.is_null() {
                    return Err("Explorer has no wallpaper layer. Try restarting Explorer.".into());
                }
                (worker, HWND_TOP)
            };
            let mut r = RECT::default();
            if GetClientRect(parent, &mut r) == 0 || r.right <= 0 || r.bottom <= 0 {
                return Err("Invalid desktop bounds".into());
            }
            let mut origin = POINT {
                x: display.x,
                y: display.y,
            };
            if display.w > 0 {
                if ScreenToClient(parent, &mut origin) == 0 {
                    return Err("Cannot map display position".into());
                }
                r.right = display.w;
                r.bottom = display.h;
            }
            // With raised icons, Progman uses WS_EX_NOREDIRECTIONBITMAP.
            // A regular GDI child has no visible drawing surface there.
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | if raised { WS_EX_LAYERED } else { 0 },
                w!("STATIC"),
                null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                origin.x,
                origin.y,
                r.right,
                r.bottom,
                parent,
                null_mut(),
                null_mut(),
                null(),
            );
            if hwnd.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let host = Host(hwnd, raised);
            if raised && SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0 {
                return Err(format!(
                    "Cannot enable desktop composition: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if SetWindowPos(
                hwnd,
                after,
                origin.x,
                origin.y,
                r.right,
                r.bottom,
                SWP_NOACTIVATE
                    | if cfg!(test) {
                        SWP_HIDEWINDOW
                    } else {
                        SWP_SHOWWINDOW
                    },
            ) == 0
            {
                return Err("Cannot position wallpaper".into());
            }
            Ok(host)
        }
    }
    fn check_position(&self, display: &Display) -> Result<(), String> {
        unsafe {
            let mut rect = RECT::default();
            let parent = GetParent(self.0);
            if parent.is_null() || GetWindowRect(self.0, &mut rect) == 0 {
                return Err("Explorer detached the wallpaper window".into());
            }
            if display.w > 0
                && (
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                ) != (display.x, display.y, display.w, display.h)
            {
                let mut origin = POINT {
                    x: display.x,
                    y: display.y,
                };
                if ScreenToClient(parent, &mut origin) == 0
                    || SetWindowPos(
                        self.0,
                        null_mut(),
                        origin.x,
                        origin.y,
                        display.w,
                        display.h,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    ) == 0
                {
                    return Err("Explorer could not reposition the wallpaper".into());
                }
            }
            if !cfg!(test) && IsWindowVisible(self.0) == 0 {
                ShowWindow(self.0, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }
    // Explorer may restack its background after login. Any number of
    // monitor windows can share the band between DefView and WorkerW.
    fn ensure_layer(&self) {
        if !self.1 {
            return;
        }
        unsafe {
            let parent = GetParent(self.0);
            if parent.is_null() {
                return;
            }
            let icons = FindWindowExW(parent, null_mut(), w!("SHELLDLL_DefView"), null());
            let worker = FindWindowExW(parent, null_mut(), w!("WorkerW"), null());
            if icons.is_null() || worker.is_null() {
                return;
            }
            let mut sibling = GetWindow(icons, GW_HWNDNEXT);
            while !sibling.is_null() && sibling != worker {
                if sibling == self.0 {
                    return;
                }
                sibling = GetWindow(sibling, GW_HWNDNEXT);
            }
            if sibling == worker {
                SetWindowPos(
                    self.0,
                    icons,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
    }
    fn draw(&self, img: &image::RgbaImage, s: &Settings) -> Result<(), String> {
        self.draw_pixels(
            img.as_raw(),
            img.width() as i32,
            img.height() as i32,
            false,
            s,
        )
    }
    fn draw_pixels(
        &self,
        pixels: &[u8],
        w: i32,
        h: i32,
        bottom_up: bool,
        s: &Settings,
    ) -> Result<(), String> {
        if w <= 0 || h <= 0 || pixels.len() != w as usize * h as usize * 4 {
            return Err("Invalid desktop frame".into());
        }
        unsafe {
            let mut r = RECT::default();
            if GetClientRect(self.0, &mut r) == 0 {
                return Err("Desktop changed. Apply again.".into());
            }
            let dc = GetDC(self.0);
            if dc.is_null() {
                return Err("Cannot paint desktop".into());
            }

            let (a, b) = (r.right as f32 / w as f32, r.bottom as f32 / h as f32);
            let scale = if s.cover { a.max(b) } else { a.min(b) };
            let (dw, dh) = (
                (w as f32 * scale).round() as i32,
                (h as f32 * scale).round() as i32,
            );
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as _,
                biWidth: w,
                biHeight: if bottom_up { h } else { -h },
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            SetStretchBltMode(
                dc,
                if s.options.smooth {
                    HALFTONE
                } else {
                    COLORONCOLOR
                },
            );
            let [red, g, b] = s.scheme;
            let old = SelectObject(dc, GetStockObject(DC_BRUSH));
            SetDCBrushColor(dc, u32::from_le_bytes([red, g, b, 0]));
            let x = (r.right - dw) / 2;
            let y = (r.bottom - dh) / 2;
            if x > 0 {
                PatBlt(dc, 0, 0, x, r.bottom, PATCOPY);
                PatBlt(dc, x + dw, 0, r.right - x - dw, r.bottom, PATCOPY);
            }
            if y > 0 {
                PatBlt(dc, 0, 0, r.right, y, PATCOPY);
                PatBlt(dc, 0, y + dh, r.right, r.bottom - y - dh, PATCOPY);
            }
            SelectObject(dc, old);
            // The library keeps decoded pixels in BGRA for zero-copy DIB playback.
            let rows = StretchDIBits(
                dc,
                if s.flip { x + dw - 1 } else { x },
                y,
                if s.flip { -dw } else { dw },
                dh,
                0,
                0,
                w,
                h,
                pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ReleaseDC(self.0, dc);
            if rows <= 0 && !s.flip {
                return Err("Desktop rendering failed".into());
            }
            Ok(())
        }
    }
}
#[cfg(windows)]
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "briefly draws two small swatches on exposed desktop pixels"]
fn visible_desktop_pixels() {
    unsafe {
        for mut d in crate::display::discover() {
            let mut location = None;
            'find: for x in (80..d.w - 10).step_by(67) {
                for y in (65..d.h - 60).step_by(53) {
                    let point = POINT {
                        x: d.x + x,
                        y: d.y + y,
                    };
                    let mut class = [0u16; 64];
                    let n = GetClassNameW(WindowFromPoint(point), class.as_mut_ptr(), 64);
                    if String::from_utf16_lossy(&class[..n as usize]) == "SysListView32" {
                        location = Some(point);
                        break 'find;
                    }
                }
            }
            let p = location.expect("Expose a strip of desktop for the visible test");
            d.x = p.x - 4;
            d.y = p.y - 4;
            d.w = 9;
            d.h = 9;
            let host = Host::new(&d).unwrap();
            ShowWindow(host.0, SW_SHOWNOACTIVATE);
            UpdateWindow(host.0);
            let mut matched = 0;
            for [b, g, r] in [[37u8, 188, 97], [163, 71, 209]] {
                let frame = image::RgbaImage::from_pixel(9, 9, image::Rgba([b, g, r, 255]));
                host.draw(&frame, &Settings::default()).unwrap();
                GdiFlush();
                std::thread::sleep(std::time::Duration::from_millis(130));
                let dc = GetDC(null_mut());
                let actual = GetPixel(dc, p.x, p.y);
                ReleaseDC(null_mut(), dc);
                let expected = u32::from_le_bytes([r, g, b, 0]);
                println!(
                    "{} ({}, {}) expected {expected:06x} seen {actual:06x}",
                    d.id, p.x, p.y
                );
                if actual == expected {
                    matched += 1;
                }
            }
            assert_eq!(matched, 2);
        }
    }
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires an interactive Explorer session"]
fn explorer_host_lifecycle() {
    let host = Host::new(&crate::display::discover()[0]).unwrap();
    let hwnd = host.0;
    unsafe {
        assert_ne!(IsWindow(hwnd), 0);
        assert_eq!(IsWindowVisible(hwnd), 0);
        assert!(!GetParent(hwnd).is_null());
    }
    drop(host);
    assert_eq!(unsafe { IsWindow(hwnd) }, 0);
}

#[cfg(target_os = "linux")]
#[test]
fn player_options() {
    let s = Settings {
        speed: 1.5,
        mute: true,
        cover: false,
        flip: true,
        ..Default::default()
    };
    let args = options(&s);
    assert!(args.contains(&"vf=hflip".into()));
    assert!(args.contains(&"speed=1.5".into()));
    assert!(!args.contains(&"panscan=1".into()));
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires private collection and Explorer"]
fn play_collection() {
    let root = crate::folders::fixtures().join("Collection");
    let mut n = 0;
    for item in crate::folders::scan(&root).unwrap() {
        let p = item.path;
        let clip = std::sync::Arc::new(crate::Clip::read(&p).unwrap());
        assert!(crate::bridge::is_project(&p));
        let mut player = Player::start(
            p,
            Settings::default(),
            clip,
            crate::display::discover().remove(0),
        )
        .unwrap();
        let since = std::time::Instant::now();
        let mut frames = 0;
        while since.elapsed().as_secs() < 45 {
            player.check().unwrap();
            if player.feed.lock().unwrap().latest.take().is_some() {
                frames += 1;
            }
            if frames >= 3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(frames >= 3, "No live frames for {}", item.title);
        player
            .check()
            .unwrap_or_else(|e| panic!("{} {e}", item.title));
        println!("Played {}", item.title);
        n += 1;
    }
    assert_eq!(n, 14);
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires Explorer"]
fn independent_hosts() {
    let mut left = crate::display::discover().remove(0);
    left.w /= 2;
    let mut right = left.clone();
    right.x += left.w;
    let first = Host::new(&left).unwrap();
    let second = Host::new(&right).unwrap();
    unsafe {
        let mut a = RECT::default();
        let mut b = RECT::default();
        assert_ne!(GetWindowRect(first.0, &mut a), 0);
        assert_ne!(GetWindowRect(second.0, &mut b), 0);
        assert_eq!(a.right, b.left);
        assert_eq!(b.left, right.x);
        drop(first);
        assert_ne!(IsWindow(second.0), 0);
    }
}

#[cfg(all(windows, test))]
#[test]
#[ignore = "requires Explorer with raised desktop icons"]
fn repair_covered_monitor_without_reordering_neighbor() {
    let screens = crate::display::discover();
    let first = Host::new(&screens[0]).unwrap();
    if !first.1 {
        return;
    }
    let second = Host::new(screens.last().unwrap()).unwrap();
    unsafe {
        let parent = GetParent(first.0);
        let worker = FindWindowExW(parent, null_mut(), w!("WorkerW"), null());
        let icons = FindWindowExW(parent, null_mut(), w!("SHELLDLL_DefView"), null());
        assert!(!worker.is_null() && !icons.is_null());
        assert_ne!(
            SetWindowPos(
                first.0,
                worker,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE
            ),
            0
        );
        assert_eq!(GetWindow(worker, GW_HWNDNEXT), first.0);
        first.ensure_layer();
        second.ensure_layer();
        first.ensure_layer();
        assert_eq!(GetWindow(icons, GW_HWNDNEXT), first.0);
        assert_eq!(GetWindow(first.0, GW_HWNDNEXT), second.0);
        assert_eq!(IsWindowVisible(first.0), 0);
    }
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "visible GPU color and orientation check"]
fn visible_gpu_surface() -> Result<(), String> {
    unsafe {
        let mut d = crate::display::discover().remove(0);
        let mut exposed = false;
        'scan: for x in (20..d.w - 35).step_by(29) {
            for y in (15..d.h - 45).step_by(31) {
                let mut name = [0u16; 64];
                let n = GetClassNameW(
                    WindowFromPoint(POINT {
                        x: d.x + x,
                        y: d.y + y,
                    }),
                    name.as_mut_ptr(),
                    64,
                );
                if matches!(
                    String::from_utf16_lossy(&name[..n as usize]).as_str(),
                    "SysListView32" | "SHELLDLL_DefView"
                ) {
                    d.x += x;
                    d.y += y;
                    exposed = true;
                    break 'scan;
                }
            }
        }
        d.w = 32;
        d.h = 32;
        let host = Host::new(&d)?;
        println!("Exposed desktop: {exposed}, raised: {}", host.1);
        assert!(
            exposed,
            "Expose part of the desktop to test its composited pixels"
        );
        ShowWindow(host.0, SW_SHOWNOACTIVATE);
        UpdateWindow(host.0);
        crate::native::test_surface(host.0)
    }
}
