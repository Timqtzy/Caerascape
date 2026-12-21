// GNOME Shell 51 owns the Wayland desktop. The bundled extension accepts
// fixed-size BGRA frames over a private, per-login Unix socket.
use image::RgbaImage;
use std::{
    fs,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::Command,
};

const UUID: &str = "caerascape@timqtzy";
pub fn session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("GNOME"))
}

fn socket() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|p| {
            let dir = PathBuf::from(p);
            let hd = dir.join("caerascape-v2.sock");
            if hd.exists() {
                hd
            } else {
                dir.join("caerascape-v1.sock")
            }
        })
        .ok_or_else(|| "GNOME session runtime directory unavailable.".into())
}

// Read in a fresh process. A failed dconf commit can return success and
// leave an optimistic value cached in the writer.
pub fn enabled() -> Result<bool, String> {
    let value = run(Command::new("gjs").args([
        "-c",
        r#"
        const s = new imports.gi.Gio.Settings({schema_id:'org.gnome.shell'});
        print(!s.get_boolean('disable-user-extensions') &&
            s.get_strv('enabled-extensions').includes(ARGV[0]) &&
            !s.get_strv('disabled-extensions').includes(ARGV[0]));
    "#,
        UUID,
    ]))?;
    Ok(value.trim() == "true")
}

pub fn active_status() -> Result<bool, String> {
    run(Command::new("gnome-extensions").args(["list", "--active"]))
        .map(|list| list.lines().any(|line| line.trim() == UUID))
}

fn active() -> bool {
    active_status().unwrap_or(false)
}

pub fn version() -> Result<String, String> {
    run(Command::new("gnome-shell").arg("--version"))
}

pub fn supported(version: &str) -> bool {
    version
        .split_whitespace()
        .any(|s| s.split('.').next() == Some("51"))
}

pub fn installed() -> Option<bool> {
    let data = crate::data_dir();
    let dir = data.parent()?.join("gnome-shell/extensions").join(UUID);
    let js = fs::read_to_string(dir.join("extension.js")).ok()?;
    let meta = fs::read_to_string(dir.join("metadata.json")).ok()?;
    Some(
        js == include_str!("../runtime/gnome/extension.js")
            && meta == include_str!("../runtime/gnome/metadata.json"),
    )
}

fn inactive_message() -> String {
    if !enabled().unwrap_or(false) {
        return "Caerascape Desktop is disabled. Click Apply to display to enable it.".into();
    }
    if active() {
        return "GNOME is running Caerascape Desktop but the connection failed. Switch the extension off and on in Extensions.".into();
    }
    let known = run(Command::new("gnome-extensions").arg("list"))
        .is_ok_and(|list| list.lines().any(|line| line.trim() == UUID));
    if known {
        "GNOME found Caerascape Desktop but it did not start. Check its status in Extensions."
            .into()
    } else {
        "Caerascape Desktop enabled. Sign out of GNOME and back in once to load it.".into()
    }
}

#[cfg(test)]
pub(crate) static TEST_STREAM: std::sync::Mutex<Option<std::io::PipeWriter>> =
    std::sync::Mutex::new(None);

