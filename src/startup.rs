// Linux desktop sessions launch this user's player after graphical sign-in.
use crate::{App, Context, data_dir, gnome};
use std::{
    env,
    fs::{self, File, TryLockError},
    io::{self, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn entry() -> io::Result<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| io::Error::other("No user configuration directory"))?;
    Ok(base.join("autostart/caerascape.desktop"))
}

fn desktop_file(exe: &Path) -> io::Result<String> {
    let path = exe
        .to_str()
        .filter(|s| !s.contains(['\r', '\n', '\t']))
        .ok_or_else(|| io::Error::other("Invalid Caerascape executable path"))?;
    // Desktop Entry strings are unescaped before Exec quoting and field codes.
    let mut quoted = String::new();
    for ch in path.chars() {
        match ch {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push_str(r"\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            _ => quoted.push(ch),
        }
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=Caerascape\nComment=Restore saved wallpapers in the background\nExec=\"{quoted}\" --background\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
    ))
}

pub fn enabled() -> bool {
    entry().and_then(fs::read_to_string).is_ok_and(|data| {
        data.lines()
            .any(|line| line.starts_with("Exec=") && line.ends_with(" --background"))
            && !data.lines().any(|line| {
                matches!(
                    line.trim(),
                    "Hidden=true" | "X-GNOME-Autostart-enabled=false"
                )
            })
    })
}

pub fn set_enabled(enable: bool) -> io::Result<()> {
    let file = entry()?;
    if !enable {
        return match fs::remove_file(file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let text = desktop_file(&env::current_exe()?)?;
    fs::create_dir_all(file.parent().unwrap())?;
    let temp = file.with_extension(format!("tmp.{}", std::process::id()));
    let mut output = File::create_new(&temp)?;
    let result = output
        .write_all(text.as_bytes())
        .and_then(|_| fs::rename(&temp, &file));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn lock(dir: &Path, name: &str) -> io::Result<Option<File>> {
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(name))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

// The manager requests ownership before loading the library. The background
// process releases playback only after its render threads have stopped.
pub fn manager(dir: &Path) -> io::Result<(File, File)> {
    let manager = match lock(dir, "manager.lock")? {
        Some(lock) => lock,
        None => {
            // A background player briefly probes this lock between frames.
            thread::sleep(Duration::from_millis(40));
            lock(dir, "manager.lock")?
                .ok_or_else(|| io::Error::other("Caerascape is already open"))?
        }
    };
    let start = Instant::now();
    loop {
        if let Some(player) = lock(dir, "playback.lock")? {
            return Ok((manager, player));
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(io::Error::other("Background player is still shutting down"));
        }
        thread::sleep(Duration::from_millis(80));
    }
}

fn requested(app: &App) -> bool {
    (gnome::session() && app.lib.pending_gnome.is_some())
        || app
            .displays
            .iter()
            .any(|d| app.lib.displays[&d.id].applied.is_some())
}

pub fn background(paths: Vec<PathBuf>) -> io::Result<()> {
    let dir = data_dir();
    let Some(_player) = lock(&dir, "playback.lock")? else {
        return Ok(());
    };
    if lock(&dir, "manager.lock")?.is_none() {
        return Ok(());
    }
    let ctx = Context::default();
    let mut app = App::new(&ctx, paths, true);
    let mut retry = Instant::now();
    let mut delay = 1;
    loop {
        if lock(&dir, "manager.lock")?.is_none() {
            return Ok(());
        }
        if !requested(&app) {
            return Ok(());
        }
        app.tick(&ctx);
        let missing = app
            .displays
            .iter()
            .any(|d| app.lib.displays[&d.id].applied.is_some() && !app.playing.contains_key(&d.id));
        if app.playing.is_empty() || missing {
            if Instant::now() >= retry && (!gnome::session() || gnome::listening()) {
                app.message.clear();
                app.restore();
                if !app.message.is_empty() {
                    eprintln!("Caerascape: {}", app.message);
                }
                retry = Instant::now() + Duration::from_secs(delay);
                delay = (delay * 2).min(60);
            }
        } else {
            delay = 1;
            retry = Instant::now();
        }
        thread::sleep(Duration::from_millis(350));
    }
}

pub fn resume_after_close() -> io::Result<()> {
    if enabled() {
        Command::new(env::current_exe()?)
            .arg("--background")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes_executable() {
        let text = desktop_file(Path::new("/home/A B/100%/caerascape")).unwrap();
        assert!(text.contains("Exec=\"/home/A B/100%%/caerascape\" --background\n"));
        assert!(desktop_file(Path::new("/tmp/a\nBad=true")).is_err());
    }
    #[test]
    fn manager_takes_ownership() {
        let dir = env::temp_dir().join(format!("caera-ownership-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let player = lock(&dir, "playback.lock").unwrap().unwrap();
        let path = dir.clone();
        let worker = thread::spawn(move || {
            for _ in 0..100 {
                if lock(&path, "manager.lock").unwrap().is_none() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            drop(player);
        });
        let guard = manager(&dir).unwrap();
        worker.join().unwrap();
        assert!(lock(&dir, "playback.lock").unwrap().is_none());
        assert!(manager(&dir).is_err());
        drop(guard);
        assert!(lock(&dir, "playback.lock").unwrap().is_some());
        fs::remove_dir_all(dir).unwrap();
    }
}
