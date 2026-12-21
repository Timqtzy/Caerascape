// Read-only checks. Never connect to the live stream to probe it: a new
// connection would replace the wallpaper that is currently playing.
use crate::{Library, workshop};
use eframe::egui::{self, Ui};
use std::{collections::BTreeSet, path::PathBuf, thread};

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Ready,
    Missing,
    Action,
    Off,
    Unknown,
}
use State::*;

impl State {
    fn label(self) -> &'static str {
        match self {
            Ready => "Ready",
            Missing => "Missing",
            Action => "Action needed",
            Off => "Off",
            Unknown => "Not verified",
        }
    }
}
struct Check {
    name: &'static str,
    state: State,
    detail: String,
}
#[derive(Default)]
struct Group(Vec<Check>);
impl Group {
    fn add(&mut self, name: &'static str, state: State, detail: impl Into<String>) {
        self.0.push(Check {
            name,
            state,
            detail: detail.into(),
        });
    }
    fn show(&self, ui: &mut Ui) {
        for row in &self.0 {
            ui.horizontal(|ui| {
                let color = match row.state {
                    Ready => egui::Color32::from_rgb(133, 224, 180),
                    Missing | Action => egui::Color32::from_rgb(255, 194, 120),
                    _ => ui.visuals().weak_text_color(),
                };
                ui.add_sized(
                    [116., 20.],
                    egui::Label::new(egui::RichText::new(row.state.label()).color(color))
                        .halign(egui::Align::Min),
                );
                ui.strong(row.name);
            });
            ui.label(&row.detail);
            ui.separator();
        }
    }
}

#[derive(Default)]
pub struct Report {
    engine: Group,
    optional: Group,
    library: Group,
}
impl Report {
    fn summary(&self) -> String {
        let total = self.engine.0.len();
        let ready = self.engine.0.iter().filter(|c| c.state == Ready).count();
        format!("{ready} of {total} playback checks passed")
    }