pub fn connect() -> Result<(UnixStream, (u32, u32)), String> {
    let path = socket()?;
    let size = if path.ends_with("caerascape-v2.sock") {
        (1920, 1080)
    } else {
        (1600, 900)
    };
    let socket = UnixStream::connect(path).map_err(|_| inactive_message())?;
    socket
        .set_write_timeout(Some(std::time::Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    Ok((socket, size))
}

fn install_files(data: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let dir = data.join("gnome-shell/extensions").join(UUID);
    fs::create_dir_all(&dir)?;
    for (name, contents) in [
        (
            "extension.js",
            include_str!("../runtime/gnome/extension.js"),
        ),
        (
            "metadata.json",
            include_str!("../runtime/gnome/metadata.json"),
        ),
    ] {
        let file = dir.join(name);
        if fs::read_to_string(&file).is_ok_and(|s| s == contents) {
            continue;
        }
        let tmp = dir.join(format!(".{name}.{}", std::process::id()));
        let mut f = fs::File::create_new(&tmp)?;
        let result = f
            .write_all(contents.as_bytes())
            .and_then(|_| fs::rename(&tmp, &file));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
    }
    Ok(())
}

fn run(cmd: &mut Command) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("{:?}: {e}", cmd.get_program()))?;
    if String::from_utf8_lossy(&out.stderr).contains("failed to commit changes to dconf") {
        return Err(
            "GNOME could not save settings. Run Caerascape from your desktop terminal and retry."
                .into(),
        );
    }
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub const WAITING: &str = "Wallpaper saved. Sign out of GNOME and back in once, then reopen Caerascape to start playback.";

pub fn listening() -> bool {
    #[cfg(test)]
    if TEST_STREAM.lock().unwrap().is_some() {
        return true;
    }
    use std::os::unix::fs::FileTypeExt;
    socket().is_ok_and(|path| {
        path.symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
    })
}

#[derive(PartialEq, Debug)]
pub enum Setup {
    Ready,
    NextLogin,
}

pub fn setup() -> Result<Setup, String> {
    if !supported(&version()?) {
        return Err(
            "The bundled extension requires GNOME Shell 51. Use Set still wallpaper instead."
                .into(),
        );
    }
    let dir = crate::data_dir();
    install_files(dir.parent().ok_or("Missing user data directory")?).map_err(|e| e.to_string())?;
    run(Command::new("gjs").args(["-c", include_str!("../runtime/gnome/setup.js")]))?;
    if !enabled()? {
        return Err("Extension files installed, but GNOME did not save activation. Run ./target/release/caerascape --setup-gnome from your desktop terminal.".into());
    }
    // GNOME discovers new user extensions at login. Already known extensions
    // can become active asynchronously when the enabled list changes.
    let known = run(Command::new("gnome-extensions").arg("list"))
        .is_ok_and(|list| list.lines().any(|line| line.trim() == UUID));
    if known {
        for _ in 0..10 {
            if listening() && active() {
                return Ok(Setup::Ready);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        return Err(inactive_message());
    }
    Ok(Setup::NextLogin)
}

pub fn still(
    path: &Path,
    clip: &crate::Clip,
    settings: &crate::Settings,
) -> Result<String, String> {
    // A native package may keep only a small JPEG cover in the browser.
    let mut frame = if crate::ext(path) == "pkg" && clip.live.is_none() {
        let mut frame = crate::scene::blank();
        crate::media::Live::load(path)?.render(0., &mut frame)?;
        frame
    } else {
        clip.get(0).ok_or("No frame available")?.clone()
    };
    crate::controls::filter(&mut frame, settings);
    for px in frame.pixels_mut() {
        px.0.swap(0, 2);
    }
    let dir = crate::data_dir();
    let target = dir.join("gnome-background.png");
    let tmp = dir.join("gnome-background-new.png");
    frame.save(&tmp).map_err(|e| e.to_string())?;
    fs::rename(tmp, &target).map_err(|e| e.to_string())?;
    run(Command::new("gjs")
        .args([
            "-c",
            r#"
        const {Gio} = imports.gi;
        const settings = new Gio.Settings({schema_id:'org.gnome.desktop.background'});
        const uri = Gio.File.new_for_path(ARGV[0]).get_uri();
        settings.delay();
        for (const key of ['picture-uri', 'picture-uri-dark'])
            if (!settings.set_string(key, uri)) throw new Error('Desktop wallpaper setting locked');
        settings.apply();
        Gio.Settings.sync();
    "#,
        ])
        .arg(target))?;
    Ok("Set a still wallpaper for GNOME light and dark modes.".into())
}

pub fn fit(img: &RgbaImage, cover: bool, (width, height): (u32, u32)) -> RgbaImage {
    use image::imageops::{self, FilterType};
    let scale_x = width as f64 / img.width() as f64;
    let scale_y = height as f64 / img.height() as f64;
    if cover {
        let scale = scale_x.max(scale_y);
        let w = (width as f64 / scale).round().max(1.) as u32;
        let h = (height as f64 / scale).round().max(1.) as u32;
        let cropped = imageops::crop_imm(img, (img.width() - w) / 2, (img.height() - h) / 2, w, h);
        imageops::resize(&*cropped, width, height, FilterType::Triangle)
    } else {
        let scale = scale_x.min(scale_y);
        let w = (img.width() as f64 * scale).round().max(1.) as u32;
        let h = (img.height() as f64 * scale).round().max(1.) as u32;
        let resized = imageops::resize(img, w, h, FilterType::Triangle);
        let mut frame = RgbaImage::from_pixel(width, height, image::Rgba([0, 0, 0, 255]));
        imageops::replace(
            &mut frame,
            &resized,
            ((width - w) / 2).into(),
            ((height - h) / 2).into(),
        );
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires GNOME 51 tools, an isolated keyfile session and CAERASCAPE_TEST_PKG"]
    fn apply_and_reopen() {
        use crate::{App, Context};
        use std::io::Read;
        assert_eq!(std::env::var("GSETTINGS_BACKEND").as_deref(), Ok("keyfile"));
        let root = std::env::var_os("CAERASCAPE_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap();
        assert!(root.starts_with(std::env::temp_dir()));
        for key in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR"] {
            assert_eq!(
                std::env::var_os(key).map(PathBuf::from).as_ref(),
                Some(&root)
            );
        }
        assert!(session());
        let pkg = PathBuf::from(std::env::var_os("CAERASCAPE_TEST_PKG").unwrap());
        let config = root.join("test-library.json");
        let open = || {
            App::from_config(
                &Context::default(),
                vec![pkg.clone()],
                false,
                config.clone(),
            )
        };
        let mut app = open();
        app.play(0, pkg.clone(), false).unwrap();
        assert!(enabled().unwrap());
        assert_eq!(app.message, WAITING);
        assert!(app.playing.is_empty());
        drop(app);

        // An early reopen before login must keep the request queued.
        let waiting = open();
        assert!(waiting.playing.is_empty());
        assert_eq!(waiting.lib.pending_gnome.unwrap().path, pkg);

        let (mut rx, tx) = std::io::pipe().unwrap();
        let (sent, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut pixels = vec![0; 2 * 1920 * 1080 * 4];
            rx.read_exact(&mut pixels).unwrap();
            sent.send(pixels).unwrap();
        });
        *TEST_STREAM.lock().unwrap() = Some(tx);
        let app = open();
        assert!(app.lib.pending_gnome.is_none());
        assert_eq!(app.playing["ALL"].path, pkg);
        let pixels = received
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(pixels.chunks_exact(4).any(|p| p[0] != 0));
        let (a, b) = pixels.split_at(pixels.len() / 2);
        assert!(a != b, "identical consecutive frames");
        let frames = app.playing["ALL"].desktop.frames.as_ref().unwrap();
        assert!(frames.load(std::sync::atomic::Ordering::Relaxed) >= 1);
        if let Some(output) = std::env::var_os("CAERASCAPE_TEST_FRAME_OUTPUT") {
            use std::io::Write;
            fs::File::create_new(output)
                .unwrap()
                .write_all(&pixels)
                .unwrap();
        }
        drop(app);
        let saved: crate::Library = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        assert!(saved.pending_gnome.is_none());
        assert_eq!(saved.displays["ALL"].applied.as_ref().unwrap().path, pkg);

        // Simulate login before the desktop bridge becomes available.
        let dir = crate::data_dir();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("library.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        crate::startup::set_enabled(true).unwrap();
        assert!(crate::startup::enabled());
        let player = std::thread::spawn(move || crate::startup::background(vec![pkg]));
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!player.is_finished());
        let (mut input, output) = std::io::pipe().unwrap();
        let (ready, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut frame = vec![0; 1920 * 1080 * 4];
            input.read_exact(&mut frame).unwrap();
            ready.send(frame.iter().any(|v| *v != 0)).unwrap();
            std::io::copy(&mut input, &mut std::io::sink()).unwrap();
        });
        *TEST_STREAM.lock().unwrap() = Some(output);
        assert!(
            received
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
        );
        let _manager = crate::startup::manager(&dir).unwrap();
        player.join().unwrap().unwrap();
        crate::startup::set_enabled(false).unwrap();
        assert!(!crate::startup::enabled());
    }

    #[test]
    fn bundled_extension() {
        let root = std::env::temp_dir().join(format!("caerascape-shell-{}", std::process::id()));
        install_files(&root).unwrap();
        install_files(&root).unwrap();
        let path = root.join("gnome-shell/extensions").join(UUID);
        let meta: serde_json::Value =
            serde_json::from_slice(&fs::read(path.join("metadata.json")).unwrap()).unwrap();
        assert_eq!(meta["uuid"], UUID);
        assert!(path.join("extension.js").is_file());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn frame_shape() {
        let img = RgbaImage::from_pixel(20, 30, image::Rgba([1, 2, 3, 255]));
        let full = fit(&img, true, (1600, 900));
        let boxed = fit(&img, false, (1920, 1080));
        assert_eq!(boxed.dimensions(), (1920, 1080));
        assert_eq!(full.dimensions(), (1600, 900));
        assert_eq!(full.get_pixel(0, 0)[0], 1);
        assert_eq!(boxed.get_pixel(0, 0)[0], 0);
        assert_eq!(boxed.get_pixel(800, 450)[0], 1);
    }
}
