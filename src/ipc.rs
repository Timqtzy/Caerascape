//! Private, inherited pipes. Only the tray process owns players and writes
//! library.json. The manager can exit at any time without affecting playback.
use super::*;
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
pub static PARENT: AtomicU32 = AtomicU32::new(0);
pub fn client() -> bool {
    PARENT.load(Ordering::Relaxed) != 0
}
pub fn init_client() -> io::Result<()> {
    let id = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .filter(|id| *id != 0)
        .ok_or_else(|| io::Error::other("Start Caerascape without --manager"))?;
    PARENT.store(id, Ordering::Relaxed);
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Poll {
        screen: String,
        preview: bool,
        pointer: Option<bridge::Pointer>,
    },
    Play(String, Box<Assignment>, bool),
    Stop(String),
    Save(Box<Library>),
}
#[derive(Serialize, Deserialize)]
struct State {
    id: String,
    saved: Assignment,
    paused: bool,
    native: bool,
    frames: Option<u64>,
}
#[derive(Serialize, Deserialize, Default)]
struct Reply {
    error: String,
    displays: Vec<display::Display>,
    active: Vec<State>,
    image: bool,
}
fn exchange(req: Request) -> io::Result<(Reply, Option<ColorImage>)> {
    let mut writer = io::stdout().lock();
    let mut line = serde_json::to_vec(&req)?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()?;
    let mut reader = io::stdin().lock();
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let reply: Reply = serde_json::from_str(&line)?;
    let image = if reply.image {
        let mut rgba = vec![0u8; 800 * 450 * 4];
        reader.read_exact(&mut rgba)?;
        Some(ColorImage::from_rgba_premultiplied([800, 450], &rgba))
    } else {
        None
    };
    Ok((reply, image))
}
pub fn send(req: Request) -> Result<(), String> {
    let (r, _) = exchange(req).map_err(|e| e.to_string())?;
    if r.error.is_empty() {
        Ok(())
    } else {
        Err(r.error)
    }
}
pub fn save(lib: &Library) -> Result<(), String> {
    send(Request::Save(Box::new(lib.clone())))
}
pub fn poll(app: &mut App, ctx: &Context) -> io::Result<()> {
    let key = app.key();
    let (preview, pointer) = app
        .playing
        .get(&key)
        .map(|a| {
            let feed = a.desktop.feed.lock().unwrap();
            (
                feed.preview_until.is_some_and(|t| t > Instant::now()),
                feed.pointer,
            )
        })
        .unwrap_or_default();
    ctx.request_repaint_after(Duration::from_millis(350));
    if pointer.is_none() && Instant::now() < app.scan_at {
        return Ok(());
    }
    app.scan_at = Instant::now() + Duration::from_millis(if preview { 65 } else { 200 });
    let (reply, mut image) = exchange(Request::Poll {
        screen: key.clone(),
        preview,
        pointer,
    })?;
    if !reply.error.is_empty() {
        app.message = reply.error;
    }
    if !reply.displays.is_empty() && reply.displays != app.displays {
        app.apply_layout(reply.displays);
    }
    app.playing
        .retain(|id, _| reply.active.iter().any(|s| &s.id == id));
    for state in reply.active {
        let Some(profile) = app.lib.displays.get_mut(&state.id) else {
            continue;
        };
        let path = state.saved.path.clone();
        profile.applied = Some(state.saved);
        if app.playing.get(&state.id).is_some_and(|a| a.path != path) {
            app.playing.remove(&state.id);
        }
        let a = app
            .playing
            .entry(state.id.clone())
            .or_insert_with(|| Active {
                texture: None,
                desktop: Player::proxy(),
                clip: Arc::new(Clip::placeholder()),
                path,
                since: Instant::now(),
                rotating: false,
            });
        if let Some(count) = state.frames {
            let n = a.desktop.frames.get_or_insert_with(Default::default);
            if count < n.load(Ordering::Relaxed) {
                a.since = Instant::now();
            }
            n.store(count, Ordering::Relaxed);
        } else {
            a.desktop.frames = None;
        }
        let mut feed = a.desktop.feed.lock().unwrap();
        feed.native = state.native;
        feed.paused = state.paused;
        if state.id == key {
            feed.latest = image.take();
        }
    }
    Ok(())
}
fn handle(app: &mut App, req: Request, reply: &mut Reply) -> Result<Option<ColorImage>, String> {
    match req {
        Request::Poll {
            screen,
            preview,
            pointer,
        } => {
            reply.displays = app.displays.clone();
            reply.error = std::mem::take(&mut app.message);
            let mut image = None;
            for (id, a) in &app.playing {
                let mut feed = a.desktop.feed.lock().unwrap();
                if *id == screen && preview {
                    feed.preview_until = Some(Instant::now() + Duration::from_millis(240));
                    feed.pointer = pointer;
                    image = feed.latest.take();
                } else {
                    feed.pointer = None;
                    feed.preview_until = None;
                    feed.latest = None;
                }
                if let Some(saved) = app.lib.displays[id].applied.clone() {
                    reply.active.push(State {
                        id: id.clone(),
                        saved,
                        paused: feed.paused,
                        native: feed.native,
                        frames: a.desktop.frames.as_ref().map(|v| v.load(Ordering::Relaxed)),
                    });
                }
            }
            return Ok(image);
        }
        Request::Play(id, saved, rotate) => {
            let index = app
                .displays
                .iter()
                .position(|d| d.id == id)
                .ok_or("Monitor disconnected")?;
            app.start(index, *saved, rotate, !rotate)?;
        }
        Request::Stop(id) => app.stop(&id),
        Request::Save(mut lib) => {
            // A playlist or hotplug may have advanced between two GUI polls.
            for (id, profile) in &app.lib.displays {
                lib.displays
                    .entry(id.clone())
                    .or_insert_with(|| profile.clone())
                    .applied = profile.applied.clone();
            }
            let changed = app.lib.options != lib.options;
            app.lib = *lib;
            app.persist();
            if changed {
                app.reload_players();
            }
        }
    }
    Ok(None)
}
struct Manager {
    child: Child,
    replies: mpsc::SyncSender<(Reply, Option<ColorImage>)>,
    requests: mpsc::Receiver<Request>,
}
impl Manager {
    fn launch() -> io::Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg("--manager")
            .arg(std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (tx, requests) = mpsc::sync_channel(1);
        // Never block the tray message queue on a manager that is suspended
        // or stopped halfway through receiving a preview.
        let (replies, rx) = mpsc::sync_channel::<(Reply, Option<ColorImage>)>(1);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { break };
                let Ok(req) = serde_json::from_str(&line) else {
                    break;
                };
                if tx.send(req).is_err() {
                    break;
                }
                tray::wake();
                let Ok((reply, image)) = rx.recv() else { break };
                let Ok(mut bytes) = serde_json::to_vec(&reply) else {
                    break;
                };
                bytes.push(b'\n');
                if input.write_all(&bytes).is_err() {
                    break;
                }
                if let Some(frame) = image
                    && input
                        .write_all(bytemuck::cast_slice(&frame.pixels))
                        .is_err()
                {
                    break;
                }
            }
            tray::wake();
        });
        Ok(Self {
            child,
            replies,
            requests,
        })
    }
    fn update(&mut self, app: &mut App) -> io::Result<bool> {
        if self.child.try_wait()?.is_some() {
            return Ok(false);
        }
        match self.requests.try_recv() {
            Ok(req) => {
                let mut reply = Reply::default();
                let image = handle(app, req, &mut reply).unwrap_or_else(|e| {
                    reply.error = e;
                    None
                });
                reply.image = image.is_some();
                if self.replies.try_send((reply, image)).is_err() {
                    return Ok(false);
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => return Ok(false),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        Ok(true)
    }
    fn show(&self) {
        unsafe extern "system" fn find(hwnd: *mut std::ffi::c_void, pid: isize) -> i32 {
            unsafe {
                let mut owner = 0;
                GetWindowThreadProcessId(hwnd, &mut owner);
                if owner == pid as u32 && IsWindowVisible(hwnd) != 0 {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_RESTORE);
                    }
                    SetForegroundWindow(hwnd);
                    return 0;
                }
                1
            }
        }
        unsafe {
            EnumWindows(Some(find), self.child.id() as isize);
        }
    }
}
pub fn serve(app: &mut App, ctx: &Context) -> io::Result<()> {
    let mut manager = None::<Manager>;
    let mut show = std::env::args().nth(1).as_deref() != Some("--tray");
    loop {
        if let Some(gui) = manager.as_mut()
            && !gui.update(app).unwrap_or(false)
        {
            manager = None;
            for active in app.playing.values() {
                let mut f = active.desktop.feed.lock().unwrap();
                f.pointer = None;
                f.preview_until = None;
                f.latest = None;
            }
        }
        if show {
            match &manager {
                Some(gui) => gui.show(),
                None => match Manager::launch() {
                    Ok(gui) => manager = Some(gui),
                    Err(e) => app.event(1, &format!("Cannot launch manager: {e}")),
                },
            }
        }
        let tray = app.tray.as_ref().unwrap();
        show = !tray.wait();
        if tray.quitting() {
            break;
        }
        app.maintain(ctx);
        app.tick(ctx);
    }
    Ok(())
}