    pub fn text(&self) -> String {
        let mut lines = vec![
            format!(
                "Caerascape {} · {} · {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
            self.summary(),
        ];
        for (name, group) in [
            ("Playback", &self.engine),
            ("Optional features", &self.optional),
            ("Wallpaper files", &self.library),
        ] {
            lines.push(format!("\n{name}"));
            for check in &group.0 {
                lines.push(format!(
                    "{} · {} · {}",
                    check.state.label(),
                    check.name,
                    check.detail
                ));
            }
        }
        lines.join("\n")
    }

    fn scan(
        ids: BTreeSet<u64>,
        mut roots: Vec<PathBuf>,
        saved: Vec<PathBuf>,
        pending: bool,
    ) -> Self {
        let mut report = Self::default();
        match crate::native::check_graphics() {
            Ok(version) if crate::native::software_renderer(&version) => report.engine.add(
                "Scene renderer",
                Action,
                format!("{version}. Software rendering uses CPU and system RAM for scenes. Check GPU driver access or reduce FPS and texture resolution."),
            ),
            Ok(version) => report.engine.add("Scene renderer", Ready, version),
            Err(reason) => report.engine.add(
                "Scene renderer",
                Unknown,
                format!("{reason}. Check the graphics driver and desktop OpenGL 3.3 support."),
            ),
        }
        report.platform();
        let steam = workshop::steam();
        let found = !steam.libraries.is_empty();
        report.optional.add(
            "Steam libraries",
            if found { Ready } else { Missing },
            if found {
                "Steam library detected. Local projects also work offline."
            } else {
                "Use Workshop → Add folder for a custom library or local collection."
            },
        );
        roots.push(workshop::local_root());
        roots.extend(workshop::portable());
        let items = workshop::scan_roots(&steam.libraries, &roots);
        let available = items
            .iter()
            .filter(|i| i.media.as_ref().is_some_and(|p| p.is_file()))
            .count();
        let local_ids: BTreeSet<u64> = items
            .iter()
            .filter_map(|item| item.id.parse().ok())
            .collect();
        report.library.add(
            "Workshop projects",
            if items.is_empty() {
                Off
            } else if available < items.len() {
                Action
            } else {
                Ready
            },
            format!(
                "{available} of {} projects have a supported local source. {}",
                items.len(),
                if available < items.len() {
                    "Check for missing files or unsupported project types."
                } else if items.is_empty() {
                    "Add a folder or download a project in Workshop."
                } else {
                    ""
                }
            )
            .trim(),
        );
        report.subscriptions(&ids, &local_ids);
        let absent = saved.iter().filter(|p| !p.is_file()).count();
        let (state, message) = if pending {
            (
                Action,
                "GNOME setup pending. Sign out and back in to try playback.".into(),
            )
        } else if absent > 0 {
            (
                Missing,
                format!(
                    "{absent} saved wallpaper files are unavailable. Reconnect the drive or apply a replacement."
                ),
            )
        } else if saved.is_empty() {
            (
                Off,
                "Select a wallpaper and click Apply to display to save it.".into(),
            )
        } else {
            (
                Ready,
                format!("All saved wallpaper paths are available ({}).", saved.len()),
            )
        };
        report.library.add("Saved wallpapers", state, message);
        report
    }

    fn subscriptions(&mut self, ids: &BTreeSet<u64>, local: &BTreeSet<u64>) {
        if ids.is_empty() {
            return;
        }
        let missing = ids.difference(local).collect::<Vec<_>>();
        let mut text = format!(
            "{} of {} imported items found locally.",
            ids.len() - missing.len(),
            ids.len()
        );
        if !missing.is_empty() {
            let list = missing
                .iter()
                .take(8)
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let rest = if missing.len() > 8 {
                format!(" and {} more", missing.len() - 8)
            } else {
                String::new()
            };
            text.push_str(&format!(
                " Missing IDs include {list}{rest}. Open Workshop → Subscriptions to download."
            ));
        }
        self.library.add(
            "Imported subscription links",
            if missing.is_empty() { Ready } else { Action },
            text,
        );
    }

    fn startup(&mut self, enabled: bool) {
        self.optional.add(
            "Start at sign-in",
            if enabled { Ready } else { Off },
            if enabled {
                "Automatic wallpaper startup is enabled."
            } else {
                "Enable automatic startup in Settings → General."
            },
        );
    }

    #[cfg(windows)]
    fn platform(&mut self) {
        use windows_sys::{Win32::UI::WindowsAndMessaging::FindWindowW, core::w};
        let explorer = unsafe { !FindWindowW(w!("Progman"), std::ptr::null()).is_null() };
        self.engine.add(
            "Windows desktop",
            if explorer { Ready } else { Action },
            if explorer {
                "Explorer desktop detected. Wallpaper integration is built in."
            } else {
                "Restart Windows Explorer and check again."
            },
        );
        self.startup(crate::tray::enabled());
    }

    #[cfg(target_os = "linux")]
    fn platform(&mut self) {
        use crate::gnome;
        if gnome::session() {
            let version = gnome::version();
            match version {
                Ok(v) if gnome::supported(&v)=>self.engine.add("GNOME Wayland",Ready,v.trim()),
                Ok(v)=>self.engine.add("GNOME Wayland",Action,format!("{} detected. Live playback requires GNOME Shell 51. Use Set still wallpaper.",v.trim())),
                Err(_)=>self.engine.add("GNOME Wayland",Unknown,"Could not check the installed GNOME Shell version."),
            }
            self.engine.program(
                "GNOME JavaScript runtime",
                "gjs",
                "Install GJS to enable the desktop extension.",
            );
            let (state, detail) = match gnome::installed() {
                None => (
                    Missing,
                    "Click Apply to display to install the bundled extension.",
                ),
                Some(false) => (
                    Action,
                    "Extension files differ from this build. Run caerascape --setup-gnome, then sign out and back in.",
                ),
                Some(true) => (Ready, "The bundled extension files are installed."),
            };
            self.engine.add("Caerascape Desktop", state, detail);
            let (state, detail) = activation(
                gnome::enabled().ok(),
                gnome::active_status().ok(),
                gnome::listening(),
            );
            self.engine.add("Desktop connection", state, detail);
            self.optional.program(
                "Video playback",
                "ffmpeg",
                "Install FFmpeg for video wallpapers.",
            );
        } else if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            if desktop.split(':').any(|v| v.eq_ignore_ascii_case("KDE")) {
                self.engine.add("KDE Wayland",Action,"Live playback is unsupported in this session. Use a supported Wayland desktop or X11.");
            } else {
                self.engine.program(
                    "Wayland playback",
                    "mpvpaper",
                    "Install mpvpaper with libmpv on a wlroots desktop.",
                );
            }
        } else if std::env::var_os("DISPLAY").is_some() {
            self.engine.program(
                "X11 desktop",
                "xwinwrap",
                "Install xwinwrap and make it available on PATH.",
            );
            self.engine.program(
                "X11 playback",
                "mpv",
                "Install mpv and make it available on PATH.",
            );
            self.optional.program(
                "Monitor detection",
                "xrandr",
                "Install xrandr to select displays individually.",
            );
        } else {
            self.engine.add(
                "Desktop session",
                Unknown,
                "Run the check from your graphical desktop.",
            );
        }
        self.startup(crate::startup::enabled());
        let audio = std::process::Command::new("ldconfig").arg("-p").output();
        match audio {
            Ok(out) if out.status.success() => {
                if String::from_utf8_lossy(&out.stdout).contains("libpulse-simple.so.0 ") {
                    self.optional
                        .add("Project audio", Ready, "PulseAudio client library found.");
                } else {
                    self.optional.add(
                        "Project audio",
                        Missing,
                        "Install the PulseAudio client library for project sound.",
                    );
                }
            }
            _ => self.optional.add(
                "Project audio",
                Unknown,
                "Could not check the system library cache.",
            ),
        }
        self.optional.program(
            "Storage optimizer tool",
            "btrfs",
            "Install btrfs-progs for optional compression on Btrfs.",
        );
    }
}

#[cfg(target_os = "linux")]
fn activation(enabled: Option<bool>, active: Option<bool>, socket: bool) -> (State, &'static str) {
    match (enabled, active, socket) {
        (_, Some(true), true) => (
            Ready,
            "GNOME reports the extension active and its playback socket is present.",
        ),
        (Some(false), _, _) => (
            Action,
            "Enable user extensions in GNOME Extensions and click Apply to display.",
        ),
        (_, Some(true), false) => (
            Action,
            "The extension is active but its socket is missing. Toggle Caerascape Desktop in Extensions.",
        ),
        (Some(true), Some(false), _) => (
            Action,
            "Enabled but inactive. Sign out and back in once, then check GNOME Extensions.",
        ),
        _ => (
            Unknown,
            "Could not verify the running extension. Check Caerascape Desktop in GNOME Extensions.",
        ),
    }
}

#[cfg(target_os = "linux")]
impl Group {
    fn program(&mut self, name: &'static str, bin: &str, hint: &str) {
        use std::os::unix::fs::PermissionsExt;
        let found = std::env::var_os("PATH").is_some_and(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                dir.join(bin)
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
        });
        if found {
            self.add(name, Ready, format!("{bin} found on PATH."));
        } else {
            self.add(name, Missing, hint);
        }
    }
}

impl Library {
    fn engine_check(&self) -> impl FnOnce() -> Report + Send + 'static {
        let ids = self.workshop_ids.clone();
        let roots = self.roots.clone();
        let saved = self
            .displays
            .values()
            .filter_map(|p| p.applied.as_ref().map(|a| a.path.clone()))
            .collect();
        #[cfg(target_os = "linux")]
        let pending = crate::gnome::session() && self.pending_gnome.is_some();
        #[cfg(not(target_os = "linux"))]
        let pending = false;
        move || Report::scan(ids, roots, saved, pending)
    }
    pub fn engine_report(&self) -> Report {
        self.engine_check()()
    }
}

#[derive(Default)]
pub struct Panel {
    task: Option<thread::JoinHandle<Report>>,
    report: Option<Report>,
    failed: bool,
}

impl Panel {
    pub fn show(&mut self, ui: &mut Ui, lib: &Library) {
        if self.task.as_ref().is_some_and(|t| t.is_finished()) {
            self.report = self.task.take().unwrap().join().ok();
            self.failed = self.report.is_none();
        }
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(report) = &self.report {
                ui.strong(report.summary());
                if ui.button("Copy report").clicked() {
                    ui.ctx().copy_text(report.text());
                }
            } else if self.failed {
                ui.label("Could not complete the checks.");
            }
            if self.task.is_none() && (self.report.is_some() || self.failed) {
                refresh = ui.button("Check again").clicked();
            }
        });
        if self.task.is_none() && (refresh || self.report.is_none() && !self.failed) {
            self.task = Some(thread::spawn(lib.engine_check()));
            self.report = None;
        }
        if self.task.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking this computer…");
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(report) = &self.report {
            for (name, group) in [
                ("Playback requirements", &report.engine),
                ("Optional features", &report.optional),
                ("Wallpaper files", &report.library),
            ] {
                super::preferences::heading(ui, name);
                group.show(ui);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_downloads_are_separate_from_engine_requirements() {
        let mut report = Report::default();
        report.engine.add("Renderer", Ready, "OpenGL");
        report.optional.add("Steam", Missing, "No Steam library");
        report.subscriptions(&[123, 456, 789].into(), &[123].into());
        assert_eq!(report.summary(), "1 of 1 playback checks passed");
        assert_eq!(report.library.0[0].state, Action);
        assert!(report.text().contains("456, 789"));
        assert!(report.text().contains("1 of 3 imported"));
        report.subscriptions(&[123].into(), &[123].into());
        assert_eq!(report.library.0[1].state, Ready);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn connection_requires_both_extension_and_socket() {
        assert_eq!(activation(Some(true), Some(false), true).0, Action);
        assert_eq!(activation(Some(true), Some(true), false).0, Action);
        assert_eq!(activation(Some(false), Some(false), false).0, Action);
        assert_eq!(activation(Some(true), None, true).0, Unknown);
        assert_eq!(activation(Some(true), Some(true), true).0, Ready);
    }

    #[test]
    fn status_fits_settings_window() {
        let ctx = egui::Context::default();
        let mut report = Report::default();
        report.engine.add(
            "Caerascape Desktop",
            Action,
            "Enable the extension and check again.",
        );
        report.subscriptions(&(1..50).collect(), &BTreeSet::new());
        let mut panel = Panel {
            report: Some(report),
            ..Default::default()
        };
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::Modal::new(egui::Id::new("engine-check")).show(ctx, |ui| {
                    ui.set_width(555.);
                    panel.show(ui, &Library::default());
                    assert!(ui.min_rect().width() < 570.);
                });
            });
        }
    }
}