#[test]
#[ignore = "private local project and a hidden desktop window"]
fn manager_commands() -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("caerascape-manager-{}", std::process::id()));
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let cfg = root.join("ipc.json");
    let path = crate::folders::fixtures().join("Collection/3854448174/project.json")
        .canonicalize()
        .unwrap();
    let ctx = Context::default();
    let mut app = App::from_config(&ctx, vec![path.clone()], true, cfg.clone(), None);
    let id = app.key();
    let mut old = app.lib.clone();
    old.displays.get_mut(&id).unwrap().applied = None;
    let item = Assignment {
        path: path.clone(),
        settings: Settings::default(),
    };
    let req = Request::Play(id.clone(), Box::new(item), false);
    let mut reply = Reply::default();
    handle(
        &mut app,
        serde_json::from_slice(&serde_json::to_vec(&req).unwrap()).unwrap(),
        &mut reply,
    )?;
    let start = app.playing[&id].since;
    handle(&mut app, Request::Save(Box::new(old)), &mut reply)?;
    assert_eq!(app.lib.displays[&id].applied.as_ref().unwrap().path, path);
    assert_eq!(app.playing[&id].since, start);
    let poll = || Request::Poll {
        screen: id.clone(),
        preview: true,
        pointer: Some((800, 450, true)),
    };
    handle(&mut app, poll(), &mut reply)?;
    assert_eq!(
        app.playing[&id].desktop.feed.lock().unwrap().pointer,
        Some((800, 450, true))
    );
    let mut preview = None;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(50));
        preview = handle(&mut app, poll(), &mut Reply::default())?;
        if preview.is_some() {
            break;
        }
    }
    let frame = preview.unwrap();
    assert_eq!(frame.size, [800, 450]);
    assert!(frame.pixels.iter().any(|v| v != &frame.pixels[0]));
    handle(&mut app, Request::Stop(id.clone()), &mut reply)?;
    assert!(app.playing.is_empty() && app.lib.displays[&id].applied.is_none());
    drop(app);
    std::fs::remove_file(cfg).unwrap();
    std::fs::remove_dir(root).unwrap();
    Ok(())
}
